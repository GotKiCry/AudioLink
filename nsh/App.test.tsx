import { appInfo } from "nsh";
import { expect, open, test } from "nsh/test";
import { Core } from "audiolink-nsh-bridge";
import { peerMetricValues } from "./src/peerMetrics";
import { fitPlacement, parseSavedPlacement } from "./src/windowState";

type Snapshot = ReturnType<typeof Core.snapshot>;
type Peer = Snapshot["peers"][number];

async function waitSnapshot(
  check: (snapshot: Snapshot) => boolean,
  timeoutMs = 8000,
) {
  const started = Date.now();
  while (Date.now() - started < timeoutMs) {
    if (check(Core.snapshot())) return;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  throw new Error(`timed out waiting for the core snapshot: ${JSON.stringify(Core.snapshot())}`);
}

test("desktop advertises only in Broadcast and discovers only in Receive", async () => {
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "zh-CN",
  });

  await waitSnapshot((snapshot) => snapshot.phase === "running");
  const snapshot = Core.snapshot();
  expect(snapshot.nodeIdShort.length).toBeGreaterThan(0);
  // The sidebar shows the fingerprint reported by the real engine.
  await app.waitFor(`text:ID ${snapshot.nodeIdShort}`);
  expect(app.texts()).toContain("系统声音");
  expect(app.texts()).toContain("尚未连接设备");
  // The old single-stream 4-cell header is gone; per-device rows own telemetry.
  expect(app.texts()).not.toContain("网络往返");
  expect(app.texts()).not.toContain("缓冲水位");

  expect(snapshot.broadcasting).toBe(true);
  expect(snapshot.broadcastTargets).toBe(0);
  expect(snapshot.discovered).toEqual([]);
  await app.waitFor("text:已开启广播 · 等待对端");
  expect(app.texts()).not.toContain("暂停广播");
  expect(app.texts()).not.toContain("恢复广播");
  expect(app.texts()).not.toContain("发现的设备");

  await app.press("text:接收");
  await app.waitFor("id:switch-to-receive");
  expect(Core.snapshot().broadcasting).toBe(true);
  expect(app.texts()).not.toContain("发现的设备");
  await app.press("id:switch-to-receive");
  await waitSnapshot((s) => s.phase === "running" && !s.broadcasting);
  await app.waitFor("text:发现的设备");
  expect(Core.snapshot().captureActive).toBe(false);
  await app.press("text:设置");
  await app.wait(350);
  expect(Core.snapshot().broadcasting).toBe(false);

  await app.press("text:广播");
  await app.waitFor("id:switch-to-broadcast");
  expect(Core.snapshot().broadcasting).toBe(false);
  await app.press("id:switch-to-broadcast");
  await waitSnapshot((s) => s.phase === "running" && s.broadcasting);
  expect(Core.snapshot().discovered).toEqual([]);
  expect(app.texts()).not.toContain("发现的设备");
});

test("per-device metric formatting uses each peer's own readings and dashes for missing", () => {
  const peerA = {
    streaming: true,
    sending: true,
    frameMs: 10,
    metricsAvailable: true,
    bufferFrames: 9,
    rttUs: 12_000,
    jitterP95Us: 3_000,
    lossPctX100: 150,
    bitrateBps: 128_000,
    bufferLevelUs: 90_000,
    underruns: 3,
    plcCount: 2,
    lateDrops: 1,
    e2eLatencyUs: 35_000,
  };
  const peerB = {
    streaming: true,
    sending: false,
    frameMs: 20,
    metricsAvailable: true,
    bufferFrames: 4,
    rttUs: 45_000,
    jitterP95Us: 6_000,
    lossPctX100: 0,
    bitrateBps: 160_000,
    bufferLevelUs: 80_000,
    underruns: 0,
    plcCount: 0,
    lateDrops: 0,
    e2eLatencyUs: 52_000,
  };
  const a = peerMetricValues(peerA);
  const b = peerMetricValues(peerB);
  expect(a.rtt).toBe("12.0 ms");
  expect(b.rtt).toBe("45.0 ms");
  expect(a.loss).toBe("1.50%");
  expect(b.loss).toBe("0.00%");
  expect(a.bufferFrames).toBe(9);
  expect(b.bufferFrames).toBe(4);
  expect(a.underruns).toBe("3");
  expect(b.underruns).toBe("0");
  expect(a.bitrate).toBe("128 kbps");
  expect(b.bitrate).toBe("160 kbps");
  expect(a.frameLength).toBe("10 ms");
  expect(b.frameLength).toBe("20 ms");
  expect(a.rtt).not.toBe(b.rtt);
  expect(a.loss).not.toBe(b.loss);
  expect(a.bufferFrames).not.toBe(b.bufferFrames);
  expect(a.underruns).not.toBe(b.underruns);

  // No stream: every metric placeholder is a dash, never a fabricated zero.
  const idle = peerMetricValues({
    ...peerA,
    streaming: false,
    metricsAvailable: false,
    rttUs: 0,
    bitrateBps: 0,
    bufferFrames: 0,
    bufferLevelUs: 0,
    lossPctX100: 0,
    underruns: 0,
    plcCount: 0,
    lateDrops: 0,
    jitterP95Us: 0,
    e2eLatencyUs: 0,
  });
  expect(idle.rtt).toBe("—");
  expect(idle.loss).toBe("—");
  expect(idle.bufferFrames).toBeNull();
  expect(idle.underruns).toBe("—");
  expect(idle.bitrate).toBe("—");
  expect(idle.frameLength).toBe("—");
  expect(idle.jitterP95).toBe("—");
  expect(idle.e2e).toBe("—");
  expect(idle.plc).toBe("—");
  expect(idle.lateDrops).toBe("—");

  // Sending without fresh peer feedback: local RTT/bitrate stay real, receiver
  // playout metrics are missing rather than fake zeros.
  const noFeedback = peerMetricValues({
    ...peerA,
    metricsAvailable: false,
    lossPctX100: 0,
    bufferFrames: 0,
    bufferLevelUs: 0,
    underruns: 0,
  });
  expect(noFeedback.rtt).toBe("12.0 ms");
  expect(noFeedback.bitrate).toBe("128 kbps");
  expect(noFeedback.loss).toBe("—");
  expect(noFeedback.bufferFrames).toBeNull();
  expect(noFeedback.underruns).toBe("—");
});

