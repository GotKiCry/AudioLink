import { expect, open, test, type App } from "nsh/test";
import type { HostSnapshot } from "./src/host";

const VIEWPORT_WIDTH = 390;
const VIEWPORT_HEIGHT = 844;

function makeState(overrides: Partial<HostSnapshot> = {}): HostSnapshot {
  return {
    api: 4,
    host: { platform: "android", versionName: "1.0.2-alpha.2", debug: true, shell: "nsh", deviceName: "PJZ110" },
    service: {
      running: false,
      sendMode: false,
      playing: false,
      lowLatency: false,
      performanceMode: 0,
      sampleRate: 0,
      channelCount: 0,
      requestedBufferFrames: 0,
      actualBufferFrames: 0,
      trackUnderruns: 0,
      sourceUnderruns: 0,
      framesWritten: 0,
      silenceFrames: 0,
      framesDropped: 0,
      writeErrors: 0,
      lastWriteError: 0,
      ringBufferedFrames: 0,
      ringCapacityFrames: 0,
      ringUnderruns: 0,
      ringOverflowFrames: 0,
      queuedFrames: 0,
      queueTargetFrames: 0,
      bufferCapacityFrames: 0,
      lastError: "",
    },
    engine: {
      running: false,
      name: "PJZ110",
      idShort: "ABCD1234",
      addr: "192.168.3.21:58290",
      canReceive: true,
      canSend: true,
      error: "",
    },
    peers: [],
    history: [],
    peersNote: "",
    capture: {
      loopbackSupported: true,
      projectionDenied: false,
      selection: "off",
      state: "Idle",
      attempts: 0,
      note: "",
      ringOverflowFrames: 0,
      ringAvailableFrames: 0,
    },
    sender: {
      targetAddr: "",
      connecting: false,
      sending: false,
      muted: false,
      receiveRequest: false,
      connectFailure: "",
      error: "",
    },
    telemetry: { available: false },
    discovery: { hosts: [], failed: false, scanning: false },
    update: {
      state: "idle",
      currentVersion: "1.0.2-alpha.2",
      version: "",
      percent: -1,
      message: "",
      notes: "",
      publishedAt: "",
    },
    hostNotice: { code: "", message: "" },
    ...overrides,
  };
}

function withDiscoveredHost(base: HostSnapshot): HostSnapshot {
  return {
    ...base,
    engine: { ...base.engine, running: true },
    discovery: {
      hosts: [{ id: "HOST0001", name: "书房电脑", addr: "192.168.3.10:58290", compatible: true }],
      failed: false,
      scanning: false,
    },
  };
}

/** Asserts a control is laid out inside the first screen without scrolling. */
function expectFirstScreen(
  app: App,
  selector: string,
  minHeight = 44,
  viewportHeight = VIEWPORT_HEIGHT,
) {
  const box = app.layout(selector);
  expect(box).not.toBeNull();
  expect(box!.hidden).toBe(false);
  expect(box!.clipped).toBe(false);
  expect(box!.y).toBeGreaterThanOrEqual(0);
  expect(box!.height).toBeGreaterThanOrEqual(minHeight);
  expect(box!.width).toBeGreaterThanOrEqual(44);
  expect(box!.y + box!.height).toBeLessThanOrEqual(viewportHeight);
  const tabBar = app.layout("id:tab-bar");
  expect(tabBar).not.toBeNull();
  expect(box!.y + box!.height).toBeLessThanOrEqual(tabBar!.y);
}

const peer = (name: string, id: string, address: string): HostSnapshot["peers"][number] => ({
  idHex: "full-" + id, idShort: id, name, addr: address + ":58290",
  state: "streaming", stateLabel: "已连接", streaming: true, broadcasting: false, broadcastFailed: false,
  e2eLatencyUs: 25_000, bitrateBps: 160_000, lossPctX100: 50, rttUs: 12_000,
  bufferLevelUs: 10_000, jitterP95Us: 4_000, plcCount: 0, lateDrops: 0,
  localGainPermille: 1000, negotiatedFrameMs: 10, jitterMaxMs: 120, jitterPriority: "latency",
});
const living = peer("客厅 PC", "PC1", "192.168.1.10");
const study = peer("书房 PC", "PC2", "192.168.1.11");
const history = [
  { id: living.idShort, name: living.name, addr: living.addr, lastConnectedAt: 1800000000000 },
  { id: study.idShort, name: study.name, addr: study.addr, lastConnectedAt: 1799940000000 },
];

