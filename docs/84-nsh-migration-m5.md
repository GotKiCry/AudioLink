# 84 · Native Shell（NSH）迁移 M5：迁移收尾（设计/文档收口、许可合规、已知缺陷修复）

> **2026-12-17 后续更新（历史事实保留）**：本文记录“旧 Android Compose UI 未物理删除”是 M5 当时状态；随后按 Owner 要求已完成 Android NSH 首屏重设计并删除旧 Compose UI/回退开关（`android/.../ui/`、`ShellPreference`、`NSH_SHELL_DEFAULT`、`shell.useLegacy`），NSH 为 Android 唯一 UI。详见 [`docs/86-android-ui-redesign.md`](86-android-ui-redesign.md)。
>
> 日期：2026-12-17　|　状态：M5 收尾完成（可安全落地项已交付；外部条件项明确列为 Owner 待办）　|　范围：`docs/`、`DESIGN.md`、`AGENTS.md`、`README.md`、`CONTRIBUTING.md`、`docs/design/README.md`、`docs/compliance/`、`nsh/`（桥接启动清理 + 打包脚本 + README + Cargo license 字段）、`tools/license-audit.ps1`、`android/app/libs/README.md`、`android/app/src/main/assets/THIRD-PARTY-NOTICES.md`、`desktop/AGENTS.md`、`android/AGENTS.md`、`docs/manual/*`；**不改 `core/` 协议/wire schema/golden vectors、不改 ALP/2、不改 `desktop/` 与 `android/` 源码/Service/FFI 契约、不提交密钥/keystore**
> 关联：M0 [`79-nsh-migration-m0.md`](79-nsh-migration-m0.md)、M1 [`80-nsh-migration-m1.md`](80-nsh-migration-m1.md)、M2 [`81-nsh-migration-m2.md`](81-nsh-migration-m2.md)、M3 [`82-nsh-migration-m3.md`](82-nsh-migration-m3.md)、M4 [`83-nsh-migration-m4.md`](83-nsh-migration-m4.md)；原始证据在 `target/evidence/nsh-m5/`（gitignored，按 `docs/AGENTS.md` 不入库）

## 0. 结论摘要

- **M5 已把“当前产品事实”收口清楚**：当前跨平台壳为 **NSH（Native Shell 0.10.0）+ `apple-design-skill` Apple 风格设计基线**（`docs/79` §6、`nsh/theme.json`、`nsh/src/design.ts`、`nsh/App.tsx`、`nsh/AndroidApp.tsx`）；旧 Fluent 2 / macOS HIG 规范与样张保留在 `docs/design/` 但明确标为**历史归档**；根 `DESIGN.md` frontmatter 与顶部“当前设计基线”已切换，旧 Fluent 2 原文保留在文末历史归档区块。
- **仓库导航/当前事实同步**：根 `AGENTS.md` 布局地图加入 `nsh/` 并标注 `desktop/` 与 Android 旧 Compose UI 为 legacy/过渡态；`README.md`、`CONTRIBUTING.md`、`docs/00-overview.md`、`docs/AGENTS.md`、`docs/manual/user-guide.{zh-CN,en-US}.md` 更新；`docs/81` §8 与 `docs/83` 状态补充 M4 结论（保持 UniFFI/JNA）与 M5 状态；`nsh/README.md` 增加 docs/79–84 索引与 M5 说明。
- **旧壳处置（安全归档，未物理删除）**：`desktop/`（旧 Tauri 桌面壳，Fluent 2）与 Android 旧 Compose UI 在文档与 `AGENTS.md` 中标记为 legacy/回退界面；**未删除** `android/` 的 Kotlin Service/四类 FGS/低延迟音频/MediaProjection/UniFFI/自更新与旧 Compose 回退入口（避免破坏 Android 构建/测试与用户回退路径），也未删除 `desktop/`（它仍是根 Cargo workspace 成员与 `.github/workflows/release.yml` 发布目标，删除需单独决策）。回滚方式见 §1.3。
- **许可合规已完成可自动化的部分并人工核对二进制 AAR**：
  - 扩展 `tools/license-audit.ps1`：合并 `nsh/ext/audiolink-nsh-bridge` 独立 workspace 的 `cargo metadata`（Rust 审计从 652 包变为 **839 包**）；在报告/声明末尾追加人工核对的 NSH AAR 运行时组件清单；修正 `-Notices` 同步时机（先生成后复制到 `android/app/src/main/assets/`）。
  - 结果：**Rust 839（allowed 820 / notice 19 / denied 0）、前端 154（allowed 151 / notice 3 / denied 0）、Android 114（allowed 113 / notice 1 / denied 0）**；NSH AAR 清单列出 NSH 0.10.0（Apache-2.0）、604 个可达 package 摘要（含 QuickJS-JIT / wgpu / naga / taffy / skrifa / resvg / tiny-skia / brotli / html5ever / syntect / ropey / imara-diff / vte / zstd / rustls / tokio 等）与非 Cargo 资产（KaTeX OFL-1.1 字体、emoji MIT + Unicode-3.0 数据）；**无 GPL/AGPL/SSPL 强 copyleft**；OFL-1.1 与混用表达式如实列为 `notice` 人工确认。
  - 完整组件表 `docs/compliance/nsh-aar-components.json`、摘要 `docs/compliance/nsh-aar-components.md`；`license-report.md`、`THIRD-PARTY-NOTICES.md` 与 `android/app/src/main/assets/THIRD-PARTY-NOTICES.md` 已同步（后两者 SHA-256 相同）。