function makePeer(
  identity: Pick<Peer, "idShort" | "idHex" | "name" | "addr">,
  overrides: Partial<Peer> = {},
): Peer {
  return {
    idShort: identity.idShort,
    idHex: identity.idHex,
    name: identity.name,
    addr: identity.addr,
    state: "streaming",
    streaming: true,
    sending: true,
    isLoopback: false,
    negotiatedFrameMs: 0,
    frameMs: 10,
    metricsAvailable: true,
    bufferFrames: 0,
    rttUs: 0,
    jitterUs: 0,
    jitterP95Us: 0,
    lossPctX100: 0,
    bitrateBps: 0,
    bufferLevelUs: 0,
    underruns: 0,
    plcCount: 0,
    lateDrops: 0,
    e2eLatencyUs: 0,
    depthDrops: 0,
    scheduleSlips: 0,
    queueRejects: 0,
    streamId: 1,
    jitterMaxMs: 120,
    jitterPriority: "latency",
    jitterPolicyRev: 0,
    jitterPolicyOrigin: "",
    ...overrides,
  };
}

function makeSnapshot(peers: Peer[], overrides: Partial<Snapshot> = {}): Snapshot {
  return {
    phase: "running",
    nodeName: "Test PC",
    nodeIdShort: "NODE0001",
    nodeIdHex: "NODE0001FFFF0001",
    platform: "win",
    listenAddr: "0.0.0.0:58290",
    lanAddr: "192.168.3.10:58290",
    protoVersion: "0x0201",
    codecSummary: "48 kHz · 2 ch · Opus 160 kbps · 10 ms",
    captureBackend: "wasapi-loopback",
    playoutBackend: "wasapi-render",
    captureDevice: "",
    playoutDevice: "",
    broadcasting: true,
    captureActive: true,
    broadcastTargets: 2,
    streamingPeers: 2,
    receiving: false,
    audioFlowing: true,
    peers,
    discovered: [],
    loopback: {
      active: false,
      phase: "off",
      elapsedMs: 0,
      peerAddr: "",
      error: "",
      lastStopMs: 0,
      playedFrames: 0,
      playoutPeak: 0,
      playoutDevice: "",
    },
    // Old primary-stream metrics kept in the bridge for compatibility; the UI
    // must not render these as global values.
    metrics: {
      hasStream: true,
      peerIdShort: "OLD99999",
      peerName: "Old primary",
      rttUs: 99_900,
      jitterUs: 5_000,
      jitterP95Us: 7_000,
      lossPctX100: 999,
      bitrateBps: 64_000,
      bufferLevelUs: 123_000,
      underruns: 77,
      plcCount: 8,
      lateDrops: 9,
      e2eLatencyUs: 200_000,
      frameMs: 20,
      channels: 2,
      streamId: 1,
    },
    capture: {
      frames: 0,
      packets: 0,
      peak: 0,
      silentPackets: 0,
      discontinuities: 0,
      readTimeouts: 0,
      overruns: 0,
      gaps: 0,
      writeErrors: 0,
      underruns: 0,
    },
    playout: {
      frames: 0,
      packets: 0,
      peak: 0,
      silentPackets: 0,
      discontinuities: 0,
      readTimeouts: 0,
      overruns: 0,
      gaps: 0,
      writeErrors: 0,
      underruns: 0,
    },
    error: "",
    notice: "",
    updatedUnixMs: Date.now(),
    shutdownMs: 0,
    shutdownTimedOut: false,
    ...overrides,
  };
}