async function setup(overrides: Partial<HostSnapshot> = {}, width = 412, height = 915) {
  const base = makeState();
  const state = makeState({
    service: { ...base.service, running: true, playing: true },
    engine: { ...base.engine, running: true },
    ...overrides,
  });
  const commands: Record<string, unknown>[] = [];
  const app = await open("./AndroidApp.tsx", {
    platform: "android", width, height, locale: "zh-CN", colorScheme: "light",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 4, state }),
        "audiolink.v1.command": (data: unknown) => {
          const args = data as Record<string, unknown>;
          commands.push(args);
          switch (args.cmd) {
            case "service.start":
              state.service.running = true;
              state.engine.running = true;
              break;
            case "role.select":
              state.service.sendMode = args.role === "send";
              state.peers = [];
              state.sender = makeState().sender;
              state.capture = makeState().capture;
              state.engine.canSend = false;
              state.engine.running = !state.service.sendMode;
              break;
            case "sender.connect":
              state.sender = { ...state.sender, targetAddr: String(args.addr), connectFailure: "" };
              break;
            case "history.clear":
              state.history = [];
              break;
            case "settings.setDeviceName":
              state.host.deviceName = String(args.name);
              break;
            case "capture.select":
              state.capture.selection = args.source as HostSnapshot["capture"]["selection"];
              state.engine.canSend = args.source !== "off";
              state.engine.running = state.engine.canSend;
              state.capture.state = state.engine.canSend ? "Running" : "Idle";
              state.capture.projectionDenied = false;
              break;
            case "sender.toggleMute": state.sender.muted = !state.sender.muted; break;
            case "update.check": state.update.state = "upToDate"; break;
            case "peer.disconnect": state.peers = state.peers.filter((item) => item.idHex !== args.peerIdHex); break;
            case "peer.toggleMute":
            case "peer.setGain":
            case "settings.setPeerJitterPriority":
              state.peers = state.peers.map((item) => {
                if (item.idHex !== args.peerIdHex) return item;
                const copy = { ...item };
                if (args.cmd === "peer.toggleMute") copy.localGainPermille = item.localGainPermille ? 0 : 1000;
                if (args.cmd === "peer.setGain") copy.localGainPermille = Number(args.gainPermille);
                if (args.cmd === "settings.setPeerJitterPriority") {
                  copy.jitterPriority = args.priority === "latency" ? "latency" : "stability";
                }
                return copy;
              });
              break;
          }
          return { ok: true, api: 4, result: { accepted: true } };
        },
      },
    },
  });
  await app.waitFor(state.service.sendMode ? "id:capture-microphone" : "id:manual-connect");
  return { app, state, commands };
}

test("Android starts the receiver once and exposes manual connection and refresh on a compact screen", async () => {
  const { app, commands } = await setup({ service: makeState().service }, 360, 780);
  await app.waitFor("text:未发现主机");
  expect(commands.map((c) => c.cmd)).toEqual(["service.start"]);
  expect(app.texts()).not.toContain("开始接收");
  expect(app.texts()).not.toContain("停止接收");
  expectFirstScreen(app, "id:manual-connect", 48, 780);
  expectFirstScreen(app, "id:discovery-refresh-button", 48, 780);
  await app.press("id:discovery-refresh-button");
  await app.wait(50);
  expect(commands[1].cmd).toBe("discovery.refresh");
  await app.press("id:manual-connect");
  await app.waitFor("id:host-address-input");
  expect(app.accessibility("id:connect-host-button")!.disabled).toBe(true);
  await app.type("id:host-address-input", "192.168.1.5");
  await app.press("id:connect-host-button");
  await app.wait(80);
  expect(commands[2].cmd).toBe("sender.connect");
  expect(commands[2].receive).toBe(true);
  expect(commands[2].addr).toBe("192.168.1.5");
  expect(app.layout("id:host-address-input")).toBeNull();
});