- **已知缺陷已修复**：M3 遗留：Windows 自更新后旧可执行文件备份 `.nsh-updater-old-<pid>-AudioLink.exe`（约 37 MB）在卸载后残留（M3 证据 `install-uninstall-after-update.json`：卸载后安装目录仍有 `.nsh-updater-old-22620-AudioLink.exe` 37,121,536 B）。M5 在 `nsh/ext/audiolink-nsh-bridge/src/maintenance.rs` 增加启动时安全清理（仅匹配本应用 exe 的精确备份名，只删普通文件，不动目录/其他文件，删除失败则下次再试），并让 `nsh/tools/package-windows.ps1` 修补 NSH 生成的 Inno `.iss`：`[InstallDelete]`/`[UninstallDelete]` 加入 `{app}\.nsh-updater-old-*`，并在 `CurUninstallStepChanged` 加入 `NshDeleteUpdaterBackups` Pascal Script（实测 Inno 6.7.3 的 `[UninstallDelete]` 通配符未删除安装后新增的该前缀文件，故用 `FindFirst`/`DeleteFile` 只删本前缀普通文件兜底），最后用 ISCC `/O<out>` 重新编译覆盖 setup（修正 ISCC 默认写到 `<script>\Output\` 的问题）。新增两个 Rust 单测；`nsh test` 32 tests（31 passed / 1 skipped）；打包后的 exe 在隔离临时目录验证可删除模拟残留；最终 setup 静默安装→放入模拟残留→静默卸载验证残留被删、非本前缀用户文件保留、旧 Tauri 未受影响。
- **未完成/需 Owner 外部条件项绝不虚报**：Windows 代码签名证书与 signtool、生产更新公钥/签名密钥/feed/`latest.json` 发布流程、8h soak、受限未验交互（托盘菜单真实点击、键盘焦点、reduceMotion/fontScale 截图、多显示器热插拔等）、Android M2 未验项、AAR 大文件策略、NSH CI 工作流等全部列在 §5 checklist，没有标记为完成。
- **验证结果**：NSH `check`/`test`（32 tests: 31 passed/1 skipped）、Windows 打包/安装卸载清理、许可审计、Android `testDebugUnitTest`（282 tests 全过）与 `assembleDebug` 均通过；根门禁除 `cargo nextest` 外全部通过，`nextest` 为 **587/588 通过、1 个既有 core 测试失败**（`queue_rejects_under_wifi_style_bursts`，`core` 零改动，单独复跑仍失败，详见 §4.5）。

## 1. 设计与文档收口

### 1.1 设计基线切换（旧文档保留）

| 文件 | 变更 |
|---|---|
| `DESIGN.md` | frontmatter 机读 token 切换为当前 Apple 基线（`nsh/theme.json` / `nsh/src/design.ts`：`#F2F2F7/#000000` canvas、`#FFFFFF/#1C1C1E` surface、`#0071EC/#0974DF` accent、`#1B7F37/#4CD964` signal、14px card / 10px control、桌面/iOS 字号阶梯）；顶部新增“当前生效基线（NSH + Apple）”与“当前设计基线”完整章节；旧 Fluent 2 原文保留在文末“历史归档：Fluent 2 设计系统（2026-09 至 2026-12-17）”，不再声称唯一生效。 |
| `docs/design/README.md` | 顶部明确当前基线为 NSH + apple-design-skill Apple 风格；`fluent-2.md`、`macos-hig.md`、`preview/fluent.html`、`archive/macos-preview.html` 全部标为历史归档；当前状态章节更新（旧 Fluent 2/Material 3 决策仅作历史记录）。 |
| `docs/AGENTS.md` | 移除“`design/fluent-2.md` 是桌面外观现行规范”的过时表述，改为当前以 `DESIGN.md` 顶部 + `docs/79` §6 + `nsh/theme.json` 为准，design/ 旧稿为归档/探索。 |
| `docs/manual/user-guide.{zh-CN,en-US}.md` | 顶部新增加粗说明：NSH Windows 安装包 `AudioLink-setup.exe`（独立 AppId/数据目录）、Android 默认 NSH + 经典界面回退；旧形态表保留并指向 `docs/84`。 |

### 1.2 导航与当前事实