function stubCore(snapshot: Snapshot) {
  // Synchronous value stand-ins: NSH returns a value directly to the call
  // (function stand-ins would return a Promise, which Core's sync API cannot use).
  return {
    "audiolink-nsh-bridge": {
      "Core.start": null,
      "Core.setBroadcast": null,
      "Core.snapshot": snapshot,
      "Core.logClient": null,
      "Core.updateFeedUrl": "",
      "Core.e2eConfig": {
        autoQuitMs: 0,
        quitAfterSelftest: false,
        updateMode: "",
        autostartMode: "",
        locale: "",
        openSettings: false,
      },
      "Core.settings": {
        coreDataDir: "C:\\test\\data",
        logDir: "C:\\test\\logs",
        coreLogFile: "C:\\test\\logs\\core.log",
        nshLogFile: "C:\\test\\logs\\app.log",
        identityPresent: true,
        identityIdShort: "NODE0001",
        updateFeedUrl: "",
        updateFeedSource: "default",
      },
      "Core.logs": {
        logDir: "C:\\test\\logs",
        coreLogFile: "C:\\test\\logs\\core.log",
        nshLogFile: "C:\\test\\logs\\app.log",
        files: [],
        maxBytes: 0,
        rotatedFiles: 0,
      },
      "Bridge.protocolConstants": "ALP/2 test constants",
    },
  };
}