test("history excludes connected hosts, follows changed IPs and clears only on confirmation", async () => {
  const { app, commands } = await setup({
    peers: [living], history,
    discovery: { scanning: false, failed: false, hosts: [
      { id: "pc2", addr: "10.0.0.8:58290", compatible: true, name: study.name },
      { id: "pc1", addr: living.addr, compatible: true, name: living.name },
      { id: "PC3", addr: "10.0.0.9:58290", compatible: true, name: "卧室 PC" },
    ] },
  });
  expect(app.layout("id:history-connect-PC1")).toBeNull();
  expect(app.layout("id:discover-connect-pc2")).toBeNull();
  expect(app.layout("id:history-broadcast-pc2")).not.toBeNull();
  expect(app.texts().filter((value) => value === "广播中").length).toBe(1);
  expectFirstScreen(app, "id:discover-connect-PC3", 72, 915);
  await app.press("id:history-connect-pc2");
  await app.wait(60);
  expect(commands[0].addr).toBe("10.0.0.8:58290");
  await app.press("id:clear-history");
  await app.waitFor("text:清除历史记录？");
  await app.press("id:form-cancel");
  await app.wait(60);
  expect(commands.length).toBe(1);
  await app.press("id:clear-history");
  await app.press("id:form-confirm");
  await app.waitFor("id:discover-connect-pc2");
  expect(commands[1].cmd).toBe("history.clear");
  expect(app.texts()).not.toContain("历史记录");
});

test("history marks only hosts whose broadcast is currently visible", async () => {
  const { app, state } = await setup({ history }, 360, 840);
  await app.waitFor("id:history-connect-PC1");
  expect(app.texts()).not.toContain("广播中");
  state.discovery.hosts = [{ id: "PC1", name: living.name, addr: living.addr, compatible: true }];
  await app.waitFor("id:history-broadcast-PC1");
  expect(app.layout("id:history-broadcast-PC1")!.clipped).toBe(false);
  expect(app.layout("id:history-broadcast-PC2")).toBeNull();
  state.discovery.hosts = [{ id: "PC2", name: study.name, addr: study.addr, compatible: true }];
  await app.waitFor("id:history-broadcast-PC2");
  expect(app.layout("id:history-broadcast-PC1")).toBeNull();
  expect(app.layout("id:history-connect-PC1")).not.toBeNull();
});

test("an open connection without incoming audio has no playback indicator", async () => {
  const { app } = await setup({ peers: [{ ...living, negotiatedFrameMs: 0, bitrateBps: 0 }] });
  await app.waitFor("text:已连接主机");
  expect(app.texts()).toContain("已连接");
  expect(app.texts()).not.toContain("播放中");
  await app.press("id:tab-settings");
  expect(app.layout("id:view-receive")).toBeNull();
});

test("connected rows expose per-host volume, mute, jitter and disconnect in one accordion", async () => {
  const { app, commands } = await setup({ peers: [living, { ...study, jitterPriority: "stability", localGainPermille: 0 }] });
  await app.waitFor("text:正在接收 · 2 台主机");
  expect(app.texts()).toContain("已静音");
  await app.press("id:peer-action-PC2");
  await app.wait(60);
  expect(commands[0].peerIdHex).toBe("full-PC2");
  expect(commands[0].cmd).toBe("peer.toggleMute");
  await app.press("id:peer-PC1");
  await app.waitFor("text:混合输出");
  expect(app.texts()).toContain("25.0 ms");
  expect(app.texts()).toContain("10.0 ms");
  await app.press("id:volume-up");
  await app.waitFor("text:110%");
  expect(commands[1].gainPermille).toBe(1100);
  expect(commands[1].peerIdHex).toBe("full-PC1");
  expect(app.accessibility("id:peer-jitter-policy-PC1-latency")!.pressed).toBe("true");
  await app.press("id:peer-jitter-policy-PC1-stability");
  await app.wait(50);
  expect(commands[2].priority).toBe("stability");
  expect(commands[2].peerIdHex).toBe("full-PC1");
  await app.press("id:peer-PC1");
  await app.press("id:peer-PC2");
  expect(app.layout("id:peer-jitter-policy-PC1")).toBeNull();
  expect(app.accessibility("id:peer-jitter-policy-PC2-stability")!.pressed).toBe("true");
  await app.press("id:peer-jitter-policy-PC2-latency");
  await app.wait(50);
  expect(commands[3].peerIdHex).toBe("full-PC2");
  expect(commands[3].priority).toBe("latency");
  await app.press("id:disconnect-PC2");
  await app.waitFor("text:正在接收 · 1 台主机");
  expect(commands[4].cmd).toBe("peer.disconnect");
  expect(commands[4].peerIdHex).toBe("full-PC2");
  expect(commands.map((c) => c.cmd)).not.toContain("service.stop");
});