- 根 `AGENTS.md`：布局地图加入 `nsh/`（当前跨平台外壳、独立 Cargo workspace/1.99.1、bridge/Android bundle/tools、Apple 基线）；`desktop/` 标 legacy/过渡态，`android/` 标 Kotlin 宿主 + NSH 嵌入 + 旧 Compose legacy；依赖方向补充说明；门禁新增 NSH `check`/`test`/`package-windows.ps1` 入口；环境速记补充 NSH 安装位置/工具链/rcgen 固定与 CI 现状。
- `README.md`：状态块声明当前壳 NSH + legacy 说明；技术栈表更新 Windows/Android 当前外壳与 legacy；目录结构加入 `nsh/` 并标注 legacy；文档索引加入 docs/79–84 与设计基线说明；快速开始加入 NSH 命令与 legacy 标注。
- `CONTRIBUTING.md`：§1 增加 docs/79–84 阅读顺序；§2 构建命令加入 NSH check/test/package/bundle 并说明独立 workspace/legacy；§3/§6 界面文案来源改为 `nsh/locales/app.yml`（legacy Compose/Tauri 注明）；§4 门禁新增 NSH check/test 与打包/Android 额外门禁；§8 许可章节说明 M5 扩展范围与 assets 同步。
- `docs/00-overview.md`：顶部追加 2026-12-17 当前实现补充块，标注技术骨架/决策表中 Tauri/Compose 描述为 2026-09 历史方案，指向 docs/79–84。
- `docs/81` §8：保留 M4 的 `libnsh.so` 剥离更正块（AAR 带符号 84,141,400 B → APK 剥离后 53,707,160 B，AGP 实际已剥离），并追加 M5 状态更新块（M4 结论保持 UniFFI/JNA；M5 完成项与外部待办指向 `docs/84`）。
- `docs/83`：头部状态更新为“M4 完成…M5 已按本结论收口（保持 UniFFI/JNA，见 docs/84）”。
- `nsh/README.md`：标题/开头声明当前跨平台壳与 docs/79–84 迁移索引；新增 M5 收口摘要（设计、合规、updater 清理、legacy 标记、外部待办）；布局加入 `maintenance.rs`。
- `android/app/libs/README.md`：合规备注从“尚未纳入”改为已纳入（指向 `nsh-aar-components.md` 与 `docs/84`）。
- `desktop/AGENTS.md`、`android/AGENTS.md`：头部追加 legacy/回退状态说明与不物理删除原因。
- `docs/41-compliance-license-audit.md`：顶部追加 2026-12-17 M5 合规补充块（范围/结果/修正的 assets 同步时机）。

### 1.3 旧壳 legacy/归档策略与回滚

- **为什么暂不物理删除**：
  1. `desktop/` 是根 `Cargo.toml` 成员，且 `.github/workflows/release.yml` 的 `desktop`/`android` 发布链与 `tools/tauri-*` 仍引用它；物理删除会牵动根 Cargo 门禁、release workflow 与旧用户回退包，不属于“不破坏门禁的最小归档”。
  2. Android 旧 Compose UI 与宿主共享 `ui/theme`、`ui/components`、`ui/i18n`、`AudioLinkService`、`SettingsScreen` 的双向切换入口（`ShellPreference`）与 `NoticesLoader`；`MainActivity.kt` 的 NSH 失败回退也写到 classic UI。删除会破坏 `android/` 构建/测试与用户回退入口，且 M4 明确保持 UniFFI/JNA 与现有 Kotlin 宿主。
  3. 旧 Tauri 用户数据目录 `%APPDATA%\com.gotkicry.audiolink` 与 NSH 独立目录并存，不删除/不迁移（Owner 2026-12-17 口径：NSH 不兼容旧配置）。
- **回滚方式**：
  - Windows：继续使用旧 Tauri 安装包（发布在 GitHub Releases）即可；旧 Tauri 应用/数据未改动；NSH 卸载不删除其 `%APPDATA%\com.gotkicry.audiolink.nsh` 数据，也不影响旧 Tauri。
  - Android：NSH 设置页“切换到经典界面”（`shell.useLegacy` 写 `ShellPreference=false` + recreate）或构建 `-PnshShellDefault=false` 默认旧界面；服务/引擎/采集状态不中断；同一 `applicationId`/签名可升级回旧 UI。
  - 代码级：本仓库 Git 历史（PR #3 合并点 `dcc70fd` 与 M5 分支）保留完整旧壳与 M0–M4 状态。

## 2. 许可合规收尾

### 2.1 工具覆盖范围检查与扩展

原先 `tools/license-audit.ps1` 只采集：
1. 根 workspace `cargo metadata`（652 包）；
2. `desktop/node_modules` 的 `pnpm licenses`（154 包）；
3. 若 `target/evidence/compliance/android-licenses.json` 存在则纳入 Android Gradle/Maven（114 组件）。

**未覆盖**：`nsh/ext/audiolink-nsh-bridge` 的独立 Cargo workspace 依赖（`nsh-core`/`nsh-updater` 及传递 crate）与二进制 `android/app/libs/nsh.aar` 内嵌运行时组件。M5 变更：

- `tools/license-audit.ps1`：
  - 从 `%TEMP%` 调 `cargo metadata --format-version 1 --all-features --locked --manifest-path <repo>/nsh/ext/audiolink-nsh-bridge/Cargo.toml`，按 `name+version+source` 去重合并进根 metadata（合并后 839 包），使 Rust 审计表与 `THIRD-PARTY-NOTICES.md` 覆盖 NSH 桥接依赖。
  - 生成报告/声明后追加 `docs/compliance/nsh-aar-components.md`（NSH AAR 运行时组件人工核对清单）；`-Notices` 随后再复制到 `android/app/src/main/assets/THIRD-PARTY-NOTICES.md`（修正原先在生成之前复制导致 assets 落后一版的问题）。追加文本使用 `.NET AppendAllText` 保持 LF 行尾。
