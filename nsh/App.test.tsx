import { expect, open, test } from "nsh/test";
import { Core } from "audiolink-nsh-bridge";
import { fitPlacement, parseSavedPlacement } from "./src/windowState";

type Snapshot = ReturnType<typeof Core.snapshot>;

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

test("desktop console renders the real core state and toggles broadcast", async () => {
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
  expect(app.texts()).toContain("尚无活动流");

  // Start from a known paused state (service state is shared across cases).
  if (Core.snapshot().broadcasting) {
    await app.press("text:暂停广播");
    await waitSnapshot((next) => !next.broadcasting);
  }
  expect(app.texts()).toContain("开始广播");

  await app.press("text:开始广播");
  await waitSnapshot((next) => next.broadcasting);
  expect(Core.snapshot().broadcastTargets).toBe(0);
  await app.waitFor("text:暂停广播");
  expect(app.texts()).toContain("已开启广播 · 等待对端");

  await app.press("text:暂停广播");
  await waitSnapshot((next) => !next.broadcasting);
  await app.waitFor("text:开始广播");
  expect(app.texts()).toContain("未在广播");
});

test("compact phone layout switches between broadcast and receive with honest empties", async () => {
  const app = await open("./App.tsx", {
    platform: "android",
    locale: "zh-CN",
  });

  await waitSnapshot((snapshot) => snapshot.phase === "running");
  expect(app.texts()).toContain("广播");
  expect(app.texts()).toContain("尚未连接设备");

  await app.press("text:接收");
  await app.waitFor("text:未在接收");
  expect(app.texts()).toContain("等待主机开始广播");
  expect(app.texts()).toContain("未在接收");

  await app.press("text:广播");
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
  expect(app.texts()).toContain("低延迟模式");
  expect(app.texts().some((text) => text.includes("切换后会自动重启音频引擎立即生效"))).toBe(true);
  expect(app.texts()).toContain("软件更新");
  expect(app.texts()).toContain("打开日志目录");
  expect(app.texts()).toContain("导出日志");
  expect(app.texts()).toContain("数据目录");
  expect(app.texts().some((text) => text.includes("NSH 数据目录："))).toBe(true);
  // NSH settings only come from its own directory; there is no legacy UI.
  expect(app.texts().some((text) => text.includes("旧 Tauri") || text.includes("旧版身份"))).toBe(false);
  expect(app.texts()).not.toContain("导入旧版身份到 NSH");
  const settings = Core.settings();
  expect(settings.lowLatencySource === "legacy-tauri-import").toBe(false);
  const keys = Object.keys(settings);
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
  await app.waitFor("text:已是最新版本（0.1.0）");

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

test("toggling low latency restarts the running core engine and applies the new frame length", async () => {
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "zh-CN",
  });

  await waitSnapshot((snapshot) => snapshot.phase === "running");
  const initial = Core.settings().lowLatency;
  const expectedFrame = initial ? "20 ms" : "10 ms";
  await app.press("text:设置");
  await app.waitFor("text:关闭到托盘");
  await app.press("text:低延迟模式");
  await waitSnapshot(
    (snapshot) =>
      snapshot.phase === "running" &&
      snapshot.codecSummary.includes(expectedFrame) &&
      (snapshot.notice.includes("已生效") || snapshot.notice.includes("已切回标准模式")),
  );
  expect(Core.settings().lowLatency).toBe(!initial);
  expect(Core.snapshot().codecSummary.includes(expectedFrame)).toBe(true);
  // Wait for the 250 ms UI snapshot poll to leave the disabled restarting state.
  const waitEnabled = async () => {
    const started = Date.now();
    while (Date.now() - started < 3000) {
      if (!app.texts().some((text) => text.includes("正在重启音频引擎"))) return;
      await new Promise((resolve) => setTimeout(resolve, 50));
    }
    throw new Error("low latency row stayed in restarting state");
  };
  await waitEnabled();

  // Toggle back to leave the local settings unchanged for later runs.
  await app.press("text:低延迟模式");
  const restoredFrame = initial ? "10 ms" : "20 ms";
  await waitSnapshot(
    (snapshot) =>
      snapshot.phase === "running" &&
      snapshot.codecSummary.includes(restoredFrame) &&
      (snapshot.notice.includes("已生效") || snapshot.notice.includes("已切回标准模式")),
  );
  expect(Core.settings().lowLatency).toBe(initial);
  expect(Core.snapshot().codecSummary.includes(restoredFrame)).toBe(true);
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