test("four sources include muted streams and all eight slots produce a limit message", async () => {
  const peers = Array.from({ length: 8 }, (_, index) => peer("主机" + index, "PC" + index, "10.1.0." + index));
  peers[2].localGainPermille = 0;
  const { app, state, commands } = await setup({ peers: peers.slice(0, 4) });
  await app.waitFor("text:正在接收 · 4 台主机");
  expect(app.texts()).toContain("已静音");
  state.peers = peers;
  await app.waitFor("text:正在接收 · 8 台主机");
  await app.press("id:manual-connect");
  await app.waitFor("text:已达到 8 路上限");
  await app.press("id:form-confirm");
  expect(commands.length).toBe(0);
});

test("duplicate manual address is rejected and partial failure retries only that host", async () => {
  const { app, commands } = await setup({
    peers: [living, study],
    sender: { ...makeState().sender, receiveRequest: true, targetAddr: "10.1.0.1", connectFailure: "timeout" },
  });
  await app.waitFor("text:正在接收 · 2 台主机 · 1 路失败");
  await app.press("id:manual-connect");
  await app.type("id:host-address-input", "192.168.1.10");
  await app.waitFor("text:已连接到该主机");
  await app.press("id:form-cancel");
  await app.wait(100);
  await app.press("id:retry-connect");
  await app.wait(50);
  expect(commands.length).toBe(1);
  expect(commands[0].addr).toBe("10.1.0.1");
  await app.waitFor("text:正在接收 · 2 台主机");
});

test("browsing either tab keeps the current role until explicitly switched", async () => {
  const { app, commands } = await setup({
    history,
    peers: [living],
    discovery: withDiscoveredHost(makeState()).discovery,
  }, 360, 780);
  await app.press("id:tab-send");
  await app.waitFor("id:switch-to-broadcast");
  expectFirstScreen(app, "id:switch-to-broadcast", 48, 780);
  expect(app.texts()).toContain("正在接收 · 1 台主机");
  expect(app.layout("id:capture-microphone")).toBeNull();
  await app.press("id:tab-receive");
  await app.waitFor("id:peer-PC1");
  expect(commands).toEqual([]);
  await app.press("id:tab-send");
  await app.press("id:switch-to-broadcast");
  await app.waitFor("id:capture-microphone");
  expect(app.texts()).not.toContain("历史记录");
  expect(app.texts()).not.toContain(living.name);
  for (const id of ["manual-connect", "discovery-refresh-button", "discover-connect-HOST0001"]) {
    expect(app.layout("id:" + id)).toBeNull();
  }
  expect(app.texts()).toContain("广播");
  expect(app.layout("id:send-primary-action")).toBeNull();
  for (const id of ["capture-off", "capture-microphone", "capture-loopback"]) {
    expectFirstScreen(app, "id:" + id, 48, 780);
  }
  await app.press("id:capture-microphone");
  await app.waitFor("text:广播已开启 · 等待接入");
  await app.press("id:tab-settings");
  await app.press("id:tab-send");
  await app.waitFor("text:采集中");
  await app.press("id:tab-receive");
  await app.waitFor("id:switch-to-receive");
  expect(app.layout("id:manual-connect")).toBeNull();
  expect(app.texts()).toContain("切换后将停止音频采集和广播。");
  expect(commands.length).toBe(2);
  await app.press("id:switch-to-receive");
  await app.waitFor("id:manual-connect");
  expect(commands.map((c) => c.cmd)).toEqual(["role.select", "capture.select", "role.select"]);
  expect(commands[0].role).toBe("send");
  expect(commands[2].role).toBe("receive");
});

