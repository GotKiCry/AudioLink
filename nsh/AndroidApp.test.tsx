import { expect, open, test } from "nsh/test";
import type { HostSnapshot } from "./src/host";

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
    settings: { lowLatencyEnabled: false },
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

test("embedded Android shell renders real host state and drives service commands", async () => {
  let state = makeState();
  const commands: { cmd: string; args: Record<string, unknown> }[] = [];
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: 390,
    height: 1800,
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

  await app.press("text:开始接收");
  await app.waitFor("text:正在监听 · 等待主机连接");
  expect(app.texts()).toContain("PJZ110 · ABCD1234");
  expect(app.texts()).toContain("停止接收");
  expect(app.texts()).toContain("48000 Hz");
  expect(app.texts()).toContain("960 帧");
  expect(commands.map((c) => c.cmd)).toContain("service.start");

  await app.press("text:停止接收");
  await app.waitFor("text:前台服务未启动");
  expect(commands.map((c) => c.cmd)).toContain("service.stop");
});

test("send tab exposes capture source, connect and stream commands", async () => {
  let state = makeState();
  const commands: { cmd: string; args: Record<string, unknown> }[] = [];
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: 390,
    height: 1800,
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
  await app.press("text:发送");
  await app.waitFor("text:发送源");
  expect(app.texts()).toContain("未连接主机");

  await app.press("text:系统内录");
  await app.waitFor("text:系统内录 · 等待授权");
  expect(commands.find((c) => c.cmd === "capture.select")?.args.source).toBe("systemLoopback");

  await app.type("id:host-address-input", "192.168.1.5");
  await app.press("text:连接主机");
  await app.waitFor("text:已连接 · 未推流");
  expect(commands.find((c) => c.cmd === "sender.connect")?.args.addr).toBe("192.168.1.5");

  await app.press("text:开始推流");
  await app.waitFor("text:停止推流");
  await app.waitFor("text:发送中");
  expect(commands.map((c) => c.cmd)).toContain("sender.startSend");
});

test("bridge errors are shown explicitly instead of mock data", async () => {
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: 390,
    height: 844,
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
    width: 390,
    height: 844,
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

test("settings page switches shell and toggles low latency preference", async () => {
  let state = makeState();
  const commands: string[] = [];
  const app = await open("./AndroidApp.tsx", {
    platform: "android",
    width: 390,
    height: 844,
    locale: "zh-CN",
    host: {
      handlers: {
        "audiolink.v1.state": () => ({ ok: true, api: 1, state }),
        "audiolink.v1.command": (data: unknown) => {
          const map = data as Record<string, unknown>;
          commands.push(String(map.cmd));
          if (map.cmd === "settings.setLowLatency") {
            state = makeState({
              ...state,
              settings: { lowLatencyEnabled: map.enabled === true },
            });
          } else if (map.cmd === "update.check") {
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
  await app.press("text:设置");
  await app.waitFor("text:切换后自动重启音频引擎立即生效，当前发送/接收会短暂中断。");
  expect(app.texts()).toContain("低延迟模式");
  expect(app.texts()).toContain("界面外壳");
  expect(app.texts()).toContain("1.0.2-alpha.2 · debug");

  await app.press("text:已关闭");
  await app.waitFor("text:已开启");
  expect(commands).toContain("settings.setLowLatency");

  await app.press("text:检查更新");
  await app.waitFor("text:已是最新版本（1.0.2-alpha.2）");
  expect(commands).toContain("update.check");

  await app.press("text:切换到经典界面");
  // Command is dispatched; the host recreates the activity in the real app.
  await app.wait(50);
  expect(commands).toContain("shell.useLegacy");
});