- `nsh/ext/audiolink-nsh-bridge/Cargo.toml`：补充 `license = "Apache-2.0"`（与仓库许可一致，避免自身桥接 crate 被自动审计误报为未声明 notice）。

### 2.2 NSH AAR 二进制核对方法（不造假）

`tools/license-audit.ps1` 不解析二进制 AAR，所以按官方来源核对并固化：

1. 从官方仓库 tag `v0.10.0` 取源码（`https://github.com/longbridge/nsh`，tarball SHA-256 记录在 `target/evidence/nsh-m5/nsh-source-sha256.txt`）；根 `Cargo.toml` 声明 `license = "Apache-2.0"`，`LICENSE-APACHE` 为 Copyright 2026 Longbridge；安装包本地 `C:\Users\liuzh\AppData\Local\nsh\LICENSE-APACHE` 同源。
2. 以 `crates/nsh-platform-android/Cargo.toml`（默认 features：`js,shader,editor,emoji-picker,highlight,math,plot,rich-editor,term,zlib,crypto,websocket,updater,svg`）为根，运行
   `cargo +1.99.1 metadata --format-version 1 --locked --filter-platform aarch64-linux-android`，从 `resolve.root` 遍历 `resolve.nodes[].deps` 得到 **604 个可达 package**（含 13 个 NSH workspace crate）；逐项取真实 `name/version/license`，写入 `docs/compliance/nsh-aar-components.json`。
3. 用 `nsh.aar` 的实测符号与大小交叉核对（`target/evidence/nsh-m4/aar-inspect.txt`、`aar-heavy-components.txt`）：`libnsh.so` 带符号 84,141,400 B（AAR），APK 内剥离后 53,707,160 B；确认 QuickJS（`JS_CallInternal`）、wgpu（~3,714 符号）、naga（~3,400）、taffy（~430）、skrifa/font（~3,097）、brotli（712）、html5ever（218）、markdown（1,045）、resvg/tiny_skia（1,062）等实际存在。
4. 非 Cargo 资产从 NSH 源码内自带许可文件核对：`crates/nsh-base/fonts/katex.LICENSE.txt`（KaTeX 字体，SIL OFL-1.1）、`crates/nsh-base/src/emoji_picker/emoji.LICENSE.txt`（emojibase-data MIT + Unicode License V3）、`quickjs-jit-sys 0.15.0` crate 的 `quickjs/LICENSE`（QuickJS MIT）、Windows 包 `dxcompiler.LICENSE-{LLVM,MIT,MS}.txt`（随附于安装包）。
5. 真实来源与限制写明在 `docs/compliance/nsh-aar-components.md` §4（含复现命令）。

### 2.3 审计结果

运行 `pwsh tools/license-audit.ps1 -Notices`（日志 `target/evidence/nsh-m5/license-audit.log`）：

| 来源 | 包/组件数 | allowed | notice | denied |
|---|---:|---:|---:|---:|
| Rust（合并根 workspace + `nsh/ext`） | 839 | 820 | 19 | 0 |
| 前端（pnpm licenses） | 154 | 151 | 3 | 0 |
| Android（Gradle/Maven，`releaseRuntimeClasspath`） | 114 | 113 | 1 | 0 |
| NSH AAR 运行时清单（人工核对，604 package + 2 类非 Cargo 资产） | 604 | 多数宽松（MIT/Apache/BSD/Unicode/Zlib/ISC 等） | 见下 | 0 |

- **Rust notice 19 个**（完整列表见 `docs/compliance/license-report.md`）：MPL-2.0（`cssparser`/`cssparser-macros`/`dtoa-short`/`option-ext`/`selectors`/`uniffi*` 8 个）、`encoding_rs 0.8.44` `(Apache-2.0 OR MIT) AND BSD-3-Clause`、`unicode-ident`（0.1.24 / 0.1.27）与 `unicode-properties 0.1.5` 的 `(MIT OR Apache-2.0) AND Unicode-3.0`、`webpki-root-certs`（1.0.9 / 1.0.12）`CDLA-Permissive-2.0`；均无禁止许可。
- **前端 notice 3 个**：`lightningcss`（MPL-2.0，构建期）、`lru-cache 11.5.2`（BlueOak-1.0.0）。
- **Android notice 1 个**：`com.google.guava:listenablefuture 1.0`（POM 未声明许可；guava 主体覆盖）。
- **NSH AAR 人工 notice**：OFL-1.1（KaTeX 字体：允许嵌入分发，不得单独出售字体、保留版权/许可声明）、`(MIT OR Apache-2.0) AND Unicode-3.0` / `BSD-3-Clause AND MIT` 等混用表达式、`CDLA-Permissive-2.0`；`quickjs-jit-stdlib` 声明 Apache-2.0；无 GPL/AGPL/SSPL（唯一的 `Apache-2.0 OR GPL-2.0-only` 按 `OR` 取 Apache-2.0 可用，与 `license.rs` 规则一致）。
- **生成物同步**：`docs/compliance/license-report.md`、`docs/compliance/THIRD-PARTY-NOTICES.md`（约 1.23 MB，378 份去重全文）、`android/app/src/main/assets/THIRD-PARTY-NOTICES.md` 已更新且后两者 SHA-256 一致；`nsh.aar` 本体校验值未变（`android/app/libs/README.md`）。
- **诚实限制**：AAR 内嵌组件清单来自官方源码 `cargo metadata` 依赖闭包 + 符号抽样核对，不是对 `libnsh.so` 二进制逐符号反编译；组件清单应随 NSH 升级重新生成；Android `android-licenses.json` 本次在本地 Gradle 缓存缺少新版 `androidx` POM 时从 Google Maven / Maven Central 补取了 94 个 POM 的 `<licenses>` 后生成（唯 `listenablefuture` 仍无声明，与原报告一致）。