test("connected devices show their own RTT, loss, buffer frames and underruns without mixing", async () => {
  const peerA = makePeer(
    {
      idShort: "AAAA1111BBBB2222",
      idHex: "AAAA1111BBBB2222AAAA1111BBBB2222",
      name: "客厅音箱",
      addr: "192.168.3.21:58290",
    },
    {
      streaming: true,
      sending: true,
      frameMs: 10,
      metricsAvailable: true,
      bufferFrames: 9,
      bufferLevelUs: 90_000,
      rttUs: 12_000,
      jitterP95Us: 3_000,
      lossPctX100: 150,
      bitrateBps: 128_000,
      underruns: 3,
      plcCount: 2,
      lateDrops: 1,
      e2eLatencyUs: 35_000,
    },
  );
  const peerB = makePeer(
    {
      idShort: "CCCC3333DDDD4444",
      idHex: "CCCC3333DDDD4444CCCC3333DDDD4444",
      name: "书房手机",
      addr: "192.168.3.42:58290",
    },
    {
      streaming: true,
      sending: false,
      state: "streaming",
      frameMs: 20,
      negotiatedFrameMs: 20,
      metricsAvailable: true,
      bufferFrames: 4,
      bufferLevelUs: 80_000,
      rttUs: 45_000,
      jitterP95Us: 6_000,
      lossPctX100: 0,
      bitrateBps: 160_000,
      underruns: 0,
      plcCount: 0,
      lateDrops: 0,
      e2eLatencyUs: 52_000,
    },
  );
  const peerIdle = makePeer(
    {
      idShort: "EEEE5555FFFF6666",
      idHex: "EEEE5555FFFF6666EEEE5555FFFF6666",
      name: "卧室平板",
      addr: "192.168.3.77:58290",
    },
    {
      streaming: false,
      sending: false,
      state: "idle",
      frameMs: 0,
      metricsAvailable: false,
      bufferFrames: 0,
      bufferLevelUs: 0,
      rttUs: 0,
      lossPctX100: 0,
      bitrateBps: 0,
      underruns: 0,
      jitterP95Us: 0,
      e2eLatencyUs: 0,
      plcCount: 0,
      lateDrops: 0,
      streamId: 0,
    },
  );
  const snapshot = makeSnapshot([peerA, peerB, peerIdle]);
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "zh-CN",
    modules: stubCore(snapshot),
  });

  await app.waitFor("text:客厅音箱");
  await app.waitFor("text:书房手机");
  const texts = app.texts();
  expect(texts).toContain("延迟");
  expect(texts).toContain("丢包");
  expect(texts).toContain("缓冲帧");
  expect(texts).toContain("欠载");

  // Device info: name, short fingerprint, address, direction, bitrate, frame.
  expect(
    texts.some(
      (text) =>
        text.includes("AAAA1111BBBB2222 · 192.168.3.21:58290 · 发送 · 码率 128 kbps · 帧长 10 ms"),
    ),
  ).toBe(true);
  expect(
    texts.some(
      (text) =>
        text.includes("CCCC3333DDDD4444 · 192.168.3.42:58290 · 接收 · 码率 160 kbps · 帧长 20 ms"),
    ),
  ).toBe(true);

  const rowA = app.accessibility("id:device-AAAA1111BBBB2222");
  const rowB = app.accessibility("id:device-CCCC3333DDDD4444");
  const rowIdle = app.accessibility("id:device-EEEE5555FFFF6666");
  expect(rowA).not.toBeNull();
  expect(rowB).not.toBeNull();
  expect(rowIdle).not.toBeNull();
  expect(rowA!.role).toBe("group");

  // Each peer's accessible summary carries only that peer's metrics.
  expect(rowA!.name).toContain("客厅音箱");
  expect(rowA!.name).toContain("延迟 12.0 ms");
  expect(rowA!.name).toContain("丢包 1.50%");
  expect(rowA!.name).toContain("缓冲 9 帧 · 90.0 ms");
  expect(rowA!.name).toContain("欠载 3");
  expect(rowA!.name).not.toContain("45.0 ms");
  expect(rowA!.name).not.toContain("0.00%");
  expect(rowA!.name).not.toContain("4 帧");

  expect(rowB!.name).toContain("书房手机");
  expect(rowB!.name).toContain("延迟 45.0 ms");
  expect(rowB!.name).toContain("丢包 0.00%");
  expect(rowB!.name).toContain("缓冲 4 帧 · 80.0 ms");
  expect(rowB!.name).toContain("欠载 0");
  expect(rowB!.name).not.toContain("12.0 ms");
  expect(rowB!.name).not.toContain("1.50%");
  expect(rowB!.name).not.toContain("9 帧");

  // Idle peer has no stream: all device readings are honest dashes.
  expect(rowIdle!.name).toContain("卧室平板");
  expect(rowIdle!.name).toContain("延迟 —");
  expect(rowIdle!.name).toContain("丢包 —");
  expect(rowIdle!.name).toContain("缓冲 —");
  expect(rowIdle!.name).toContain("欠载 —");
  expect(rowIdle!.name).not.toContain("0.00%");
  expect(rowIdle!.name).not.toContain("0 帧");

  // The old primary-stream 4-cell grid is not rendered anywhere.
  expect(texts).not.toContain("网络往返");
  expect(texts).not.toContain("缓冲水位");
  expect(texts).not.toContain("9.99%");
  expect(texts).not.toContain("123 ms");

  // Desktop metrics sit in one 4-column row without clipping.
  const rowLayout = app.layout("id:device-AAAA1111BBBB2222");
  expect(rowLayout).not.toBeNull();
  expect(rowLayout!.clipped).toBe(false);
  const rttBox = app.layout("id:peer-metrics-cell-AAAA1111BBBB2222-rtt");
  const lossBox = app.layout("id:peer-metrics-cell-AAAA1111BBBB2222-loss");
  const bufferBox = app.layout("id:peer-metrics-cell-AAAA1111BBBB2222-buffer");
  const underrunBox = app.layout("id:peer-metrics-cell-AAAA1111BBBB2222-underruns");
  expect(rttBox).not.toBeNull();
  expect(lossBox).not.toBeNull();
  expect(bufferBox).not.toBeNull();
  expect(underrunBox).not.toBeNull();
  expect(rttBox!.clipped).toBe(false);
  expect(bufferBox!.clipped).toBe(false);
  expect(Math.abs(rttBox!.y - bufferBox!.y)).toBeLessThan(1);
  expect(lossBox!.x).toBeGreaterThan(rttBox!.x);
  expect(bufferBox!.x).toBeGreaterThan(lossBox!.x);
  expect(underrunBox!.x).toBeGreaterThan(bufferBox!.x);
});

