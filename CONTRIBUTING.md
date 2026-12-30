# 贡献指南

> 这份文档只写**这个仓库特有的约定** —— 通用做法（分支、PR 礼节）不重复。
> 第一次进来请按 §1 的顺序读，能省掉大量来回。

---

## 1. 先读什么

| 顺序 | 文档 | 为什么 |
|---|---|---|
| 1 | [`docs/00-overview.md`](docs/00-overview.md) → [`docs/01-requirements.md`](docs/01-requirements.md) | 需求是契约：**不要凭常识改动契约**（例子见 §4 末尾） |
| 2 | [`docs/02-architecture.md`](docs/02-architecture.md) → [`docs/03-protocol.md`](docs/03-protocol.md) | 协议是跨端契约，改一处要三端齐动 |
| 3 | [`docs/10-handoff.md`](docs/10-handoff.md) 的 §4.0 | 最新进展与「下一步」，比任何摘要都新 |
| 4 | [`docs/06-dev-environment.md`](docs/06-dev-environment.md) | 环境与构建（含一份「血泪清单」） |
| 5 | [`docs/79`](docs/79-nsh-migration-m0.md)–[`docs/84`](docs/84-nsh-migration-m5.md)、[`docs/86`](docs/86-android-ui-redesign.md) | NSH 当前外壳迁移（M0–M5）与 Android 重设计/旧 Compose 删除；当前产品壳/设计基线/外部待办以 `docs/84`/`docs/86` 为准 |

---

## 2. 环境与构建

见 [`docs/06-dev-environment.md`](docs/06-dev-environment.md)。最短路径：

```powershell
cargo build --workspace                              # 内核
pwsh nsh/tools/nsh.ps1 check                         # 当前 NSH 外壳（Windows/Android bundle 共用 TSX + Rust 桥）
pwsh nsh/tools/nsh.ps1 test
pwsh nsh/tools/package-windows.ps1                   # Windows NSH 安装器/zip/更新归档（需 Inno Setup 6，见 nsh/README.md）
pwsh nsh/tools/build-android-bundle.ps1              # 改 AndroidApp.tsx/host 后重建嵌入 bundle
cd desktop; pnpm install; pnpm tauri dev             # legacy 旧 Tauri 桌面端（仅回退/维护）
pwsh android/scripts/build-rust.ps1                  # Android：先交叉编译 .so（双 ABI）
pwsh tools/gradlew.ps1 -JavaHome <JDK17> assembleDebug  # 再打 APK（本机 JAVA_HOME 可能是 11）
```

> 当前界面外壳是 NSH（`nsh/`，Apple 风格设计基线见 `docs/79` §6、`docs/86` 与 `nsh/theme.json`）；Android 旧 Compose UI 已删除，NSH 是唯一 Android UI；旧 `desktop/` 是 legacy/回退界面，不再新增功能。`nsh/` 是独立 Cargo workspace + 1.99.1 工具链，不在根 workspace 内，也不得加入根 workspace。

---

## 3. 改动前先想三件事

1. **这是不是跨端契约？** 协议帧、状态机语义、编解码参数都属于契约 —— 要同时改 Rust 内核、Kotlin 绑定/Android 侧与
   桌面端，并更新 [`docs/03-protocol.md`](docs/03-protocol.md) 与它的 golden vectors。
2. **有没有用户可见的行为变化？** 有的话，界面文案要走 `nsh/locales/app.yml`（NSH 壳中英都要给；Android 与 Windows 共用这份文案，legacy 桌面端在 `desktop/src/i18n.ts`），用户手册里对应的那一节也要跟着改（[`docs/manual/`](docs/manual/)）。
3. **这件事需要什么证据？** 交付物的验收方式写在它的 `docs/NN-*.md` 里；**拿不到的证据要写成「未验」清单**（§6）。

---

## 4. 门禁：提交前必须全绿

```powershell
cargo fmt --all --check        # ← 不是可选项。本地漏跑它，CI 一定会在 core-light 上红
cargo clippy --workspace --exclude audiolink-desktop --all-targets --all-features -- -D warnings
cargo nextest run --workspace --exclude audiolink-desktop --lib --tests
cargo clippy -p audiolink-desktop --all-targets --all-features -- -D warnings
cargo test -p audiolink-desktop
cd desktop; pnpm build          # legacy Tauri 前端（tsc 严格 + i18n 一致性检查 + vite）
pwsh nsh/tools/nsh.ps1 check     # 当前 NSH 外壳：TSX/Rust 检查
pwsh nsh/tools/nsh.ps1 test      # 当前 NSH 外壳：headless UI + Rust 单测
```

