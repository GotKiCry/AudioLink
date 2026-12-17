import { expect, open, test } from "nsh/test";
import { Core } from "audiolink-nsh-bridge";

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
