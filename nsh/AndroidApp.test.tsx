import { expect, open, test, type App } from "nsh/test";
import type { HostSnapshot } from "./src/host";

const VIEWPORT_WIDTH = 390;
const VIEWPORT_HEIGHT = 844;

function makeState(overrides: Partial<HostSnapshot> = {}): HostSnapshot {
  return {
    api: 1,
    host: { platform: "android", versionName: "1.0.2-alpha.2", debug: true, shell: "nsh" },
    service: {
      running: false,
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
    peersNote: "",
    capture: {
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
      peerIdShort: "",
      peerState: "",
      peerStateLabel: "",
      sending: false,
      note: "",
      error: "",
      sessionDropped: false,
      sessionInbound: false,
      manualStopFor: "",
      autoStartedFor: "",
      hasSession: false,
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

test("receive first screen shows address, connect, discovered host and primary action without scrolling", async () => {
  const state = withDiscoveredHost(makeState());
  const commands: { cmd: string; args: Record<string, unknown> }[] = [];
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 1, state }),
        "audiolink.v1.command": (data: unknown) => {
          const map = data as Record<string, unknown>;
          commands.push({ cmd: String(map.cmd), args: map });
          return { ok: true, api: 1, result: { accepted: true, command: map.cmd, message: "" } };
        },
      },
    },
  });

  await app.waitFor("text:连接其他设备");
  await app.waitFor("text:书房电脑");
  expect(app.texts()).toContain("192.168.3.10:58290");
  expect(app.texts()).toContain("开始接收");
  expect(app.texts()).toContain("前台服务未启动");

  // The whole connect entry and the receive main action fit the first screen
  // at 390×844 with no scroll: address input, connect button, discovered host
  // row/button, status row and primary action.
  expectFirstScreen(app, "id:host-address-input", 44);
  expectFirstScreen(app, "id:connect-host-button", 44);
  expectFirstScreen(app, "id:discovered-host-HOST0001", 44);
  expectFirstScreen(app, "id:discover-connect-HOST0001", 44);
  expectFirstScreen(app, "id:receive-primary-action", 48);
  const status = app.layout("id:receive-status");
  expect(status).not.toBeNull();
  expect(status!.clipped).toBe(false);
  expect(status!.y + status!.height).toBeLessThanOrEqual(app.layout("id:receive-primary-action")!.y);

  // The connect entry is ordered before the secondary audio/metrics area.
  const input = app.layout("id:host-address-input")!;
  const connect = app.layout("id:connect-host-button")!;
  const primary = app.layout("id:receive-primary-action")!;
  expect(input.y).toBeLessThan(primary.y);
  expect(connect.y).toBeLessThan(primary.y);

  // Discovered hosts are directly connectable from the first screen.
  await app.press("id:discover-connect-HOST0001");
  await app.wait(50);
  expect(commands.find((c) => c.cmd === "sender.connect")?.args.addr).toBe(
    "192.168.3.10:58290",
  );
});

test("receive first screen controls are usable by touch target size and accessibility roles", async () => {
  const state = withDiscoveredHost(makeState());
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 1, state }),
        "audiolink.v1.command": () => ({ ok: true, api: 1, result: {} }),
      },
    },
  });
  await app.waitFor("text:连接其他设备");

  const primary = app.layout("id:receive-primary-action")!;
  expect(primary.height).toBeGreaterThanOrEqual(48);
  expect(primary.width).toBeGreaterThanOrEqual(44);
  const input = app.accessibility("id:host-address-input");
  expect(input).not.toBeNull();
  expect(input!.label).toBe("主机地址");
  const tabs = app.accessibility("id:tab-bar");
  expect(tabs).not.toBeNull();
  expect(tabs!.role).toBe("tablist");
  expect(tabs!.children.length).toBe(3);
  expect(tabs!.children.map((child) => child.name)).toEqual(["接收", "发送", "设置"]);
  const selected = tabs!.children.find((child) => child.selected);
  expect(selected?.name).toBe("接收");
});

test("compact 360×780 phone keeps the connect entry and send controls on the first screen", async () => {
  const base = withDiscoveredHost(makeState());
  const state = makeState({
    ...base,
    capture: { ...base.capture, selection: "systemLoopback", state: "AwaitingPermission" },
  });
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: 360,
    height: 780,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 1, state }),
        "audiolink.v1.command": () => ({ ok: true, api: 1, result: {} }),
      },
    },
  });
  await app.waitFor("text:连接其他设备");
  expectFirstScreen(app, "id:host-address-input", 44, 780);
  expectFirstScreen(app, "id:connect-host-button", 44, 780);
  expectFirstScreen(app, "id:discover-connect-HOST0001", 44, 780);
  expectFirstScreen(app, "id:receive-primary-action", 48, 780);

  await app.press("id:tab-send");
  await app.waitFor("text:发送源");
  expectFirstScreen(app, "id:host-address-input", 44, 780);
  expectFirstScreen(app, "id:connect-host-button", 44, 780);
  expectFirstScreen(app, "id:send-primary-action", 48, 780);
  expectFirstScreen(app, "id:capture-loopback", 44, 780);
  expect(app.texts()).toContain("系统内录 · 等待授权");
});