test("compact receive view shows the incoming peer's own telemetry in a 2x2 grid", async () => {
  const incoming = makePeer(
    {
      idShort: "CCCC3333DDDD4444",
      idHex: "CCCC3333DDDD4444CCCC3333DDDD4444",
      name: "书房手机",
      addr: "192.168.3.42:58290",
    },
    {
      streaming: true,
      sending: false,
      state: "streaming",
      frameMs: 20,
      negotiatedFrameMs: 20,
      metricsAvailable: true,
      bufferFrames: 4,
      bufferLevelUs: 80_000,
      rttUs: 45_000,
      jitterP95Us: 6_000,
      lossPctX100: 25,
      bitrateBps: 160_000,
      underruns: 1,
      plcCount: 0,
      lateDrops: 0,
      e2eLatencyUs: 52_000,
    },
  );
  const snapshot = makeSnapshot([incoming], {
    broadcasting: false,
    broadcastTargets: 0,
    streamingPeers: 1,
    receiving: true,
    audioFlowing: true,
  });
  const app = await open("./App.tsx", {
    platform: "android",
    width: 390,
    height: 844,
    locale: "zh-CN",
    modules: stubCore(snapshot),
  });

  await app.waitFor("text:书房手机");
  await app.press("text:广播");
  await app.waitFor("id:switch-to-broadcast");
  expect(app.texts()).toContain("切换后将停止播放并断开连接。");
  await app.press("text:接收");
  await app.waitFor("text:书房手机");
  const texts = app.texts();
  expect(texts).toContain("延迟");
  expect(texts).toContain("缓冲帧");
  expect(texts.some((text) => text.includes("CCCC3333DDDD4444") && text.includes("接收 · 码率 160 kbps · 帧长 20 ms"))).toBe(true);

  const card = app.accessibility("id:receive-device-CCCC3333DDDD4444");
  expect(card).not.toBeNull();
  expect(card!.name).toContain("延迟 45.0 ms");
  expect(card!.name).toContain("丢包 0.25%");
  expect(card!.name).toContain("缓冲 4 帧 · 80.0 ms");
  expect(card!.name).toContain("欠载 1");

  // Phone width: 2 columns x 2 rows, no clipped metric cell.
  const rttBox = app.layout("id:receive-metrics-cell-CCCC3333DDDD4444-rtt");
  const lossBox = app.layout("id:receive-metrics-cell-CCCC3333DDDD4444-loss");
  const bufferBox = app.layout("id:receive-metrics-cell-CCCC3333DDDD4444-buffer");
  const underrunBox = app.layout("id:receive-metrics-cell-CCCC3333DDDD4444-underruns");
  expect(rttBox).not.toBeNull();
  expect(lossBox).not.toBeNull();
  expect(bufferBox).not.toBeNull();
  expect(underrunBox).not.toBeNull();
  for (const box of [rttBox!, lossBox!, bufferBox!, underrunBox!]) {
    expect(box.hidden).toBe(false);
    expect(box.clipped).toBe(false);
    expect(box.x + box.width).toBeLessThanOrEqual(390);
  }
  expect(Math.abs(rttBox!.y - lossBox!.y)).toBeLessThan(1);
  expect(lossBox!.x).toBeGreaterThan(rttBox!.x);
  expect(bufferBox!.y).toBeGreaterThan(rttBox!.y);
  expect(Math.abs(bufferBox!.y - underrunBox!.y)).toBeLessThan(1);
  expect(underrunBox!.x).toBeGreaterThan(bufferBox!.x);
});

test("loopback card shows the loopback peer's own telemetry", async () => {
  const loopbackPeer = makePeer(
    {
      idShort: "9999AAAA8888BBBB",
      idHex: "9999AAAA8888BBBB9999AAAA8888BBBB",
      name: "",
      addr: "127.0.0.1:58291",
    },
    {
      isLoopback: true,
      streaming: true,
      sending: true,
      frameMs: 10,
      metricsAvailable: true,
      bufferFrames: 2,
      bufferLevelUs: 20_000,
      rttUs: 3_000,
      jitterP95Us: 1_000,
      lossPctX100: 0,
      bitrateBps: 160_000,
      underruns: 0,
      e2eLatencyUs: 18_000,
      plcCount: 0,
      lateDrops: 0,
    },
  );
  const snapshot = makeSnapshot([loopbackPeer], {
    broadcastTargets: 0,
    streamingPeers: 0,
    receiving: false,
    loopback: {
      active: true,
      phase: "running",
      elapsedMs: 5_000,
      peerAddr: "127.0.0.1:58291",
      error: "",
      lastStopMs: 0,
      playedFrames: 4_800,
      playoutPeak: 0.2,
      playoutDevice: "Test Output",
    },
  });
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "zh-CN",
    modules: stubCore(snapshot),
  });

  await app.waitFor("text:本机回环对端");
  const card = app.accessibility("id:loopback-device-9999AAAA8888BBBB");
  expect(card).not.toBeNull();
  expect(card!.name).toContain("延迟 3.00 ms");
  expect(card!.name).toContain("丢包 0.00%");
  expect(card!.name).toContain("缓冲 2 帧 · 20.0 ms");
  expect(card!.name).toContain("欠载 0");
  // The loopback peer still appears as its own connected-device row too.
  const row = app.accessibility("id:device-9999AAAA8888BBBB");
  expect(row).not.toBeNull();
  expect(row!.name).toContain("本机回环对端");
  expect(row!.name).toContain("缓冲 2 帧 · 20.0 ms");
});