NSH 外壳改动额外跑上面两条 `nsh/tools/nsh.ps1`；改 Windows 打包/安装器/更新器再跑 `pwsh nsh/tools/package-windows.ps1`；Android 改动额外跑：`pwsh android/scripts/build-rust.ps1`（双 ABI）与 `pwsh tools/gradlew.ps1 -JavaHome <JDK17 路径> assembleDebug`；
发布相关改动（旧 Tauri）跑一次 `pwsh tools/tauri-portable.ps1 -Verify`。

> **一个真实的教训**：曾经有一次提交本地只跑了 clippy 与 test、没跑 `cargo fmt`，CI 的 core-light 直接红。
> 门禁清单是按「漏一个就会在 CI 上花一轮」写的，别挑着跑。

**关于需求契约**：`docs/01-requirements.md` 里的 FR 编号就是契约。曾经把「双 ABI」按常识理解成
arm64 + x86_64，读到 FR-40 才发现写的是 arm64 + armeabi-v7a —— **先读契约，再动代码**；要改契约就单独提出来并写清理由。

---

## 5. 提交信息

Conventional Commits：`feat(scope): ...` / `fix(scope): ...` / `docs(scope): ...` / `chore(scope): ...`。
正文写**为什么**，不写「改了哪几行」（diff 已经写过了）。

```text
fix(tools): correct three soak judging defects found by the 8h weak-network run

--tolerant left the bitrate criterion on: transient bitrate swings 205-427 kbps against a
320 kbps target, so a weak-network run could never pass. ...
```

---

## 6. 代码与文档约定

| 约定 | 说明 |
|---|---|
| 注释写「为什么」 | 「这里为什么这么写」「不这么写会怎样」比「这行做了什么」值钱得多；暂时没想清的写成 `TODO(范围)` |
| 不用 `unwrap` / `expect` / `panic` | clippy 已设为 `-D warnings` 拒绝；测试模块里 `#![allow(...)]` 即可 |
| 界面文案 | 当前 NSH 壳一律走 `nsh/locales/app.yml`（中英双份，`nsh check` 校验）；Android 旧 Compose `UiStrings.kt` 已随 UI 删除，legacy Tauri 走 `desktop/src/i18n.ts`（`pnpm build` 校验旧键集合） |
| 错误信息 | 人话 + 可操作（「打开设置失败：…」而不是 `Err(Store)`）；面向用户的串要双语 |
| 纯逻辑优先 | 能做成纯函数/纯状态机的（判定、协议编解码、混音）就别放 I/O；编排放 `bin/` 或集成测试 |
| 一个交付物一份文档 | `docs/NN-<主题>.md`：背景 → 做法 → 取舍 → 实测数字 → **未验清单** |
| 诚实记账 | 「未验」「已知取舍」「这次没给出通过」都要写进文档与看板，不要只写好消息 |
| 护栏要自证 | 新增校验/门禁时，给一次「故意改坏 → 变红」的证据（例：`desktop/scripts/check-i18n.mjs`） |

---

## 7. 看板

任务表在 [`tools/sync-board.ps1`](tools/sync-board.ps1)（PowerShell 数组，按**标题**幂等匹配）：

```powershell
pwsh tools/sync-board.ps1 -DryRun     # 先看会改什么
pwsh tools/sync-board.ps1             # 再同步
```

改完**必须远端核对**（脚本会报「新建/更新/说明更新」几条，但要自己确认）：

```powershell
gh project item-list 2 --owner GotKiCry --limit 300 --format json   # 数一遍状态分布
```

条目正文写**证据**：命令、数字、提交号、以及仍未验的部分。

---

## 8. 许可

AudioLink 自有代码与文档采用 MIT + No Capture License（MITNC-1.1）。提交贡献前请阅读 [LICENSE](LICENSE) 与 [NOTICE](NOTICE)。
新增依赖前先看许可；发布前跑一次：

```powershell
pwsh tools/license-audit.ps1 -Notices     # 生成 docs/compliance/THIRD-PARTY-NOTICES.md
```

被拒的许可（GPL 等）会让审计失败；不确定的判成 `notice` 并人工确认。详细规则见
[`docs/41-compliance-license-audit.md`](docs/41-compliance-license-audit.md)。
当前审计范围（M5 起）还合并了 `nsh/ext` 独立 workspace 的 cargo metadata，并把人工按 NSH v0.10.0 官方源码核对的 `nsh.aar`/`libnsh.so` 运行时组件清单（`docs/compliance/nsh-aar-components.md`）追加进报告与声明；发布前应同时确认 `android/app/src/main/assets/THIRD-PARTY-NOTICES.md` 与 `docs/compliance/THIRD-PARTY-NOTICES.md` 同步。