test("broadcast shows every receiver, keeps source controls and can disconnect one", async () => {
  const base = makeState();
  const { app, state, commands } = await setup({
    service: { ...base.service, running: true, sendMode: true },
    capture: { ...base.capture, projectionDenied: true },
  });
  await app.waitFor("text:无法使用系统内录");
  await app.press("text:改用麦克风");
  await app.waitFor("text:采集中");
  expect(commands[0].source).toBe("microphone");
  state.peers = [living, study].map((item) => ({ ...item, broadcasting: true }));
  state.sender.sending = true;
  await app.waitFor("text:正在广播给 2 台设备");
  await app.press("id:tab-receive");
  await app.waitFor("id:switch-to-receive");
  expect(app.texts()).toContain("正在广播给 2 台设备");
  expect(app.texts()).toContain("切换后将停止广播并断开连接。");
  expect(app.layout("id:discovery-refresh-button")).toBeNull();
  await app.press("id:tab-send");
  await app.waitFor("id:peer-PC2");
  expect(commands.length).toBe(1);
  expect(app.texts()).toContain(living.name);
  expect(app.texts()).toContain(study.name);
  expect(app.layout("id:peer-action-PC1")).toBeNull();
  expect(app.layout("id:send-primary-action")).toBeNull();
  await app.press("id:mute-sender");
  await app.waitFor("text:取消静音");
  await app.press("id:peer-PC2");
  await app.waitFor("id:disconnect-PC2");
  await app.press("id:disconnect-PC2");
  await app.waitFor("text:正在广播给 1 台设备");
  expect(app.texts()).toContain(living.name);
  expect(commands[2].peerIdHex).toBe("full-PC2");
  await app.press("id:capture-off");
  expect(commands.map((c) => c.cmd)).toEqual([
    "capture.select", "sender.toggleMute", "peer.disconnect", "capture.select",
  ]);
});

test("playing rows use aligned speakers for long and short peer names", async () => {
  const pc = { ...living, name: "AudioLink · GOTKICRY_WORK" };
  const { app } = await setup({
    peers: [pc, { ...study, name: "PHK110" }, peer("This is a much longer device name", "PC3", "192.168.3.75")],
    history: [{ ...history[0], id: "OLD", name: "AudioLink · OLD_PC" }],
    discovery: { scanning: false, failed: false, hosts: [
      { id: "WIN", name: "AudioLink · NEW_PC", addr: "192.168.3.80:58290", compatible: true },
    ] },
  }, 360, 840);
  await app.waitFor("text:GOTKICRY_WORK");
  expect(app.texts()).toContain("OLD_PC");
  expect(app.texts()).toContain("NEW_PC");
  expect(app.texts()).not.toContain("播放中");
  const short = app.layout("id:peer-action-PC2")!;
  for (const id of ["PC1", "PC3"]) {
    const speaker = app.layout("id:peer-action-" + id)!;
    const row = app.layout("id:peer-" + id)!;
    expect(speaker.clipped).toBe(false);
    expect(Math.abs(speaker.x - short.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(speaker.y + speaker.height / 2 - row.y - row.height / 2)).toBeLessThanOrEqual(1);
  }
});

test("settings rename, update and live return strip read the same snapshot", async () => {
  const { app, commands } = await setup({ peers: [living, study] });
  await app.press("id:tab-settings");
  await app.waitFor("text:设备名称");
  expect(app.texts()).not.toContain("延迟策略");
  expect(app.texts()).toContain("1.0.2-alpha.2 · debug");
  await app.press("id:edit-device-name");
  await app.waitFor("id:device-name-input");
  await app.type("id:device-name-input", "Z");
  await app.press("id:form-confirm");
  await app.wait(100);
  expect(commands[0].cmd).toBe("settings.setDeviceName");
  expect(String(commands[0].name).endsWith("Z")).toBe(true);
  await app.press("id:update-action");
  await app.waitFor("text:已是最新版本（1.0.2-alpha.2）");
  expect(commands[1].cmd).toBe("update.check");
  await app.press("id:view-receive");
  await app.waitFor("text:已连接主机");
  expect(app.texts()).toContain(String(commands[0].name) + " · ABCD1234");
});

test("manual connection and foreground follow system appearance", async () => {
  const { app } = await setup();
  expect(app.viewStyle("id:manual-connect")!.backgroundColor?.toLowerCase()).toBe("#e9e9eeff");
  await app.setColorScheme("dark");
  expect(app.viewStyle("id:manual-connect")!.backgroundColor?.toLowerCase()).toBe("#2c2c2eff");
});

test("bridge errors are shown explicitly instead of mock data", async () => {
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({
          ok: false,
          api: 4,
          error: { code: "E_BUSY", message: "host busy" },
        }),
        "audiolink.v1.command": () => ({ ok: true, api: 1, result: {} }),
      },
    },
  });
  await app.waitFor("text:宿主拒绝了该命令：host busy");
  expect(app.layout("id:manual-connect")).toBeNull();
});

test("api mismatch reports a version error", async () => {
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 1, state: makeState() }),
        "audiolink.v1.command": () => ({ ok: true, api: 1, result: {} }),
      },
    },
  });
  await app.waitFor("text:宿主通道协议版本不匹配");
});