test("per-device metrics render in English with the same ownership", async () => {
  const peer = makePeer(
    {
      idShort: "AAAA1111BBBB2222",
      idHex: "AAAA1111BBBB2222AAAA1111BBBB2222",
      name: "Living room speaker",
      addr: "192.168.3.21:58290",
    },
    {
      streaming: true,
      sending: true,
      frameMs: 10,
      metricsAvailable: true,
      bufferFrames: 9,
      bufferLevelUs: 90_000,
      rttUs: 12_000,
      lossPctX100: 150,
      bitrateBps: 128_000,
      underruns: 3,
    },
  );
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "en-US",
    modules: stubCore(makeSnapshot([peer])),
  });
  await app.waitFor("text:Living room speaker");
  const texts = app.texts();
  expect(texts).toContain("Latency");
  expect(texts).toContain("Packet loss");
  expect(texts).toContain("Buffer");
  expect(texts).toContain("Underruns");
  expect(texts.some((text) => text.includes("Sending · Bitrate 128 kbps · Frame 10 ms"))).toBe(true);
  const row = app.accessibility("id:device-AAAA1111BBBB2222");
  expect(row).not.toBeNull();
  expect(row!.name).toContain("latency 12.0 ms");
  expect(row!.name).toContain("loss 1.50%");
  expect(row!.name).toContain("buffer 9 frames · 90.0 ms");
  expect(row!.name).toContain("underruns 3");
});

test("compact phone layout switches between broadcast and receive with honest empties", async () => {
  const app = await open("./App.tsx", {
    platform: "android",
    locale: "zh-CN",
  });

  await waitSnapshot((snapshot) => snapshot.phase === "running");
  expect(app.texts()).toContain("广播");
  expect(app.texts()).not.toContain("暂停广播");
  expect(app.texts()).not.toContain("发现的设备");
  expect(app.texts()).toContain("尚未连接设备");
  await app.waitFor("text:已开启广播 · 等待对端");

  await app.press("text:接收");
  await app.waitFor("id:switch-to-receive");
  await app.press("id:switch-to-receive");
  await app.waitFor("text:未在接收");
  expect(app.texts()).toContain("发现的设备");
  expect(app.texts()).toContain("等待主机开始广播");
  expect(app.texts()).toContain("未在接收");

  await app.press("text:广播");
  await app.waitFor("id:switch-to-broadcast");
  await app.press("id:switch-to-broadcast");
  await app.waitFor("text:本机回环验证");
  expect(app.texts()).toContain("尚未连接设备");
});

test("saved window placement is fitted to the current displays", () => {
  const primary = {
    id: "primary",
    name: "Primary",
    bounds: { origin: { x: 0, y: 0 }, size: { width: 1920, height: 1080 } },
    visibleBounds: { origin: { x: 0, y: 0 }, size: { width: 1920, height: 1040 } },
    primary: true,
    scaleFactor: 1,
    refreshRate: 60,
    cutouts: [],
  };
  const secondary = {
    id: "secondary",
    name: "Secondary",
    bounds: { origin: { x: 1920, y: 0 }, size: { width: 1280, height: 1024 } },
    visibleBounds: { origin: { x: 1920, y: 0 }, size: { width: 1280, height: 984 } },
    primary: false,
    scaleFactor: 1,
    refreshRate: 60,
    cutouts: [],
  };
  // A placement fully on the secondary display is kept verbatim.
  const onSecondary = {
    mode: "normal" as const,
    bounds: { origin: { x: 2000, y: 100 }, size: { width: 1000, height: 700 } },
  };
  expect(fitPlacement(onSecondary, [primary, secondary])).toEqual(onSecondary);
  // Maximized state is preserved while fitting.
  const maximized = {
    mode: "maximized" as const,
    bounds: { origin: { x: 2000, y: 100 }, size: { width: 1000, height: 700 } },
  };
  expect(fitPlacement(maximized, [primary, secondary])?.mode).toBe("maximized");
  // A placement on an unplugged monitor falls back to a centered size on the primary.
  const offscreen = {
    mode: "normal" as const,
    bounds: { origin: { x: 5000, y: 300 }, size: { width: 1000, height: 700 } },
  };
  const fitted = fitPlacement(offscreen, [primary]);
  expect(fitted).not.toBeNull();
  expect(fitted!.bounds.origin.x).toBeGreaterThanOrEqual(0);
  expect(fitted!.bounds.origin.x + fitted!.bounds.size.width).toBeLessThanOrEqual(1920);
  expect(fitted!.bounds.origin.y + fitted!.bounds.size.height).toBeLessThanOrEqual(1040);
  // Oversized windows are clamped to the visible work area.
  const huge = {
    mode: "normal" as const,
    bounds: { origin: { x: 10, y: 10 }, size: { width: 4000, height: 3000 } },
  };
  const clamped = fitPlacement(huge, [primary])!;
  expect(clamped.bounds.size.width).toBeLessThanOrEqual(1920);
  expect(clamped.bounds.size.height).toBeLessThanOrEqual(1040);
  // Invalid/corrupt storage payloads are ignored instead of throwing.
  expect(parseSavedPlacement(null)).toBeNull();
  expect(parseSavedPlacement("not json")).toBeNull();
  expect(parseSavedPlacement(JSON.stringify({ bounds: { origin: { x: 1, y: 2 } } }))).toBeNull();
  expect(parseSavedPlacement(JSON.stringify(onSecondary))).toEqual(onSecondary);
  // No displays (off-desktop) keeps the saved bounds.
  expect(fitPlacement(onSecondary, [])).toEqual(onSecondary);
});