## 3. 已知缺陷修复：自更新旧 exe 备份残留

### 3.1 根因

NSH 0.10.0 `nsh-updater` 在 Windows 替换正在运行的 `AudioLink.exe` 时，先把旧 exe 重命名为 `.nsh-updater-old-<pid>-AudioLink.exe`；旧进程仍占用无法立即删除。其 `Installation::remove_leftovers()` 只在后续 `checkForUpdate` 里被调用（`crates/nsh-core/src/runtime/updater.rs`），而本应用按克制策略不会启动自动检查；Inno 安装脚本只删自己安装的文件，所以更新后若未再次点“检查更新”就卸载，会残留约 37 MB 旧 exe（M3 实测见 `target/evidence/nsh-m3/install-uninstall-after-update.json`，文件 `.nsh-updater-old-22620-AudioLink.exe`，37,121,536 B）。

### 3.2 修复

1. **启动清理（`nsh/ext/audiolink-nsh-bridge/src/maintenance.rs` + `lib.rs` `Core::start()`）**
   - 仅当当前进程可执行文件名是 `AudioLink.exe` 时执行，开发/测试 runner 不扫描输出目录。
   - 只删除当前 exe 同目录下**普通文件**且名称精确匹配 `.nsh-updater-old-<十进制 pid>-AudioLink.exe`（ASCII 大小写不敏感）的条目；不匹配 `.nsh-updater-staged-*`、目录、符号链接、其他 exe 或其他文件。删除失败（仍被占用）静默保留，下次启动再试。
   - 删除后写入 `core.log`：`updater: removed N stale updater backup(s): <names>`。
   - 注释与日志说明边界：不删除用户数据目录/旧 Tauri 目录/其他应用文件。
2. **卸载/重装清理（`nsh/tools/package-windows.ps1`）**
   - `nsh package --target windows` 完成后，找到输出目录生成的 `.iss`，若尚未打补丁则：
     - 在 `[InstallDelete]` 与 `[UninstallDelete]` 各加入 `Type: files; Name: "{app}\.nsh-updater-old-*"`；
     - 在 `CurUninstallStepChanged` 中调用 `NshDeleteUpdaterBackups`（Pascal Script `FindFirst`/`FindNext` 枚举 `{app}\*`，只对普通文件且名称前 17 字符为 `.nsh-updater-old-` 的调用 `DeleteFile`，并通过 `Log` 写入卸载日志）。**为什么还要 Pascal 兜底**：M5 实测 Inno Setup 6.7.3 的 `[UninstallDelete]` 通配符未删除安装后新放入的 `.nsh-updater-old-*` 文件（卸载日志无对应条目），故用显式代码保证可靠；
     - 写回 UTF-8 无 BOM `.iss`；若找到 `ISCC.exe`（用户级 Inno Setup 6 或 PATH）则以 `/Q "/O<out>"` 重新编译 `AudioLink-setup.exe`（ISCC 无 `OutputDir` 时默认写到 `<脚本目录>\Output\`，必须显式 `/O` 才覆盖 nsh package 的产物），失败则使打包失败；若 ISCC 不可用则警告并保留已修补 `.iss` 供手工编译。
   - 只影响 NSH 安装目录下的该保留前缀普通文件；不触碰旧 Tauri 安装/数据。
3. **测试**
   - `maintenance.rs` 两个 Rust 单测：
     - `matches_only_exact_updater_backup_names`：匹配 `.nsh-updater-old-1234-AudioLink.exe`，拒绝非数字 pid、空 pid、其他 exe、staged 目录、当前 exe 自身；
     - `cleanup_removes_only_our_stale_backup_file`：在临时目录放置匹配备份/其他 exe 备份/坏 pid/当前 exe/无关 JSON/同名目录，断言只删除匹配的普通文件。

### 3.3 验证证据

- Rust 单测：`maintenance::tests::{matches_only_exact_updater_backup_names, cleanup_removes_only_our_stale_backup_file}` 在 `nsh test` 中通过（见 §4.1）。
- 便携目录启动清理实测（`target/evidence/nsh-m5/updater-cleanup-result.json`）：复制打包产物到 `target/evidence/nsh-m5/portable-cleanup/`，放入模拟 `.nsh-updater-old-4242-AudioLink.exe` 与 `.nsh-updater-old-4242-other.exe`，以隔离 data/log、`AUDIOLINK_NSH_AUTO_QUIT_MS=1200` 启动打包 `AudioLink.exe`：进程 exit 0；本应用备份文件已删除（`backupExists=false`）、其他 exe 备份保留（`otherExists=true`）、当前 exe 保留；`core.log` 记录 `INFO updater: removed 1 stale updater backup(s): .nsh-updater-old-4242-AudioLink.exe`。
- 安装器/卸载器实测（`target/evidence/nsh-m5/installer-cleanup-result.json`、`uninstaller-test.log`）：最终 `AudioLink-setup.exe` 静默安装 exit 0；在安装目录放入两个 `.nsh-updater-old-<pid>-AudioLink.exe` 与一个无关 `user-note.txt` 后静默卸载 exit 0：两个备份均被 `NshDeleteUpdaterBackups: deleted ...` 删除、`user-note.txt` 保留、安装 exe/卸载项/开始菜单快捷方式移除、旧 Tauri 目录未受影响；测试安装目录与临时文件已清理（`testInstallDirRemovedAfterCheck=true`）。

## 4. M5 实测记录

> 本节数字来自 2026-12-17 本机 Windows 11 实测；原始件在 `target/evidence/nsh-m5/`（gitignored）。

### 4.1 NSH check / test

- `pwsh nsh/tools/nsh.ps1 check`：通过（最终复跑 `Checked audiolink-nsh-bridge (5.3s, 2 warnings: -v shows them)`；2 条为 core 既有依赖弃用警告；日志 `nsh-check.log`）。
- `pwsh nsh/tools/nsh.ps1 test`：**32 tests: 31 passed, 0 failed, 1 skipped（7.1 s）**（新增 2 个 maintenance 单测；跳过的是 `#[ignore]` 真实 WASAPI 回环探针；日志 `nsh-test.log`）。

