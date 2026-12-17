import { expect, open, test } from "nsh/test";

test("desktop console shows the broadcast state and pauses", async () => {
  const app = await open("./App.tsx", {
    platform: "windows",
    width: 1100,
    height: 720,
    locale: "zh-CN",
  });

  expect(app.texts()).toContain("系统声音");
  expect(app.texts()).toContain("正在广播给 2 台设备");
  expect(app.texts()).toContain("暂停广播");

  await app.press("text:暂停广播");
  expect(app.texts()).toContain("已暂停 · 连接保持");
  expect(app.texts()).toContain("开始广播");

  await app.press("text:开始广播");
  expect(app.texts()).toContain("正在广播给 2 台设备");
});

test("compact phone layout switches between broadcast and receive", async () => {
  const app = await open("./App.tsx", {
    platform: "android",
    locale: "zh-CN",
  });

  expect(app.texts()).toContain("客厅音箱");
  await app.press("text:接收");
  expect(app.texts()).toContain("等待局域网主机推流");
  await app.press("text:模拟接收客厅电脑");
  expect(app.texts()).toContain("正在接收 客厅电脑");
});