test("settings screen shows tray, startup, logs, NSH data and update states", async () => {
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "zh-CN",
  });

  await waitSnapshot((snapshot) => snapshot.phase === "running");
  await app.press("text:设置");
  await app.waitFor("text:关闭到托盘");
  expect(app.texts()).toContain("开机自启");
  // Global jitter policy block is gone; jitter policy lives on each connected device row.
  expect(app.texts()).not.toContain("抖动缓冲策略");
  expect(app.texts()).not.toContain("延迟优先（120 ms）");
  expect(app.texts()).not.toContain("稳定优先（250 ms）");
  expect(app.accessibility("id:jitter-priority-latency")).toBeNull();
  expect(app.accessibility("id:jitter-priority-stability")).toBeNull();
  expect(app.texts()).not.toContain("低延迟模式");
  expect("setLowLatency" in Core).toBe(false);
  expect("setJitterPriority" in Core).toBe(false);
  expect("setPeerJitterPriority" in Core).toBe(true);
  expect(app.texts()).toContain("软件更新");
  expect(app.texts()).toContain("打开日志目录");
  expect(app.texts()).toContain("导出日志");
  expect(app.texts()).toContain("数据目录");
  expect(app.texts().some((text) => text.includes("NSH 数据目录："))).toBe(true);
  // NSH settings only come from its own directory; there is no legacy UI.
  expect(app.texts().some((text) => text.includes("旧 Tauri") || text.includes("旧版身份"))).toBe(false);
  expect(app.texts()).not.toContain("导入旧版身份到 NSH");
  const settings = Core.settings();
  const keys = Object.keys(settings);
  expect(keys).not.toContain("lowLatency");
  expect(keys).not.toContain("lowLatencySource");
  expect(keys).not.toContain("jitterPriority");
  expect(keys).not.toContain("jitterPrioritySource");
  expect(keys).not.toContain("jitterMaxMs");
  expect(keys).not.toContain("legacyDir");
  expect(keys).not.toContain("legacyExists");
  expect(keys).not.toContain("legacyHasSettings");
  expect(keys).not.toContain("legacyHasIdentity");
  expect(keys).not.toContain("legacyLowLatency");
  expect(keys).not.toContain("legacyIdentityIdShort");
  expect("importLegacyIdentity" in Core).toBe(false);

  // In a headless/development run checkForUpdate resolves null: the real
  // "up to date" state is shown, not a mock version.
  await app.press("text:检查更新");
  await app.waitFor("text:已是最新版本（" + appInfo().version + "）");

  // Language switches the whole shell immediately.
  await app.press("text:English");
  await app.waitFor("text:Close to tray");
  expect(app.texts()).toContain("Software update");
  await app.press("text:简体中文");
  await app.waitFor("text:关闭到托盘");

  // Export logs performs a real file write and reports the path/size.
  await app.press("text:导出日志");
  const exportStarted = Date.now();
  while (Date.now() - exportStarted < 3000) {
    if (app.texts().some((text) => text.includes("audiolink-nsh-logs-"))) break;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  expect(app.texts().some((text) => text.includes("audiolink-nsh-logs-"))).toBe(true);
});

test("per-device jitter selectors show each peer's own 120/250 state without a global setting", async () => {
  const peerA = makePeer(
    {
      idShort: "AAAA1111BBBB2222",
      idHex: "AAAA1111BBBB2222AAAA1111BBBB2222",
      name: "客厅音箱",
      addr: "192.168.3.21:58290",
    },
    {
      streaming: true,
      sending: true,
      jitterMaxMs: 120,
      jitterPriority: "latency",
      jitterPolicyRev: 1,
      jitterPolicyOrigin: "NODE0001FFFF0001",
    },
  );
  const peerB = makePeer(
    {
      idShort: "CCCC3333DDDD4444",
      idHex: "CCCC3333DDDD4444CCCC3333DDDD4444",
      name: "书房手机",
      addr: "192.168.3.42:58290",
    },
    {
      streaming: true,
      sending: false,
      jitterMaxMs: 250,
      jitterPriority: "stability",
      jitterPolicyRev: 3,
      jitterPolicyOrigin: "CCCC3333DDDD4444CCCC3333DDDD4444",
    },
  );
  const snapshot = makeSnapshot([peerA, peerB]);
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "zh-CN",
    modules: stubCore(snapshot),
  });

  await app.waitFor("text:客厅音箱");
  await app.waitFor("text:书房手机");
  const latencyA = app.accessibility("id:peer-jitter-policy-AAAA1111BBBB2222-latency");
  const stabilityA = app.accessibility("id:peer-jitter-policy-AAAA1111BBBB2222-stability");
  const latencyB = app.accessibility("id:peer-jitter-policy-CCCC3333DDDD4444-latency");
  const stabilityB = app.accessibility("id:peer-jitter-policy-CCCC3333DDDD4444-stability");
  expect(latencyA).not.toBeNull();
  expect(stabilityA).not.toBeNull();
  expect(latencyB).not.toBeNull();
  expect(stabilityB).not.toBeNull();
  expect(latencyA!.role).toBe("radio");
  expect(stabilityB!.role).toBe("radio");
  // Peer A is latency-first, peer B is stability-first: selections stay per row.
  expect(latencyA!.selected).toBe(true);
  expect(stabilityA!.selected).toBe(false);
  expect(latencyB!.selected).toBe(false);
  expect(stabilityB!.selected).toBe(true);
  expect(app.texts()).toContain("此设备的抖动缓冲策略");
  expect(app.texts().some((text) => text.includes("自动同步到对端"))).toBe(true);
  expect(app.layout("id:jitter-priority-latency")).toBeNull();
  expect(app.layout("id:jitter-priority-stability")).toBeNull();
});