test("embedded Android shell renders real host state and drives service commands", async () => {
  let state = makeState();
  const commands: { cmd: string; args: Record<string, unknown> }[] = [];
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 1, state }),
        "audiolink.v1.command": (data: unknown) => {
          const map = data as Record<string, unknown>;
          commands.push({ cmd: String(map.cmd), args: map });
          if (map.cmd === "service.start") {
            state = makeState({
              service: {
                ...state.service,
                running: true,
                playing: true,
                sampleRate: 48_000,
                channelCount: 2,
                actualBufferFrames: 960,
                framesWritten: 12_345,
                ringBufferedFrames: 960,
                ringCapacityFrames: 2_880,
                queueTargetFrames: 1_440,
              },
              engine: { ...state.engine, running: true },
            });
          } else if (map.cmd === "service.stop") {
            state = makeState();
          }
          return { ok: true, api: 1, result: { accepted: true, command: map.cmd, message: "" } };
        },
      },
    },
  });

  await app.waitFor("text:前台服务未启动");
  expect(app.texts()).toContain("开始接收");
  expect(app.texts()).toContain("引擎未启动");
  expect(app.texts()).toContain("尚未连接设备");

  await app.press("id:receive-primary-action");
  await app.waitFor("text:正在监听 · 等待主机连接");
  expect(app.texts()).toContain("PJZ110 · ABCD1234");
  expect(app.texts()).toContain("停止接收");
  expect(app.texts().filter((text) => text === "前台服务未启动").length).toBe(0);
  expect(app.texts()).toContain("48000 Hz");
  expect(app.texts()).toContain("960 帧");
  expect(commands.map((c) => c.cmd)).toContain("service.start");

  await app.press("id:receive-primary-action");
  await app.waitFor("text:前台服务未启动");
  expect(commands.map((c) => c.cmd)).toContain("service.stop");
});

test("send first screen exposes connect, capture source and stream primary action without scrolling", async () => {
  let state = withDiscoveredHost(makeState());
  const commands: { cmd: string; args: Record<string, unknown> }[] = [];
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 1, state }),
        "audiolink.v1.command": (data: unknown) => {
          const map = data as Record<string, unknown>;
          commands.push({ cmd: String(map.cmd), args: map });
          if (map.cmd === "capture.select") {
            state = makeState({
              ...state,
              capture: {
                ...state.capture,
                selection: map.source as "off" | "microphone" | "systemLoopback",
                state: "AwaitingPermission",
              },
            });
          } else if (map.cmd === "sender.connect") {
            state = makeState({
              ...state,
              engine: { ...state.engine, running: true },
              sender: {
                ...state.sender,
                targetAddr: String(map.addr),
                peerIdShort: "PEER0001",
                peerState: "streaming",
                peerStateLabel: "已连接",
                hasSession: true,
              },
              peers: [
                {
                  idHex: "full-peer-hex",
                  idShort: "PEER0001",
                  name: "客厅电脑",
                  addr: String(map.addr),
                  state: "streaming",
                  stateLabel: "已连接",
                  streaming: true,
                  e2eLatencyUs: 25_000,
                  bitrateBps: 160_000,
                  lossPctX100: 50,
                  rttUs: 12_000,
                  localGainPermille: 1000,
                  negotiatedFrameMs: 20,
                  jitterMaxMs: 120,
                  jitterPriority: "latency",
                },
              ],
            });
          } else if (map.cmd === "sender.startSend") {
            state = makeState({
              ...state,
              capture: { ...state.capture, state: "Running" },
              sender: { ...state.sender, sending: true },
            });
          }
          return { ok: true, api: 1, result: { accepted: true, command: map.cmd, message: "" } };
        },
      },
    },
  });

  await app.waitFor("text:开始接收");
  await app.press("id:tab-send");
  await app.waitFor("text:发送源");
  expect(app.texts()).toContain("未连接主机");

  expectFirstScreen(app, "id:host-address-input", 44);
  expectFirstScreen(app, "id:connect-host-button", 44);
  expectFirstScreen(app, "id:discover-connect-HOST0001", 44);
  expectFirstScreen(app, "id:send-primary-action", 48);
  expectFirstScreen(app, "id:capture-off", 44);
  expectFirstScreen(app, "id:capture-microphone", 44);
  expectFirstScreen(app, "id:capture-loopback", 44);

  await app.press("id:capture-loopback");
  await app.waitFor("text:系统内录 · 等待授权");
  expect(commands.find((c) => c.cmd === "capture.select")?.args.source).toBe("systemLoopback");

  await app.type("id:host-address-input", "192.168.1.5");
  await app.press("id:connect-host-button");
  await app.waitFor("text:已连接 · 未推流");
  expect(commands.find((c) => c.cmd === "sender.connect")?.args.addr).toBe("192.168.1.5");

  await app.press("id:send-primary-action");
  await app.waitFor("text:停止推流");
  await app.waitFor("text:发送中");
  expect(commands.map((c) => c.cmd)).toContain("sender.startSend");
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
          api: 1,
          error: { code: "E_BUSY", message: "host busy" },
        }),
        "audiolink.v1.command": () => ({ ok: true, api: 1, result: {} }),
      },
    },
  });
  await app.waitFor("text:宿主拒绝了该命令：host busy");
  expect(app.texts()).toContain("操作失败");
});