### 4.2 许可审计

- `pwsh tools/license-audit.ps1 -Notices`：退出码 0；合并 `nsh/ext` 后 Rust **839 包（allowed 820 / notice 19 / denied 0）**、前端 **154（allowed 151 / notice 3 / denied 0）**、Android **114（allowed 113 / notice 1 / denied 0）**；成功追加 NSH AAR 清单并同步 `android/app/src/main/assets/THIRD-PARTY-NOTICES.md`；日志 `license-audit.log`。
- 生成物：`docs/compliance/license-report.md`、`docs/compliance/THIRD-PARTY-NOTICES.md`（约 1.23 MB，378 份去重全文 + NSH AAR 清单）、`android/app/src/main/assets/THIRD-PARTY-NOTICES.md`（与前者 SHA-256 一致）；`docs/compliance/nsh-aar-components.json`（604 package）/ `.md`。

### 4.3 Windows 打包与 updater 清理验证

- 首次全量打包 `pwsh nsh/tools/package-windows.ps1`（含 release runner 重编）：**363,215 ms（6m03s）**：runner 5m31s、打包 1.4s、Inno 13.5s + 补丁后 ISCC 重编译（约 17s）；日志 `windows-package.log`。
- 最终增量重打包（补丁脚本 `/O` 修正后）：**38,539 ms（38.5s）**，复用 release runner；日志 `windows-package-final.log`/`windows-package-summary.json`；最终产物（`artifacts.json`）：
  - `AudioLink.exe` 37,106,688 B，SHA-256 `4AE1A4D5…D54A18`；
  - `AudioLink-setup.exe` 19,112,431 B，SHA-256 `C6801D70…9668024`（**未代码签名**）；
  - `AudioLink.zip` / `AudioLink-0.1.0-windows-x86_64.zip` 25,932,029 B，SHA-256 `8D51CC01…382F700`；
  - `AudioLink.iss` 4,192 B；含 `[InstallDelete]`/`[UninstallDelete]` `.nsh-updater-old-*` 与 `NshDeleteUpdaterBackups` 代码（`iss-patch-check.txt`）。
- 启动清理与卸载清理的实测结果见 §3.3（`updater-cleanup-result.json`、`installer-cleanup-result.json`、`uninstaller-test.log`）。测试后进程/安装目录/注册表卸载项均清理，旧 Tauri 目录仍在。

### 4.4 Android 门禁

- `pwsh tools/gradlew.ps1 -JavaHome C:\Users\liuzh\scoop\apps\corretto17-jdk\current testDebugUnitTest -PskipRust=true --rerun-tasks`：**BUILD SUCCESSFUL in 26s**；34 个测试类共 **282 tests / 0 failures / 0 errors / 0 skipped**（日志 `android-test-rerun.log`）。
- `pwsh tools/gradlew.ps1 ... assembleDebug -PskipRust=true`：**BUILD SUCCESSFUL in 2s**（最终资产同步后重打包）；产物 `app-arm64-v8a-debug.apk` **73,215,304 B**（M2 为 73,006,975 B，增量来自 `THIRD-PARTY-NOTICES.md` 资产）、`app-armeabi-v7a-debug.apk` **54,855,762 B**；未安装到设备（不覆盖用户设备状态）；日志 `android-assemble.log`/`android-summary.json`。