test("per-device jitter selector applies live to the loopback peer without restarting the engine", async () => {
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "zh-CN",
  });

  await waitSnapshot((snapshot) => snapshot.phase === "running");
  Core.startLoopback();
  await waitSnapshot(
    (snapshot) => snapshot.loopback.phase === "running" || snapshot.loopback.phase === "error",
    20_000,
  );
  const started = Core.snapshot();
  // Some headless test environments have no real WASAPI endpoint; the loopback
  // card cannot start there. The per-peer live update itself is covered by the
  // Rust engine integration tests and the Android host test.
  if (started.loopback.phase !== "running") {
    Core.stopLoopback();
    return;
  }
  const loopback = started.peers.find((peer) => peer.isLoopback);
  expect(loopback).not.toBeUndefined();
  const beforeId = loopback!.idShort;
  const initialPriority = loopback!.jitterPriority;
  const initialMax = loopback!.jitterMaxMs;
  const target = initialPriority === "latency" ? "stability" : "latency";
  const targetMax = target === "stability" ? 250 : 120;

  await app.waitFor(`id:peer-jitter-policy-${beforeId}-${target}`);
  await app.press(`id:peer-jitter-policy-${beforeId}-${target}`);
  await waitSnapshot(
    (snapshot) =>
      snapshot.peers.some(
        (peer) => peer.isLoopback && peer.idShort === beforeId && peer.jitterMaxMs === targetMax,
      ),
    8_000,
  );
  const updated = Core.snapshot();
  expect(updated.phase).toBe("running");
  expect(updated.error).toBe("");
  expect(updated.codecSummary.includes("10 ms")).toBe(true);
  expect(updated.peers.some((peer) => peer.idShort === beforeId)).toBe(true);

  // Toggle back to leave this machine's saved loopback policy unchanged.
  await app.press(`id:peer-jitter-policy-${beforeId}-${initialPriority}`);
  await waitSnapshot(
    (snapshot) =>
      snapshot.peers.some(
        (peer) => peer.isLoopback && peer.idShort === beforeId && peer.jitterMaxMs === initialMax,
      ),
    8_000,
  );
  Core.stopLoopback();
});

test("settings launch-at-login switch reports the platform error honestly in development", async () => {
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "zh-CN",
  });

  await waitSnapshot((snapshot) => snapshot.phase === "running");
  await app.press("text:设置");
  await app.waitFor("text:关闭到托盘");
  await app.press("text:开机自启");
  const started = Date.now();
  let texts: string[] = [];
  while (Date.now() - started < 3000) {
    texts = app.texts();
    if (texts.some((text) => text.includes("启动项设置失败"))) break;
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  expect(texts.some((text) => text.includes("启动项设置失败"))).toBe(true);
});

test("settings exposes no legacy identity import entry in English or Chinese", async () => {
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "zh-CN",
  });

  await waitSnapshot((snapshot) => snapshot.phase === "running");
  await app.press("text:设置");
  await app.waitFor("text:关闭到托盘");
  expect(app.texts()).toContain("数据目录");
  expect(app.texts().some((text) => text.includes("NSH 身份："))).toBe(true);
  expect(app.texts().join("\n").includes("旧版")).toBe(false);
  expect(app.texts().join("\n").includes("旧 Tauri")).toBe(false);

  await app.press("text:English");
  await app.waitFor("text:Close to tray");
  expect(app.texts()).toContain("Data");
  expect(app.texts().some((text) => text.includes("NSH identity:"))).toBe(true);
  const texts = app.texts().join("\n");
  for (const forbidden of [
    "classic",
    "Classic",
    "legacy",
    "Legacy",
    "Import",
    "import",
    "Copy identity",
  ]) {
    expect(texts.includes(forbidden)).toBe(false);
  }
});