test("api mismatch reports a version error", async () => {
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 2, state: makeState() }),
        "audiolink.v1.command": () => ({ ok: true, api: 1, result: {} }),
      },
    },
  });
  await app.waitFor("text:宿主通道协议版本不匹配");
});

test("settings tab has no global jitter block and still checks updates", async () => {
  let state = makeState();
  const commands: { cmd: string; args: Record<string, unknown> }[] = [];
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 1, state }),
        "audiolink.v1.command": (data: unknown) => {
          const map = data as Record<string, unknown>;
          commands.push({ cmd: String(map.cmd), args: map });
          if (map.cmd === "update.check") {
            state = makeState({
              ...state,
              update: { ...state.update, state: "upToDate" },
            });
          }
          return { ok: true, api: 1, result: { accepted: true, command: map.cmd, message: "" } };
        },
      },
    },
  });

  await app.waitFor("text:设置");
  await app.press("id:tab-settings");
  await app.waitFor("text:软件更新");
  expect(app.texts()).not.toContain("抖动缓冲策略");
  expect(app.texts()).not.toContain("延迟优先（120 ms）");
  expect(app.texts()).not.toContain("稳定优先（250 ms）");
  expect(app.layout("id:jitter-priority-latency")).toBeNull();
  expect(app.layout("id:jitter-priority-stability")).toBeNull();
  expect(app.texts()).not.toContain("切换后自动重启音频引擎");
  expect(app.texts()).not.toContain("低延迟模式");
  expect(app.texts()).toContain("1.0.2-alpha.2 · debug");
  expect(app.texts()).not.toContain("界面外壳");
  expect(app.texts()).not.toContain("切换到经典界面");

  await app.press("text:检查更新");
  await app.waitFor("text:已是最新版本（1.0.2-alpha.2）");
  expect(commands.map((c) => c.cmd)).toContain("update.check");
  expect(commands.map((c) => c.cmd)).not.toContain("shell.useLegacy");
  expect(commands.map((c) => c.cmd)).not.toContain("settings.setJitterPriority");

  // The settings tab keeps the tab bar visible for direct navigation.
  const tabBar = app.layout("id:tab-bar");
  expect(tabBar).not.toBeNull();
  expect(tabBar!.clipped).toBe(false);
  await app.press("id:tab-receive");
  await app.waitFor("text:开始接收");
});