### 4.5 根门禁与共享文件

- 已跑（`root-gates.log`、`root-gates-summary.json`、`root-gates-final-summary.json`）：
  - `cargo fmt --all --check`：exit 0（1s）。
  - `cargo clippy --workspace --exclude audiolink-desktop --all-targets --all-features -- -D warnings`：exit 0（129s）。
  - `cargo clippy -p audiolink-desktop --all-targets --all-features -- -D warnings`：exit 0（295s）。
  - `cargo test -p audiolink-desktop`：exit 0（213s）。
  - `desktop` `pnpm build`：exit 0（5s；使用 `pnpm install --frozen-lockfile` 生成的本地 node_modules，`tsc`/i18n 256+256 键一致/vite 构建通过）。注：最初用目录 junction 复用另一工作树 node_modules 被 pnpm `ERR_PNPM_UNSAFE_MODULES_DIR` 拒绝，已改真实安装，不影响最终结果。
  - `cargo nextest run --workspace --exclude audiolink-desktop --lib --tests`：**exit 100 —— 588 tests: 587 passed, 1 failed, 3 skipped**。失败为既有 core 测试 `audiolink-engine::engine queue_rejects_under_wifi_style_bursts`（`core/crates/audiolink-engine/tests/engine/queue_reject_burst.rs:242`：B 线满队列拒收 5 次 vs 期望 0），单独复跑仍失败（`nextest-queue-reject-rerun.log`）；**本分支 `git diff origin/main -- core` 为 0 文件（head=origin/main=`dcc70fd` 起未改 core）**，属于 M5 范围外/该环境下已存在的 core 测试失败，未在 M5 修改 core 也不应夹带修复；已在 PR 与交付报告中如实列为阻断说明项。

## 5. 未完成 / 需 Owner 外部条件项（checklist，不虚报）

> 以下均未在 M5 中伪装完成；需证书/密钥/外部环境/Owner 决策后再做。

- [ ] **Windows 代码签名**：`AudioLink.exe`、`AudioLink-setup.exe`、更新归档/安装器签名；需 Owner 提供 EV/OV 代码签名证书与 signtool 接入打包/发布流程；签名后安装包/SmartScreen 表现与签名后自更新未验。
- [ ] **生产更新公钥/签名密钥/feed**：当前 `nsh/nsh.json` 的 `updater.publicKey` 仍是开发测试公钥（对应私钥只在 gitignored `target/evidence/nsh-m3/keys/`，未入库）；`DEFAULT_UPDATE_FEED_URL` 仍是占位 URL（`.../releases/download/nsh-updates/latest.json`，未发布资产）。Owner 需离线 `nsh keygen` 生成正式密钥、替换公钥、确定 HTTPS feed 地址与 `latest.json`/`.sig`/归档发布流程，并决定是否移除 `allowHttp`。
- [ ] **真实 GitHub Release 端到端**：正式 feed 跨版本更新未验（M3 仅本地 127.0.0.1 HTTP + 测试密钥验证正反例）。
- [ ] **8 h soak**：Windows NSH 回环 / Android 真机长跑、内存/句柄/CPU/漂移趋势与更新后数据保留未执行（M5 未跑长时 soak）。
- [ ] **受限未验交互（Owner 禁鼠标/键盘规则下未验）**：
  - [ ] 托盘图标真实右键菜单点击/退出（仅无交互 hooks / 只读 UIA / 截图证据）；
  - [ ] 真实键盘 Tab 焦点环走查（仅有 `focusable` 属性与 `focus-visible` 样式核对）；
  - [ ] `reduceMotion` / 最大字体缩放（`TextScaleFactor`）像素级截图（未修改用户系统设置；代码分支与 225% 旧测试记录见 M3，M5 未重跑）；
  - [ ] Narrator/TalkBack 语音走查、NshView 已知 alert/toast 不暴露限制；
  - [ ] 多显示器真实热插拔/混合 DPI/任务栏位置（仅纯函数模拟测试）；
  - [ ] Windows 安装器在干净机器/Windows 10 1809/非中文系统/受限账户/卸载时运行中应用 Restart Manager 行为（M5 仅在本机做静默安装→造假备份→静默卸载的补丁验证并清理，见 §3.3/§4.3；未在干净系统/旧系统/强制关闭运行中应用场景重测）；
  - [ ] NSH 自启项在 Windows 设置“启动应用”页面的禁用/重新启用与真实登录开机（仅 Run 值逻辑/已有 M3 证据）。
- [ ] **Android M2 未验项**：PC→手机真实入站 PCM 播放/听感端到端（仅 AudioTrack 初始化与计数器）；MediaProjection“单个应用”选择器（本机 Oplus/Android 16 上旧 Compose 与 NSH 同现象，未定位根因）；采集状态停在 `Starting`（数据已流动）；release/R8 在真机启动/交互；Android 8/9 返回键路径与预测性返回；拒绝通知/麦克风权限的 UI 路径；TalkBack/大字号/浅色模式截图；Android 自更新下载/签名校验/安装未知应用全流程；Android 8 返回键与主屏返回退出；状态栏滚动穿透样式打磨。
- [ ] **AAR 大文件策略**：release arm64 APK 61,018,701 B 中 `libnsh.so` 占 53,707,160 B / 88.0%（M4 实测）；尚未裁剪 ABI（仅 arm64-v8a 单 ABI 或上游精简 features 如去掉 shader/editor/term/plot/math/rich-editor/emoji-picker 等、仅 `js` 最小运行时），需评估兼容性与上游支持；M5 未改 `nsh.aar`。
- [ ] **NSH CI 工作流**：未新增 `.github/workflows/nsh.yml`；原因：`nsh check/test` 需安装 NSH 0.10.0 CLI 与 Rust 1.99.1、首次构建 release runner 约 8–10 分钟，会显著拖慢 PR 且本机无法验证远端 GitHub runner 缓存/许可；建议后续以 Windows job + 缓存实现（先 `nsh/tools/nsh.ps1 check`，再 `test`，必要时 release 分支才 `package `），或作为发布前 job；当前 CI 仍仅 `.github/workflows/release.yml`。
- [ ] **旧壳最终下线**：`desktop/` 与 Android Compose UI 仍保留（legacy）；是否物理删除、何时改根 Cargo workspace/release.yml/用户手册待 Owner 决策（回滚见 §1.3）。
- [ ] **NSH AAR 许可清单随版本更新**：未来升级 NSH 时需按 `docs/compliance/nsh-aar-components.md` §4 重新生成 `nsh-aar-components.json` 并复核（当前锁定 0.10.0 / AAR SHA-256 `9fc0b637…41af7`）。

## 6. 证据索引（`target/evidence/nsh-m5/`，gitignored）

| 文件/目录 | 内容 |
|---|---|
| `nsh-check.log`、`nsh-test.log` | 最终 `nsh check` / `nsh test` 日志（32 tests） |
| `license-audit.log` | `pwsh tools/license-audit.ps1 -Notices` 输出（合并 nsh/ext、839/154/114、追加 AAR 清单、同步 assets） |
| `nsh-source-sha256.txt` | NSH v0.10.0 源码 tarball SHA-256 |
| `fill-android-licenses.ps1` / `.log` | 本地 Gradle 缓存缺少新版本 POM 时从 Google Maven/Maven Central 补取 `<licenses>` 的辅助脚本与日志（仅证据，不入库） |
| `windows-package.log` | M5 首次全量重打包原始日志（363,215 ms） |
| `windows-package-final.log` / `windows-package-summary.json` | 补丁脚本 `/O` 修正后的最终增量重打包日志与耗时（38,539 ms）；`windows-package-2.log`/`-2-summary.json` 为中间补丁调试记录 |
| `artifacts.json` | 最终 exe / setup / zip / iss 大小与 SHA-256 |
| `updater-cleanup-result.json` / `portable-cleanup-logs/core.log` | 打包 exe 便携目录启动清理模拟备份的验证结果与日志 |
| `iss-patch-check.txt` | 生成 `.iss` 含 `[InstallDelete]`/`[UninstallDelete]` `.nsh-updater-old-*` 与 `NshDeleteUpdaterBackups` 的检查输出 |
| `installer-cleanup-result.json` / `uninstaller-test.log` | 最终 setup 静默安装→放入模拟备份→静默卸载的验证结果与卸载日志（`NshDeleteUpdaterBackups: deleted ...`） |
| `android-test.log` / `android-test-rerun.log` / `android-assemble.log` / `android-summary.json` | Android `testDebugUnitTest`（含 `--rerun-tasks` 282 tests）与 `assembleDebug` 日志/耗时 |
| `root-gates.log` / `root-gates-summary.json` / `root-gates-final-summary.json` | 根门禁（fmt/clippy/nextest/desktop build+test）日志与最终结果；`nextest-queue-reject-rerun.log` 为既有 core 失败单独复跑；`desktop-build.log` 为最终 pnpm build 日志 |

> 注：临时下载的 NSH v0.10.0 源码与 cargo metadata 亦放在 `target/evidence/nsh-src-v0.10.0/`、`target/evidence/nsh-m5-nsh-android-metadata.json`（gitignored，不提交）；`docs/compliance/nsh-aar-components.json` 为核对后固化入库的精简组件表（name/version/license/source）。

## 附录：复现命令

```powershell
# NSH 外壳检查/测试（仓库根，经 wrapper）
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test

# Windows 打包（含 updater-backup .iss 补丁与 ISCC 重编译）
pwsh nsh/tools/package-windows.ps1

# 许可审计（自动生成报告 + 追加 NSH AAR 清单 + 同步 Android assets）
pwsh tools/license-audit.ps1 -Notices

# Android 单测与 APK（使用本地 ignored 签名/jniLibs）
$env:GRADLE_USER_HOME = 'C:\_Project\AudioLink\.gradle-home'
pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' testDebugUnitTest -PskipRust=true
pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' assembleDebug -PskipRust=true

# NSH AAR 组件清单复现（需 NSH v0.10.0 源码）
cargo +1.99.1 metadata --format-version 1 --locked `
  --manifest-path <nsh-src>/crates/nsh-platform-android/Cargo.toml `
  --filter-platform aarch64-linux-android > nsh-android-metadata.json
```