test("per-device jitter selectors stay independent and sync per peer without a global command", async () => {
  const base = makeState();
  const peerA = {
    idHex: "aaaa0001",
    idShort: "PEERAAAA",
    name: "客厅电脑",
    addr: "192.168.3.10:58290",
    state: "streaming",
    stateLabel: "已连接",
    streaming: true,
    e2eLatencyUs: 25_000,
    bitrateBps: 160_000,
    lossPctX100: 50,
    rttUs: 12_000,
    localGainPermille: 1000,
    negotiatedFrameMs: 10,
    jitterMaxMs: 120,
    jitterPriority: "latency" as const,
  };
  const peerB = {
    idHex: "bbbb0002",
    idShort: "PEERBBBB",
    name: "书房手机",
    addr: "192.168.3.11:58290",
    state: "streaming",
    stateLabel: "已连接",
    streaming: true,
    e2eLatencyUs: 30_000,
    bitrateBps: 150_000,
    lossPctX100: 0,
    rttUs: 15_000,
    localGainPermille: 1000,
    negotiatedFrameMs: 10,
    jitterMaxMs: 250,
    jitterPriority: "stability" as const,
  };
  let state = makeState({
    ...base,
    service: { ...base.service, running: true, playing: true },
    engine: { ...base.engine, running: true },
    peers: [peerA, peerB],
  });
  const commands: { cmd: string; args: Record<string, unknown> }[] = [];
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 1, state }),
        "audiolink.v1.command": (data: unknown) => {
          const map = data as Record<string, unknown>;
          commands.push({ cmd: String(map.cmd), args: map });
          if (map.cmd === "settings.setPeerJitterPriority") {
            const target = String(map.peerIdHex);
            const priority = map.priority === "stability" ? "stability" : "latency";
            state = {
              ...state,
              peers: state.peers.map((peer) =>
                peer.idHex === target
                  ? {
                      ...peer,
                      jitterPriority: priority,
                      jitterMaxMs: priority === "stability" ? 250 : 120,
                    }
                  : peer,
              ),
            };
          }
          return { ok: true, api: 1, result: { accepted: true, command: map.cmd, message: "" } };
        },
      },
    },
  });

  await app.waitFor("text:客厅电脑");
  await app.waitFor("text:书房手机");
  const selectorA = app.accessibility("id:peer-jitter-policy-PEERAAAA");
  const selectorB = app.accessibility("id:peer-jitter-policy-PEERBBBB");
  expect(selectorA).not.toBeNull();
  expect(selectorB).not.toBeNull();
  expect(app.layout("id:peer-jitter-policy-PEERAAAA-latency")).not.toBeNull();
  expect(app.layout("id:peer-jitter-policy-PEERAAAA-stability")).not.toBeNull();
  expect(app.layout("id:peer-jitter-policy-PEERBBBB-latency")).not.toBeNull();
  expect(app.layout("id:peer-jitter-policy-PEERBBBB-stability")).not.toBeNull();
  expect(app.texts()).toContain("此设备的抖动缓冲策略");
  expect(app.texts().some((text) => text.includes("自动同步到对端"))).toBe(true);

  // Each row carries its own current channel policy; no global page control exists.
  const latencyButtonsA = app.accessibility("id:peer-jitter-policy-PEERAAAA-latency");
  const stabilityButtonsB = app.accessibility("id:peer-jitter-policy-PEERBBBB-stability");
  expect(latencyButtonsA).not.toBeNull();
  expect(stabilityButtonsB).not.toBeNull();
  expect(latencyButtonsA!.pressed).toBe("true");
  expect(stabilityButtonsB!.pressed).toBe("true");
  expect(app.accessibility("id:peer-jitter-policy-PEERAAAA-stability")!.pressed).toBe("false");
  expect(app.accessibility("id:peer-jitter-policy-PEERBBBB-latency")!.pressed).toBe("false");
  expect(app.layout("id:jitter-priority-latency")).toBeNull();
  expect(app.layout("id:jitter-priority-stability")).toBeNull();

  // Changing only the second device's policy sends the per-peer command with its fingerprint.
  await app.press("id:peer-jitter-policy-PEERBBBB-latency");
  await app.wait(50);
  const jitterCommands = commands.filter((c) => c.cmd === "settings.setPeerJitterPriority");
  expect(jitterCommands.length).toBe(1);
  expect(jitterCommands[0].args.peerIdHex).toBe("bbbb0002");
  expect(jitterCommands[0].args.priority).toBe("latency");
  expect(commands.map((c) => c.cmd)).not.toContain("settings.setJitterPriority");
  expect(commands.map((c) => c.cmd)).not.toContain("settings.setLowLatency");
  await app.waitFor("text:延迟优先（120 ms）");

  // Changing the first device's policy now affects only the target fingerprint.
  await app.press("id:peer-jitter-policy-PEERAAAA-stability");
  await app.wait(50);
  const allJitterCommands = commands.filter((c) => c.cmd === "settings.setPeerJitterPriority");
  expect(allJitterCommands.map((c) => c.args.peerIdHex)).toEqual(["bbbb0002", "aaaa0001"]);
  expect(allJitterCommands.map((c) => c.args.priority)).toEqual(["latency", "stability"]);
  expect(state.peers.find((peer) => peer.idHex === "bbbb0002")?.jitterMaxMs).toBe(120);
  expect(state.peers.find((peer) => peer.idHex === "aaaa0001")?.jitterMaxMs).toBe(250);
});

test("dark appearance switches semantic tokens with the system scheme", async () => {
  const state = makeState();
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: VIEWPORT_WIDTH,
    height: VIEWPORT_HEIGHT,
    locale: "zh-CN",
    colorScheme: "light",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 1, state }),
        "audiolink.v1.command": () => ({ ok: true, api: 1, result: {} }),
      },
    },
  });
  await app.waitFor("text:连接其他设备");
  const light = app.viewStyle("id:receive-primary-action");
  expect(light).not.toBeNull();
  expect(light!.backgroundColor?.toLowerCase()).toBe("#0071ecff");

  await app.setColorScheme("dark");
  const dark = app.viewStyle("id:receive-primary-action");
  expect(dark).not.toBeNull();
  expect(dark!.backgroundColor?.toLowerCase()).toBe("#0974dfff");
});
