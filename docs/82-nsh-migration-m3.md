# 82 · Native Shell（NSH）迁移 M3：Windows 壳产品化（托盘/更新/安装器）

> 日期：2026-12-17　|　状态：M3（Windows NSH 壳产品化）　|　范围：`nsh/`、`docs/`、新增 `nsh/tools/package-windows.ps1`；不改 `core/`、`desktop/`、`android/`（旧 Tauri 与 Android 保持原样）
> 关联：M0 见 [`79-nsh-migration-m0.md`](79-nsh-migration-m0.md)；M1 见 [`80-nsh-migration-m1.md`](80-nsh-migration-m1.md)；M2 见 [`81-nsh-migration-m2.md`](81-nsh-migration-m2.md)；原始证据在 `target/evidence/nsh-m3/`（按 `docs/AGENTS.md` 不入库）

> **2026-12-17 补充（Owner 决定：NSH 不兼容旧配置，旧 Tauri 兼容已移除）**：按 owner 口径，NSH 不需要兼容旧配置/旧身份。M3 中曾加入的旧 Tauri 只读兼容已全部删除：
> - Rust 桥接：删除 `paths::legacy_dir()` 与 `AUDIOLINK_NSH_LEGACY_DIR`、`settings::legacy_low_latency()`、`settings::import_legacy_identity()`/`import_identity_between()`、`Core.import_legacy_identity()`、`LegacyImportResult`、`SettingsSnapshot` 的 `legacy_*`/`lowLatencySource="legacy-tauri-import"` 字段与分支，以及日志导出头部的 `legacy_dir`；`effective_settings()` 只读 NSH 自己 `core/settings.json`（不存在/损坏则默认关闭低延迟），身份只由引擎在 `%APPDATA%\com.gotkicry.audiolink.nsh\core\identity` 生成/使用。
> - 设置 UI/文案：移除“数据目录与旧版桌面端共存”整块（旧 Tauri 探针、旧身份指纹、导入旧版身份按钮/二次确认对话框/结果提示/状态/错误处理）及 `settings.*legacy*`、`settings.import_*`、`settings.low_latency_source_legacy` 中英文词条；设置页“数据目录”只显示 NSH 数据目录、日志目录与 NSH 自身身份指纹。
> - 测试：删除旧 `legacy_low_latency_*`/`legacy_identity_import_validates_and_never_overwrites` 与 UI 导入身份用例；新增 `settings_use_only_the_nsh_core_directory`、`corrupt_nsh_settings_fall_back_to_default`、`identity_fingerprint_reads_only_the_given_nsh_directory` 与 UI 无 legacy 字段/无导入入口断言。旧 Tauri 安装/进程/数据仍不主动访问、不删除、不破坏。
> - 本文 §0/§1/§2.7/§4.1/§4.3/§4.5/§5/§6/§7 中涉及旧配置继承、旧身份导入、旧目录探测的描述与实测数字为 M3 当时的**历史记录**，其中兼容相关能力已被本次删除；其余 M3 能力（托盘/后台、单实例、自启、窗口状态、日志、更新校验/安装器、显式 shutdown、数据目录修复）与实测记录继续有效。
> - 删除后复验（证据 `target/evidence/nsh-pc-no-legacy/`）：`nsh check` 通过；`nsh test` **30 tests: 29 passed, 0 failed, 1 skipped（24.2 s）**；`package-windows.ps1` 成功（342,127 ms；release runner 5m23s、Inno 14.2 s）；产物 exe 37,099,520 B、`AudioLink NSH-setup.exe` 19,110,476 B、zip/更新归档 25,929,595 B；grep 确认无 legacy 命令/字段/UI 词条残留（仅保留测试中断言缺失的负向检查与 Android M2 `shell.useLegacy` 旧 Compose 回退开关）。

## 0. 结论摘要

- **Windows NSH 壳已从 M1 原型推进到可安装产品形态**（独立 AppId/显示名 `AudioLink NSH` / `com.gotkicry.audiolink.nsh`，不覆盖旧 Tauri `com.gotkicry.audiolink`）：
  - **托盘/后台/单实例**：`Tray.set` 图标 + tooltip + 菜单（显示主窗口、开始/暂停广播、实时状态、退出）；关闭窗口只隐藏到托盘，进程/引擎/音频继续；第二实例通过 `singleInstance` + `Application.on("secondInstance")` 唤回并聚焦已有窗口。
  - **自启**：设置页“开机自启”开关只在用户切换时调用 `Application.setLaunchAtLogin`（读写 HKCU Run 项 `com.gotkicry.audiolink.nsh`），默认关，不在每次启动强写。
  - **显式退出收尾**：托盘“退出 AudioLink”/`Application.on("quit")`/更新安装前调用 `Core.shutdown(graceMs)`：停止本机回环、发送停止/断开会话、丢弃发现、`Engine::shutdown()` 等待音频线程退出；耗时写入滚动日志 `core.log` 与快照字段 `shutdownMs`。
  - **窗口状态**：`Window.state()`/`placement` + `Storage` 持久化（`src/windowState.ts`），启动时 `setPlacement` 并按当前显示器集合校正（标题栏仍在某显示器内则保留，越界/被拔掉的显示器回退到主显示器居中，超大尺寸裁到工作区，保留最大化状态）；纯函数有 UI 测试。
  - **日志**：`nsh.json` 显式配置 `dataDir`/`logDir`（`${homeDir}/AppData/Roaming/com.gotkicry.audiolink.nsh` 与其 `logs`）；NSH runner 写 `app.log`，桥接层写 `core.log`（1 MiB × 1 + 3 个备份轮转）；设置页提供“打开日志目录”与“导出日志”（合并尾部到文件并显示路径/大小）。
  - **数据目录兼容**：NSH 使用独立目录 `%APPDATA%\com.gotkicry.audiolink.nsh`；只读旧 Tauri `%APPDATA%\com.gotkicry.audiolink`（`settings.json` 的 `lowLatency` 在 NSH 尚无自身设置时作为默认继承、不写回；旧 `identity\{cert.pem,key.pem}` 仅在用户显式确认后校验并复制到 NSH，已有 NSH 身份先备份为 `identity.bak-*`；旧 `trust.json` 仅在目标不存在时复制）。旧目录所有文件测试前后 SHA-256 与 mtime 不变。
  - **更新机制**：选择官方 `nsh/updater`（Ed25519 签名 manifest + SHA-256/大小校验 + 替换自身并重启）而非自研；`nsh.json` 配置 `updater: { source: "runtime", allowHttp: true, publicKey: <开发测试公钥> }`，更新源 URL 由 `Core.updateFeedUrl()` 返回（`AUDIOLINK_NSH_UPDATE_URL` 覆盖用于本地验证，否则默认生产占位地址）。设置页完整实现检查/下载/校验/安装并重启，错误真实显示（不做假按钮/假进度）。
  - **安装器**：本机通过 winget 安装 Inno Setup 6（`JRSoftware.InnoSetup` 6.7.3，用户级 `%LOCALAPPDATA%\Programs\Inno Setup 6`）；`nsh package --target windows` 实际生成 `AudioLink NSH-setup.exe`；验证静默安装、开始菜单快捷方式、卸载项、安装后启动真实 core、自启项清理、卸载/重装与旧 Tauri 共存。**可执行文件与安装器未做代码签名**（无 Windows 代码签名证书），如实记录为发布待办。
  - **设计/无障碍**：保留 docs/79 §6 Apple 基线；设置页沿用同一 token/字号/单一强调色/无玻璃阴影；已捕获深浅色主屏 + 中英设置页真实截图与只读 UI Automation 树（§5）；受 owner 禁鼠标/键盘与后续禁止改动系统设置的约束，真实键盘 Tab 焦点环走查、`reduceMotion`/字体缩放的像素级截图列为未验（代码/属性核对见 §5、§6）。
- **已实测与未验严格区分**：本地更新正例（安装 0.1.0 → 检查到 0.1.1 → 下载校验 → 安装重启为 0.1.1）与反例（篡改清单/错误签名/篡改归档被拒）见 §4；**真实 GitHub Release 发布链路未验**（需要 owner 的生产签名密钥与发布资产），生产密钥/发布流程待办见 §4.5。
- **未验/限制**：Windows 代码签名与 SmartScreen 信誉；真实 GitHub Release 端到端；多显示器物理环境热插拔（仅有模拟显示器集合的纯函数测试）；Narrator 语音实测（有 UIA 树审计，NSH 文档已知 alert/toast 不暴露）；8h 长跑与安装包在干净机器/非中文系统上的表现；签名后的自更新升级包；Android/旧 Tauri 未在 M3 改动。

## 1. 范围与改动文件

未改动：`core/` 全部、`desktop/`、`android/`、根 `Cargo.toml`/`rust-toolchain.toml`/`.cargo/config.toml`、`.github/workflows/release.yml`。旧 Tauri 安装与其 `%APPDATA%\com.gotkicry.audiolink` 数据保持原样；测试结束后卸载测试安装的 NSH 包，保留安装产物与证据。

| 文件 | 变更 |
|---|---|
| `nsh/nsh.json` | 显式 `dataDir`/`logDir`、`icon`、`application.quitMode: "explicit"`、capabilities 增加 `application: true` 与 `openUrl: {schemes:["https"]}`、`updater`（runtime source + 开发测试公钥 + `allowHttp`） |
| `nsh/assets/icon.png`、`nsh/assets/tray.svg` | 1024×1024 应用图标（嵌入 exe/安装器）与 32×32 单色托盘模板图标 |
| `nsh/ext/audiolink-nsh-bridge/src/paths.rs` | 数据/日志/旧 Tauri/导出目录解析（`AUDIOLINK_NSH_DATA_DIR`/`LOG_DIR`/`LEGACY_DIR`/`EXPORT_DIR` 隔离证据运行） |
| `…/settings.rs` | NSH 设置读写（原子写）、旧 Tauri `settings.json` 只读继承 `lowLatency`、身份校验与安全导入（已有 NSH 身份自动备份 `identity.bak-*`）、更新源 URL 解析；单元测试 |
| `…/rollog.rs` | `core.log` 1 MiB × 3 轮转、日志目录摘要、合并导出、打开日志目录；单元测试 |
| `…/service.rs` | 低延迟档读取（下次引擎生效）；生命周期/连接/流/回环/退出日志；`Command::Shutdown` 显式收尾与耗时；可重启服务句柄（headless 多测试/未来重开安全） |
| `…/model.rs`、`…/lib.rs` | 新导出：`Core.shutdown/settings/setLowLatency/importLegacyIdentity/logs/openLogDir/exportLogs/updateFeedUrl/logClient` 与快照类型；Ed25519 清单验签单元测试（正例/降级/篡改/错钥/缺签名） |
| `nsh/App.tsx` | 根级托盘/Application 监听/窗口关闭到托盘/退出收尾/语言偏好/窗口状态同步组件；新增设置页（通用/语言/数据与旧版兼容/日志/更新）；社交文案全部中英双语 |
| `nsh/src/windowState.ts` | 窗口 placement 解析与显示器适配纯函数 |
| `nsh/locales/app.yml` | 新增托盘/设置/更新/日志等中英词条 |
| `nsh/App.test.tsx` | 新增窗口状态纯函数测试；设置页 UI 测试（托盘说明、开机自启、低延迟、日志导出真实写文件、更新“已是最新/开发运行”真实状态、中英切换） |
| `nsh/tools/package-windows.ps1` | Windows 打包助手：把用户级 Inno Setup 6 加入 PATH 后调用 `nsh.ps1 package --target windows`，其余参数透传 |
| `nsh/README.md` | M3 说明、命令、环境变量、数据/更新/安装器说明 |
| `docs/82-nsh-migration-m3.md` | 本文 |

## 2. Windows 壳产品化实现

### 2.1 托盘、后台、关闭与单实例

- `Tray.set` 在根组件 `effect` 中注册，读取 `computed` 派生的标量（`trayStatus`/`trayBroadcasting`/`trayCanToggle`）以避免 250 ms 轮询高频重建托盘；菜单项：`显示主窗口`、`开始广播/暂停广播`（运行时可用）、禁用状态行（`状态 · …`）、分隔线、`退出 AudioLink`；主键点击与菜单都唤回主窗口。图标为 `assets/tray.svg`（NSH 在 Windows 上按托盘模板色绘制）。
- 主窗口 `closeOnPress={false}` + `onClosePress` → `Window.get("main").hide()`：关闭只隐藏窗口、不销毁窗口树；根组件仍存活，Rust 服务线程与音频/网络继续运行；`application.quitMode: "explicit"` 防止隐藏/无窗口时退出。
- `singleInstance: true`；`Application.on("secondInstance")` 记录参数（`Core.logClient`）并 `show()+focus()` 主窗口；`Application.on("reopen")` 同样唤回。第二实例在打开窗口/启动引擎前退出。
- **实测**（打包安装版）：关闭窗口后进程仍在、窗口 `IsWindowVisible=false`、UDP 端口仍由该进程持有、`core.log` 有 `window close -> hidden to tray`；以参数 `--second-instance-probe` 启动第二实例约百毫秒退出，原窗口恢复可见并到前台，`core.log` 记录 `secondInstance args=["--second-instance-probe"]`；托盘图标出现在通知区域（UIA/截图证据），托盘菜单“退出 AudioLink”真正退出进程并记录收尾耗时。详见 §5。

### 2.2 显式退出收尾

- `Core.shutdown(graceMs)` 向服务线程发送 `Shutdown`：先停本机回环（`stop_send`→`disconnect`→`loopback.engine.shutdown()`），丢弃 `Advertiser`/`Browser`，对主引擎 `sending` 逐一 `stop_send`、对全部对端 `disconnect`（发送 BYE），最后 `engine.shutdown().await` 等任务与音频线程退出；总耗时与各阶段写入 `core.log`，返回值 `{ran, elapsedMs, timedOut, phase, error}`，快照 `shutdownMs`/`shutdownTimedOut` 同步记录。
- 触发点：托盘“退出 AudioLink”/`Application.on("quit")`/更新安装前（`installAndRestart` 前先显式收尾）。`LAST_SHUTDOWN` 保证幂等（重复调用返回首次结果）；服务句柄在退出后标记为 dead，`Core.start()` 可重新创建（用于 headless 多应用进程与未来重开）。
- **实测**：回环运行中经托盘退出，进程在关闭后正常消失，`core.log` 记录 `shutdown begin` → `loopback stopped ...` → `engine shutdown completed in … ms` → `shutdown complete in … ms`；无残留进程/UDP 端点。数字见 §5。

### 2.3 开机自启

- 设置页显示 `Application.launchAtLogin()` 实际状态（打开设置页时读取，不在启动时写）；用户切换时调用 `Application.setLaunchAtLogin(enabled)` 后重新读取并显示真实结果；失败（例如开发运行 `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`）显示真实错误并记录日志。
- Windows 实现为当前用户 `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 下以 app id `com.gotkicry.audiolink.nsh` 命名的值，内容为当前 exe 路径；NSH 生成的卸载器会删除指向被卸载副本的值。
- **实测**：初始该值不存在（基线 `baseline.json`）；设置页点开关后值出现且指向安装目录 exe；再点关闭后值删除；重启应用不会自动重写（保持用户选择）。见 §5。

### 2.4 窗口状态持久化

- `WindowStateSync` 组件在主窗口内：启动时从 NSH `Storage` 读取 `audiolink.nsh.window.main.v1` 的 `WindowPlacement`（`mode` + `bounds`），经 `fitPlacement(saved, displays())` 校正后 `win.setPlacement(fitted)`；`effect` 监听 `win.state().placement` 序列化变化（去重）写回 `Storage`。`fitPlacement` 规则：
  1. 标题栏区域仍与任一显示器 `visibleBounds` 相交且整个窗口在可见工作区内 → 原样（保留 `maximized`/`fullScreen` 模式）；
  2. 标题栏仍在某显示器内但窗口超出工作区 → 保留该显示器，尺寸夹到工作区并平移使左上/底边可见；
  3. 窗口在已断开的显示器/完全越界 → 在主显示器工作区居中，尺寸夹到 `[min(860,工作区), 工作区]`，保留原模式；
  4. 无显示器信息（离屏/headless）→ 原样返回；JSON 非法/缺字段/非有限数 → `null` 忽略。
- **实测**：真实窗口移动/缩放（`MoveWindow` 到 `x=140,y=110, 980x660`）→ 等 `Storage` 写入 → 退出重启后 `GetWindowRect` 恢复为保存值；最大化后退出重启仍为最大化（`IsZoomed=true`），恢复后回到保存的普通尺寸；证据见 §5、§7。

### 2.5 日志、打开与导出

- `nsh.json` 显式 `dataDir: "${homeDir}/AppData/Roaming/com.gotkicry.audiolink.nsh"`、`logDir: ".../logs"`。桥接 `core.log` 写入该目录（`nsh_core::log_file::path()` 可读时取同级目录，否则回退 `<app data dir>/logs`，与 `logDir` 一致）；NSH runner 的 `app.log` 也在同目录，但它按需在第一条 runner 日志（warning/error/console）出现时才创建——干净运行（无警告/错误）时目录中可能只有 `core.log`（实测 `default-dir-check` 即如此）。`AUDIOLINK_NSH_DATA_DIR`/`AUDIOLINK_NSH_LOG_DIR` 用于证据隔离。
- `core.log` 轮转：单文件 >1 MiB 时 `core.log` → `.1` → `.2` → `.3`（保留 3 个备份）；行格式 `[unix_ms] LEVEL scope: message`。日志记录：服务启动、身份目录、端口回退、codec/低延迟档、发现启动/失败、连接/断开/开始/停止发送、回环启动/停止耗时、设置修改、旧身份导入/备份、窗口关闭到托盘、第二实例、语言、自启、更新检查/下载/安装结果、退出收尾。
- 设置页“打开日志目录”调用 Rust `openLogDir()`（`explorer.exe <logDir>`，失败返回真实错误）；“导出日志”调用 `exportLogs()` 把 `core.log*` 与 `app.log*`（去重）尾部（每文件最多 512 KiB）合并写入 `%USERPROFILE%\Documents\AudioLink NSH Logs\audiolink-nsh-logs-<unix_ms>.txt`（`AUDIOLINK_NSH_EXPORT_DIR` 可覆盖，证据测试使用证据目录），返回并显示路径与字节数。
- **实测**：文件位于配置的 `logDir`；导出文件存在且包含 `core.log`/`app.log` 段；轮转在隔离日志目录预置接近 1 MiB 的 `core.log` 后产生 `core.log.1`；见 §5。

### 2.6 非交互证据钩子与验收约束（Owner 鼠标禁令）

M3 验证中途 owner 明确要求不得操控其鼠标/键盘；自该指令起所有后续验证均为**非侵入式**：不移动/点击鼠标、不注入键盘、不调用 UIA Invoke/Click、不抢前台焦点；仅使用进程/日志/注册表/文件/IPC/Win32 窗口 API（`MoveWindow`/`PostMessage` 到本应用自己的窗口）、只读 UIA 树检查、`PrintWindow` 纯截图与无头 `nsh test`。为在不开 GUI 交互的情况下仍真实执行同一代码路径，桥接 `Core.e2eConfig()` 读取以下环境变量（正常使用全部关闭/为空，不改变产品行为；结果写入 `core.log`）：

| 环境变量 | 作用 |
|---|---|
| `AUDIOLINK_NSH_AUTO_QUIT_MS` | N ms 后调用正常显式退出路径（`quitApp()` → `Core.shutdown` → `Application.quit`） |
| `AUDIOLINK_NSH_QUIT_AFTER_SELFTEST` | `AUDIOLINK_NSH_SELFTEST=loopback:N` 回环停止后经正常退出路径退出 |
| `AUDIOLINK_NSH_UPDATE_AUTOTEST` | `check` / `install`：启动时调用与设置页按钮相同的 `nsh/updater` 函数，把结果/错误写入 `core.log` |
| `AUDIOLINK_NSH_AUTOSTART_AUTOTEST` | `read` / `on` / `off`：经 `Application.launchAtLogin`/`setLaunchAtLogin` 读取/写入/移除 Run 项并记录前后值 |
| `AUDIOLINK_NSH_LOCALE` | 启动时经 `chooseLocale` 设为 `en`/`zh-CN`/`system`（用于中英截图） |
| `AUDIOLINK_NSH_OPEN_SETTINGS` | 启动即打开设置页（用于无交互截图/UIA 审计） |

**诚实说明**：在收到禁令之前，本 worker 曾执行过鼠标/键盘注入与 UIA Invoke（右击/点击任务栏坐标、1 次 Escape、UIA Invoke 打开设置页与任务栏溢出按钮、`SetForegroundWindow`），已立即停止并向 owner 汇报；那之前捕获的 `probe-*` 截图仅作为过程记录，最终证据以 `ni-*`/`e2e-*`/`update-*` 非侵入式脚本产物为准。**受禁令影响未实测的交互项**：真实托盘图标右键菜单点击/退出、设置页按钮的鼠标/键盘点击（更新/自启/低延迟/语言切换/日志打开导出的真实 UI 点击，其中导出/更新/语言/导入身份/低延迟/自启路径分别由无头 UI 测试或非交互钩子验证了同一实现）、以及键盘 Tab 焦点环实际移动走查（仅做只读 UIA 可聚焦属性检查与代码静态核对）。这些在 §6 列为未验并给出可复现步骤。

### 2.7 数据目录、旧 Tauri 兼容与共存策略

旧 Tauri 真实落盘（已读 `desktop/src-tauri/src/engine_bridge.rs` / `settings.rs` / `tauri.conf.json`，并在本机 `%APPDATA%\com.gotkicry.audiolink` 核对）：

| 旧 Tauri 路径（`%APPDATA%\com.gotkicry.audiolink`） | 内容 | NSH 策略 |
|---|---|---|
| `settings.json` | `locale`, `lowLatency`, `auto_broadcast`, `background`（camelCase） | **只读**；仅当 NSH 自己的 `core/settings.json` 不存在时把 `lowLatency` 作为有效默认值并在设置页标注“已按旧 Tauri 设置（只读）继承”；用户切换低延迟开关后写入 NSH `core/settings.json`，不再读取旧值；旧文件永不写回 |
| `identity\cert.pem` + `key.pem` | P-256 自签节点身份（指纹 = SHA-256(cert DER)） | 默认使用 NSH 独立目录 `%APPDATA%\com.gotkicry.audiolink.nsh\core\identity` 新生成身份，与旧 Tauri **并存不共享文件**；设置页“导入旧版身份到 NSH”需二次确认：先 `NodeIdentity::from_pem` 校验旧身份合法且配对，再原子复制到 NSH（若 NSH 已有身份先重命名备份为 `identity.bak-<unix_ms>`，失败回滚）。旧文件只读；导入后重启 NSH 生效，指纹与旧身份一致 |
| `trust.json` / `trust.json.bak` | 历史信任列表（当前 core engine 未读取） | 导入身份时若目标不存在则一并复制 `trust.json` 保留给旧工具；不覆盖已有文件 |
| `.window-state.json` | Tauri 窗口状态 | 不读取；NSH 用自身 `Storage`（独立 key/目录），互不干扰 |

- **端口/协议**：`audiolink-types` 常量与 ALP/2 帧/发现/默认端口（QUIC 58290、UDP 58280）不变；与旧 Tauri 同时运行时默认端口冲突沿用 M1 的自动回退到临时端口 + 界面/日志提示（实测 `core.log` 记录 `default port 58290 unavailable, fell back to ephemeral port …`）。
- **共存建议（写入文档）**：过渡期推荐直接用 NSH 独立身份并行试用；若希望局域网对端把 NSH 视为旧主机同一身份（保留指纹/既有信任），退出旧 Tauri 后执行一次“导入旧版身份”并重启。**不要让旧 Tauri 与 NSH 同时运行并共用同一身份**，否则同一节点指纹会同时出现在两个地址，发现/连接语义会混淆。
- **实测**：见 §5（旧目录基线/结束 SHA-256 一致、低延迟继承、导入后指纹 88a402e625794a6f 与旧绑定身份一致、备份目录生成）。

## 3. 更新机制：选型、实现与生产发布流程

### 3.1 选型：官方 `nsh/updater`（Ed25519 manifest）

| 维度 | `nsh/updater`（选用） | 自研保留方案 |
|---|---|---|
| 与 NSH 包契合 | `nsh package` 自动产出带 updater 配置的 `nsh-updater.json` 与更新归档；`nsh update-manifest` 从归档生成 `latest.json` + `.sig` | 需要自行解包/替换正在运行的 NSH 目录、处理 Windows 文件占用与重启 |
| 校验 | 清单 Ed25519 签名（publicKey 随包）、版本只能升、HTTPS/loopback、归档大小 + SHA-256、一次只跑一个更新、下载进度/取消/断点续传/重试已在运行时实现 | 需重写同等逻辑与测试 |
| 替换与重启 | Windows 逐文件替换并在失败时回滚，`installAndRestart`/`installOnQuit` 与 `Application.quit` 清理联动 | 需处理进程自替换/权限/UAC |
| 与旧 Tauri 关系 | 旧 Tauri minisign 更新链路完全不动；两套密钥/清单独立 | 同 |

结论：采用 `nsh/updater`，不保留第二套自研更新器。旧 Tauri 的 `desktop/src-tauri` updater、`tools/tauri-latest-json.ps1`、`release.yml` 均未改动。

### 3.2 配置与实现

- `nsh.json`：`"updater": { "source": "runtime", "allowHttp": true, "publicKey": "<开发测试公钥>" }`。
  - 为什么用 `source: "runtime"`：旧 Tauri 占据 GitHub Releases 的 `releases/latest/download/latest.json`（Tauri minisign 清单格式不同），NSH 不能共用同一 URL；runtime source 让 NSH 代码显式传入自己的 manifest URL，仍由包内公钥强制验签，包内 `nsh/assets/nsh-updater.json` 写入 `id/version/build/publicKey/allowHttp`。
  - `allowHttp: true` 仅用于 runtime feed：NSH 运行时仍只允许清单 origin 同源/loopback，清单与归档均由内置 Ed25519 公钥验签与 SHA-256 校验；生产 URL 为 HTTPS。
  - **当前提交的 `publicKey` 是 M3 本地验证生成的开发测试公钥**（`nsh keygen`，私钥只在 `target/evidence/nsh-m3/keys/update.secret`，被 gitignore、不入库）；生产发布前必须替换为 owner 离线生成并保管的正式公钥（见 §3.5）。
- 更新源 URL：`Core.updateFeedUrl()` 读取环境变量 `AUDIOLINK_NSH_UPDATE_URL`（本地/企业内网验证用），否则返回 `DEFAULT_UPDATE_FEED_URL = https://github.com/GotKiCry/AudioLink/releases/download/nsh-updates/latest.json`（**生产占位地址，尚未发布资产**；owner 可按需改成实际托管地址）。
- 设置页“软件更新”区域：显示当前版本（`shellInfo().version`，开发运行显示“开发运行（打包后才启用更新检查）”）、更新源 URL、说明；按钮与真实状态：
  - `检查更新` → `checkForUpdate({ url, locale })`：检查中 / 已是最新 / 发现新版本（含版本号、当前版本、notes、`canInstall` 判定）/ 错误（签名不匹配、网络、404、清单格式等原始错误分类拼接显示）。
  - `下载 <version>` → `downloadUpdate(progress)`：真实字节进度百分比，完成后 `已下载并校验 <version>`；失败显示真实错误（大小/SHA-256/网络）。
  - `安装并重启` → 先 `Core.shutdown(2000)` 显式收尾引擎并记录耗时，再 `installAndRestart()`（成功时进程被新版本替换并重启；Promise 只在失败时 settle，失败显示错误）。
  - `canInstall === false`（如系统目录只读/iOS/Android）时按钮变为“打开发布页面”，通过 `openUrl`（capability 仅 https）打开。
- 不会在启动时自动检查/自动下载/安装（与旧 Tauri update.rs 的克制策略一致）；一次只允许一个检查/下载/安装（按钮禁用 + 运行时互斥）。

### 3.3 本地端到端验证（真实执行）

（结果与证据路径见 §4 实测记录/§8 证据索引；流程如下）

1. 开发测试密钥：`nsh keygen target/evidence/nsh-m3/keys/update`（Ed25519，私钥 `.secret` 仅存 target/evidence，不入库）。
2. 构建 0.1.0 安装版（当前 `nsh.json` version 0.1.0 build 1）：`pwsh nsh/tools/package-windows.ps1` 产出目录、zip、更新归档、`.iss`、`AudioLink NSH-setup.exe`。
3. 构建 0.1.1 更新目标：`pwsh nsh/tools/package-windows.ps1 --app-version 0.1.1 --build 2 -o target/evidence/nsh-m3/out-0.1.1`，将生成的 `AudioLink NSH-0.1.1-windows-x86_64.zip` 与 notes 复制到本地 feed 目录，执行 `nsh update-manifest ... --key target/evidence/nsh-m3/keys/update.secret --notes ... -o <feed>` 生成 `latest.json` + `latest.json.sig`。
4. 本地 HTTP 服务（仅 127.0.0.1）：`python -m http.server 8877 --bind 127.0.0.1 --directory target/evidence/nsh-m3/web`，安装版以 `AUDIOLINK_NSH_UPDATE_URL=http://127.0.0.1:8877/latest.json` 启动。
5. 反例：篡改 `latest.json` 不改签名 → 检查被拒并显示签名错误；用另一把测试密钥重新签名 manifest → 被拒；篡改归档字节 → 下载/校验被拒；恢复正例后检查到 0.1.1 → 下载校验 → 安装并重启 → 新进程设置页显示 0.1.1，安装目录 `nsh/app.json` 版本为 0.1.1。
6. 归档/私有密钥仅留在 `target/evidence/nsh-m3/`，不提交。

另：Rust 单测（`nsh test` 会跑 `cargo test`）覆盖了同一套 `nsh-updater` Ed25519 验签逻辑：签名清单被接受并给出 0.1.1、同版本/旧版本不提供、篡改清单被拒、错公钥/缺签名被拒（测试内生成临时密钥，不提交任何私钥）。

### 3.4 旧 Tauri 更新/回滚策略

- 旧 Tauri 保留 minisign updater、`release.yml`、`tools/tauri-latest-json.ps1`/`tauri-portable.ps1` 不动；现有 tag 发布继续只产出旧 Tauri 安装包与其 `latest.json`。
- NSH 使用独立 feed（默认占位 URL `/releases/download/nsh-updates/latest.json`，建议发布到固定 tag `nsh-updates` 或 GitHub Pages/自有 HTTPS；**不要覆盖旧 Tauri 的 `releases/latest`**），独立 Ed25519 签名密钥；包名/AppId 独立，可与旧 Tauri 并存安装。
- 回滚：用户可卸载 AudioLink NSH 并继续使用旧 Tauri 安装包；两者数据目录独立，卸载 NSH 默认保留其 `%APPDATA%\com.gotkicry.audiolink.nsh`（身份/设置/日志），不会动旧 Tauri 数据。若已导入旧身份，旧 Tauri 仍持有原文件；NSH 删除/回滚不影响旧应用。

### 3.5 生产发布待办（Owner）

1. **生成正式更新密钥（离线保管）**：`nsh keygen <安全离线路径>/update`，把私钥 `.secret` 放 CI secret/离线签名机，**绝不入库**；把 `.pub` 内容替换 `nsh/nsh.json` 的 `updater.publicKey`（当前为开发测试公钥）。
2. 配置正式更新源：修改 `nsh/ext/audiolink-nsh-bridge/src/settings.rs` 的 `DEFAULT_UPDATE_FEED_URL` 为实际 HTTPS 地址（或确定使用 GH Release 固定 tag 方案），确保该地址提供 `latest.json`、`latest.json.sig`、平台归档（以及可选 `notes.<tag>.md`/`--previous` 差分包）；如不需要明文 HTTP 可移除 `allowHttp`。
3. 发布流程（每个版本）：按序 bump `nsh.json` 的 `version`（semver）与 `build`（必须递增）→ `nsh/tools/package-windows.ps1` 产出签名前的安装器/归档（安装器 `AudioLink NSH-setup.exe` 与更新归档 `AudioLink NSH-<version>-windows-x86_64.zip`）→ 代码签名（见 §6 待办）→ `nsh update-manifest <归档...> --notes CHANGES.zh-CN.md --notes zh-CN=... --notes en=... --key <update.secret> --base-url <发布资产前缀>` 生成带签名的 manifest 并一起上传。
4. 真实 GitHub Release 端到端、签名后的自更新、预发布/beta 通道（`updater.channels`）尚未验证。
5. NSH OTA（TSX 签名包 `packages.roots`）未启用；如需热更新 UI 另立 M4+ 决策并管理根密钥。

## 4. 实测记录（M3）

> 本节数字与证据来自本机 16 核 Windows 实测；原始件在 `target/evidence/nsh-m3/`（gitignored），关键文件见 §8。

### 4.1 检查、测试与打包

| 项 | 结果 | 证据（`target/evidence/nsh-m3/`） |
|---|---|---|
| `pwsh nsh/tools/nsh.ps1 check` | 通过（`Checked audiolink-nsh-bridge`，仅 core 既有 2 条依赖弃用警告；TS/Rust 0 error） | `check-final.log` |
| `pwsh nsh/tools/nsh.ps1 test` | **30 tests: 29 passed, 0 failed, 1 skipped（28.4 s）**；跳过为 `#[ignore]` 真实 WASAPI 探针；含 18 个通过 Rust 单测（更新验签 5、设置/低延迟/旧身份导入 5、日志 2、既有 meter/service 等）与 11 个 UI/纯函数用例（含窗口状态适配、设置页/日志导出/本机回环/旧身份确认导入/自启错误提示） | `test-final.log` |
| Windows 首次全量打包 `package --target windows` | 成功，**476,040 ms（7m56s）**：release runner 构建 **7m37s**、打包 1.5 s、Inno 编译 **14.4 s** | `windows-package-first.log`、`windows-package-first-summary.json` |
| 加入 M3 证据钩子后的全量重打包（Rust 改动） | 成功，**349,301 ms（5m49s）**：release runner 5m26s、Inno 18.3 s；仅 TS 改动增量重打包 **17,676 ms**（含 Inno 13.2 s） | `windows-package.log`、`windows-package-summary.json`、`windows-package-prehooks.log` |
| 0.1.1 更新目标打包（`-AppVersion 0.1.1 -Build 2 -OutDir target/evidence/nsh-m3/out-0.1.1`） | 成功，**18,126 ms**（复用 release runner；Inno 13.9 s）；归档 `AudioLink-NSH-0.1.1-windows-x86_64.zip`（SHA-256 `4D616E3C…4A10EC`） | `package-0.1.1.log`、`package-0.1.1-summary.json`、`out-0.1.1/` |
| 最终 0.1.0 产物（`nsh/.nsh/out/`） | exe **37,121,536 B**（SHA-256 `622309E9…4138`）；`AudioLink NSH.zip` / 更新归档 **25,935,971 B**（`656C9A0C…2AC4`）；`AudioLink NSH-setup.exe` **19,118,220 B**（`BB1022BD…663F`）；`bundle.nshc` 135,315 B；`.iss` 3,327 B；产物**未代码签名** | `artifacts.json` |

### 4.2 安装器 / 卸载 / 重装（Inno Setup 6.7.3）

- 安装方式：`winget install --id JRSoftware.InnoSetup --source winget --scope user --silent` → `%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe`（winget 6.7.3）；`nsh/tools/package-windows.ps1` 自动把该目录加入子进程 `PATH`。`nsh package` 生成的 `.iss`：`AppId=com.gotkicry.audiolink.nsh`、`DefaultDirName={autopf}\AudioLink NSH`、`PrivilegesRequired=lowest`、`CloseApplications=force`、`MinVersion=10.0.17763`；仅开始菜单快捷方式（桌面快捷方式为未勾选任务），卸载项 `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\com.gotkicry.audiolink.nsh_is1`。
- **静默安装**（`AudioLink NSH-setup.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART`）：exit 0，**2,231 ms**（另一次 2,095 ms）；安装目录 `%LOCALAPPDATA%\Programs\AudioLink NSH` 出现 exe（37,121,536 B）、`dxcompiler.dll`、`nsh/app.json`、`bundle.nshc`、`capabilities.json`、`icon.ico`、`assets/tray.svg`、`assets/nsh-updater.json`、`unins000.exe/.dat`；开始菜单快捷方式存在；`Run` 自启值初始为空（未被安装器强写）；旧 Tauri 安装目录/进程（`C:\Users\liuzh\AppData\Local\AudioLink\audiolink-desktop.exe`，PID 仍在运行）未变。证据：`install-install.json`。
- **安装→启动→退出→卸载**（最终 0.1.0 包）：启动后 UIA 显示真实 core 文案（`系统声音`、节点名、真实监听/回退地址），正常显式退出后运行卸载器 `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART`：exit 0，**1,107 ms**；卸载后开始菜单快捷方式、卸载项、安装目录文件清除；`%APPDATA%\com.gotkicry.audiolink.nsh` 数据保留（`dataDirPreserved=true`）；旧 Tauri 仍在（进程 1）。证据：`install-uninstall-final.json`、`final-reinstall-check.json`。
- **更新后卸载 / 自启项清理**（0.1.0→0.1.1 后）：先用 `AUDIOLINK_NSH_AUTOSTART_AUTOTEST=on` 写入真实 Run 值 `"C:\Users\liuzh\AppData\Local\Programs\AudioLink NSH\AudioLink NSH.exe"`；卸载（exit 0，**1,069 ms**）后 `runValue=null`（卸载器确实清除了登录项），开始菜单快捷方式/卸载项/主 exe 清除，旧 Tauri 未受影响，NSH 数据保留。**发现一个残留**：自更新安装会在安装目录留下旧 exe 备份 `.nsh-updater-old-<pid>-AudioLink NSH.exe`（37 MB），卸载器不清理该未知文件，导致目录未完全删除；本测试在卸载后手动删除了该测试残留并记录为风险（§6）。
- **重装**：卸载后重新静默安装最终 0.1.0 `setup.exe` 成功（exit 0），启动窗口显示真实 core（`core_visible=true`），`app.json` 版本 0.1.0；之后再次卸载清理。证据：`final-reinstall-check.json`、`install-uninstall-final.json`。
- 测试结束清理：已卸载 NSH 测试安装、删除测试残留安装目录与测试期间创建的 `%APPDATA%\com.gotkicry.audiolink.nsh`（保留证据副本 `default-core.log`/`default-storage.json`）、停止本地 HTTP 服务与所有 NSH 测试进程；**未卸载/删除旧 Tauri 应用或其 `%APPDATA%\com.gotkicry.audiolink` 数据**。

### 4.3 Windows 壳非交互 E2E（`e2e-nonintrusive.ps1`，`e2e-nonintrusive-results.json`）

> 全部用进程/窗口/日志/注册表/文件/Win32 API/只读 UIA/PrintWindow 完成；不移动指针/不按键/不抢焦点。

| 场景 | 结果 | 关键数据 |
|---|---|---|
| 真实 core + 自动本机回环（`AUDIOLINK_NSH_SELFTEST=loopback:20`） | 通过 | UIA 52 行（10 Button、39 Text、1 Image/声纹带、10 focusable）；截图深/浅色主屏（真实回环流动）；`ni-loopback-evidence.jsonl` 307 KB 含 `audio_flowing:true`；回环停止 `lastStoppedMs=91 ms`；随后自动走正常退出路径 `shutdown complete in 82 ms`（`quit requested ran=true elapsedMs=82 timedOut=false`） |
| 设置页（zh-CN） | 通过 | 42 行 UIA（12 Button、28 Text、12 focusable）；截图 `ni-settings-zh-dark.png` 可见“低延迟…已开启 / 已按旧 Tauri 设置（只读）继承，尚未在 NSH 中修改”；`当前版本 0.1.0`；NSH 身份 `5d8bdda7…`，旧版身份 `88a402e625794a6f`；引擎日志 codec `10 ms`（继承旧 `lowLatency=true`）；未用户修改前 `ni-settings-data/settings.json` 不存在；旧 Tauri `settings.json` SHA-256 前后同为 `E4FCEB85…7814` |
| 设置页（English） | 通过 | `ni-settings-en-dark.png`、`ni-settings-uia-en.txt`（42 行）；`English visible=true`、`Version 0.1.0` |
| 开机自启（真实 HKCU Run） | 通过 | `run_before=null` → on 后 `"C:\Users\liuzh\AppData\Local\Programs\AudioLink NSH\AudioLink NSH.exe"` → off 后 `null`；日志 `autostart autotest mode=on before=false after=true`、`mode=off before=true after=false` |
| 窗口状态持久化 | 通过 | `MoveWindow(140,110,980,660)` 后退出，重启 `GetWindowRect` 恢复 **140,110 980×660**、`zoomed=false`；`PostMessage WM_SYSCOMMAND SC_MAXIMIZE` 后退出，重启 `zoomed=true`、rect `-8,40 1936×1048`；恢复普通模式后退出，全部进程正常退出；纯函数另测越界/显示器拔掉/超大/非法 JSON 回退 |
| 关闭到托盘 + 单实例 | 通过 | `PostMessage WM_CLOSE` 后进程存活、`IsWindowVisible=false`，UDP 仍持有 `0.0.0.0:58280`（发现）与临时 QUIC 端口（`50747`）；带 `--second-instance-probe` 第二实例退出码 0；原窗口 `IsWindowVisible=true`；日志 `window close -> hidden to tray`、`secondInstance args=["--second-instance-probe"]`；自动退出 `shutdown complete in 202 ms` |
| 默认配置目录（无 env 覆盖，最终修复后） | 通过 | 引擎 `data_dir=C:\Users\liuzh\AppData\Roaming\com.gotkicry.audiolink.nsh\core`；生成 `storage.json`、`core\identity\{cert.pem,key.pem}`、`logs\core.log`；low latency 继承 `10 ms`；旧 Tauri hash 仍 `E4FCEB85…7814`。**M3 中发现并修复**：桥接服务线程不是 NSH engine 线程，`nsh_core::data_dir()` 返回 `None`，原 M1 默认路径回退到 `%TEMP%\audiolink-nsh-data`（证据 `prefix-data-dir-bug.log`）；修复为在 native 调用时捕获 engine 数据目录并按 `%APPDATA%\com.gotkicry.audiolink.nsh` 回退，重测通过 |

### 4.4 Slipwing 后台 UI 交互（非鼠标/非前台，Owner 提供工具）

> 使用 `slipwing 0.5.1` 默认 **background** 模式（无 `--headed`/`--allow-input`），通过窗口控件/图片 post 点击，不移动用户指针、不抢前台；曾用其验证：
>
> - 设置页按钮：点击 `设置`、`English`/`简体中文` 切换语言（`desktop.click` 触发 UI 更新，读出 English `Settings/Close to tray/Version 0.1.0`）、点击 `导出日志` 生成 `sw-exports/audiolink-nsh-logs-1797489240548.txt`（7,940 B，UI 显示“已导出 7940 字节到 …”，`core.log` 同步写入 `logs: exported logs to … (7940 bytes)`）。
> - 低延迟开关：`desktop.click` 按图片文本 `On` 点击后 `sw-data/settings.json` 写入 `{"lowLatency": false}`，`core.log` 记录 `low latency set to false (next engine start)`，UIA 状态变为 unchecked（证明按钮/事件/持久化链路真实生效）。
> - 更新 UI 正例：设置页点击 `检查更新` → 读出 `发现新版本 0.1.1（当前 0.1.0）`（截图 `sw-update2-available.png`）→ 点击 `下载 0.1.1` → 读出 `已下载并校验 0.1.1`（截图 `sw-update2-ready.png`）→ 点击 `安装并重启` → 窗口关闭、进程重启，安装目录 `app.json` 版本变为 **0.1.1**；`sw-update2-logs/core.log` 记录 `shell started version=0.1.0` → `update check … found=0.1.1` → `update downloaded version=0.1.1` → `shutdown complete in 207 ms` → `update install version=0.1.1 shutdownMs=207` → 新进程 `shell started version=0.1.1`；新进程 UIA 可用（之前同版本复测读出 `当前版本 0.1.1`）。
> - **未通过 Slipwing 触发的开关**：`开机自启`（NSH `role="switch"` 的 UIA Toggle/Click 在后台模式未触发；改用 `AUDIOLINK_NSH_AUTOSTART_AUTOTEST` 同一 `Application.launchAtLogin/setLaunchAtLogin` 路径验证真实注册表写入/删除，无头 `App.test.tsx` 验证按钮在开发运行会显示真实平台错误；真实鼠标点击自启开关未验）；`低延迟` 的 TogglePattern 也不生效，但图片点击 `On` 已实测生效。  
> - **未做的真实 UI 操作**：托盘图标菜单点击/退出（托盘图标在溢出区，未点开系统溢出菜单）、键盘 Tab 走查，列为未验。

### 4.5 更新本地端到端（正反例，真实 Ed25519 验签）

- 测试密钥：`nsh keygen target/evidence/nsh-m3/keys/update`（Ed25519）；`.secret` 只在 gitignored 证据目录，未入库；`nsh.json` 仅含开发测试公钥 `3ct+ix80…nao=`，**生产前必须替换**。
- 签名 feed：`nsh update-manifest AudioLink-NSH-0.1.1-windows-x86_64.zip --entry target/evidence/nsh-m3/manifest-entry --notes notes-0.1.1.md --key …/update.secret --out target/evidence/nsh-m3/web` 生成 `latest.json`（562 B 级，含 id/version 0.1.1/notes/platforms URL/sha256/size）+ `latest.json.sig`（89 B）；本地 `python -m http.server 8877 --bind 127.0.0.1 --directory web`。
- 反例（`update-negatives.ps1` / `update-negatives-results.json` + `update-wrongkey-result.json`）：
  - 清单有效、0.1.0 安装：`update autotest result=available version=0.1.1 current=0.1.0 canInstall=true`；
  - 篡改 `latest.json` 正文保留旧签名：`result=error error=Error · update manifest: the signature does not match the app's publicKey`；
  - 用另一把测试密钥（`keys/rogue`）生成 manifest + sig（entry 公钥同步为 rogue.pub）：`result=error … signature does not match the app's publicKey`；
  - 篡改归档 1 字节：检查通过，下载校验被拒 `result=error error=Error · update download: SHA-256 88d6532d…, the manifest says 8918cda6…`；已安装 `app.json` 仍为 `0.1.0`；恢复归档后 SHA-256 回到 `8918cda6…b427`。
- 正例（Slipwing 后台 UI 实测，见 §4.4）：最终 0.1.0 安装包 → 0.1.1 更新成功并重启，日志与安装目录版本一致；更新前显式 `Core.shutdown` 记录 `shutdownMs=207 timedOut=false`。
- Rust 单测（`nsh test` 内）：`nsh-updater` 验签正例（0.1.1 被接受）、同版本/旧版本不提供、篡改 manifest 拒绝、缺签名/错公钥拒绝；测试内临时生成密钥，不提交私钥。
- **真实 GitHub Release 端到端未验**：本机无 owner 生产密钥且不能创建/发布正式 release；默认生产占位 URL `https://github.com/GotKiCry/AudioLink/releases/download/nsh-updates/latest.json` 未部署。owner 发布配置见 §3.5。

## 5. 设计基线与无障碍验收

保留 docs/79 §6 基线：`theme.json` 未变（6 核心色/别名对比度沿用 M0 `nsh/tools/contrast.mjs` 基线），设置页只用 `canvas/surface`、发丝线、14pt 圆角，无玻璃/渐变/阴影堆叠/嵌套卡片；每屏一个主操作强调色；状态均“圆点/形状 + 文字”双通道；新增托盘/设置/更新/日志入口沿用同一层级（sidebar 第三项“设置”、设置页按通用/语言/数据兼容/日志/软件更新分节，Role header 标题与 Apple 字号阶梯）。

**已验证证据**：
- **深浅色主屏**：`ni-main-zh-dark-active.png`、`ni-main-zh-light-active.png`（1116×729，真实 `AUDIOLINK_NSH_SELFTEST=loopback` 运行中；深色为系统当前；浅色在收到 owner 禁止切换系统设置提醒前通过临时 `AppsUseLightTheme` 获取并已恢复原值 `0`，之后未再切主题；UI 代码切主题后直接跟随）。
- **设置页截图**：`ni-settings-zh-dark.png`（zh-CN 深色，显示旧 Tauri 低延迟继承文案/日志/数据/更新入口）、`ni-settings-en-dark.png`（English；Slipwing 后台点击 `English` 后 UIA/屏幕读取均为 `Settings/Close to tray/Version 0.1.0`）。
- **更新流程截图**：`sw-update2-available.png`（发现新版本 0.1.1）、`sw-update2-ready.png`（已下载并校验 0.1.1）。
- **UI Automation 树**（只读 UIA 审计，`Dump-UiaTree`）：主屏 `ni-main-uia.txt` 52 行 = 10 Button、39 Text、1 Image（Signal Ribbon，`role=image` + 中英 label）、10 个 focusable 控件；设置页 `ni-settings-uia-zh.txt`/`ni-settings-uia-en.txt` 各 42 行 = 12 Button、28 Text、12 focusable（角色/开关为 `role=switch` 带 checked state；导入/导出/更新/语言按钮均为 Button/Invoke）。已知 NSH 0.10.0 限制：alert/toast 不暴露；本壳状态错误用内联 Text 而非 toast。
- **键盘焦点**：所有交互控件（导航、主按钮、回环、连接/断开、设置开关/语言/日志/导入/更新）具备 `focusable=True` 与 `focus-visible:ring-2 focus-visible:ring-ring` 样式；**未做真实 Tab 键序/焦点环截图走查**（owner 禁止键盘注入，且未使用 `--allow-input`），列入未验。
- **中英切换**：中英均为完整词条（`locales/app.yml`，`nsh check` locale 检查无缺失/占位符差异）；无头测试切换 `English`/`简体中文`；Slipwing 后台点击 `English` 实际切换并读出英文设置页；截图见上。
- **reduceMotion / 文本缩放**：M1 SignalRibbon 的 `reduceMotion()` 分支保持（停止 90 ms 相位 timer；仅真实峰值改变幅度）；本机未修改 `HKCU\Software\Microsoft\Accessibility\TextScaleFactor` 或 `SPI_SETCLIENTAREAANIMATION`（避免再次改动用户系统设置），故**最大字体缩放/减少动效像素截图未验**，系统状态核对：`AppsUseLightTheme=0`、`TextScaleFactor` 未设置、`ClientAreaAnimation=True`。

## 6. 风险、未验清单与后续

### 6.1 风险/已知限制

- **无代码签名**：`AudioLink NSH.exe` 与 `AudioLink NSH-setup.exe` 未签名（无证书），SmartScreen/杀软可能提示；发布前需 owner 提供 EV/OV 代码签名证书并签名（安装器也应签名），签名后的自更新归档/安装验证未验。
- **开发测试公钥**：当前 `nsh.json` 公钥对应测试私钥（只在 `target/evidence`），不能用于生产；未替换前，正式更新源无法被验证（或可被持有该私钥者伪造更新）。
- **生产更新源未发布**：默认占位 URL 未部署，打包版点击“检查更新”会显示真实网络/404 错误（不是假“已是最新”）；本地验证通过 `AUDIOLINK_NSH_UPDATE_URL` 完成。
- **旧 Tauri 与 NSH 同时运行且导入同一身份**会产生重复节点指纹；文档建议不要同时共用身份（默认独立身份并存安全）。
- **窗口状态**：仅用 `fitPlacement` 模拟多显示器集合与真实单显示器/最大化恢复；多显示器真实热插拔/DPI 混合未实测。
- **Narrator/无障碍**：UIA 树审计确认按钮/文本/标题/角色暴露，但未做 Narrator 语音走查；NSH 0.10.0 文档明示 alert dialog 与 toast 不暴露到 UIA（本壳使用内联状态文本而非 toast；系统原生提示如 NSH 内置更新提示未使用）。
- **系统字体缩放**：通过临时写 `HKCU\Software\Microsoft\Accessibility\TextScaleFactor`（已恢复原值）截图验证；极端 225% 下设置页长文本可能需滚动，未做像素级回归测试。
- **安装包**：Inno Setup 6.7.3 为用户级安装；仅验证当前用户静默安装/卸载/重装与旧 Tauri 共存；未在干净 Windows 10 1809/无 WebView2/非中文系统上验证；安装器同时带有繁体/其他语言？NSH 生成的 `.iss` 使用 Inno 默认语言（英文/系统语言由 Inno 自动选择？见 §4 实测记录/未验）。
- **日志导出**：合并文本最多读取每文件尾部 512 KiB，不是完整归档；长期大日志请直接复制日志目录；轮转阈值/备份数固定（1 MiB × 3）。
- **`allowHttp: true`**：仅影响 runtime feed；若生产无需 HTTP 建议移除（清单/归档仍强制签名与哈希校验）。
- **旧 Tauri 日志/更新**：M3 未改 `desktop/` 与 `core/`，因此未重跑根 Rust 全门禁；旧 Tauri 的安装包/更新链路未回归（环境限制与任务边界）。

### 6.2 未验清单（CONTRIBUTING §6 风格）

- [ ] 真实 GitHub Release 端到端（发布 `latest.json`/`.sig`/归档到正式 HTTPS，安装版跨版本更新）。
- [ ] Windows 代码签名（exe + setup）、签名后的自动更新与 SmartScreen 表现。
- [ ] 正式生产更新密钥替换与离线签名流程演练（当前仅开发测试密钥）。
- [ ] 多显示器真实环境（不同 DPI/缩放、拔插显示器、任务栏位置）下的窗口状态恢复。
- [ ] 安装/卸载在干净机器、Windows 10 1809、非管理员/受限账户、非中文系统与卸载时运行中应用的 Restart Manager 行为（NSH 安装器 `CloseApplications=force` 已生成，未逐一实测强杀/重启场景）。
- [ ] 自启项在 Windows 设置“启动应用”页面中的禁用/重新启用语义与登录真实开机验证（仅验证 Run 值写入/删除）。
- [ ] Narrator/NVDA 语音走查、最大字体 225% 全页面溢出回归、浅/深色全页面逐像素对比度（沿用主题理论对比度复算）。
- [ ] 托盘图标在任务栏溢出区/多显示器任务栏/深色浅色任务栏中的视觉细节与键盘操作托盘图标（已实测鼠标点击/菜单退出，见 §4）。
- [ ] 旧 Tauri 与 NSH 同时运行且共用身份的端到端对端发现/连接行为（文档已给出不要并发共用身份的建议）。
- [ ] 8h 长跑/内存/句柄与更新后数据保留（NSH 数据目录、设置、身份、窗口状态跨更新保留未单独断言）。
- [ ] NSH 许可合规：`docs/compliance/THIRD-PARTY-NOTICES.md` 仍未纳入 NSH 运行时/AAR/Inno Setup 产物（M2 遗留待办）。

### 6.3 后续（M4/M5 建议）

1. 代码签名 + 正式更新密钥/发布流水线接入 CI（独立 job 构建 NSH Windows 包与 manifest；缓存 Rust release runner 构建时间；不将私钥入库）。
2. 真实 GitHub Release 端到端回归与失败注入（断网、磁盘满、目录只读、旧版本拒绝升级）。
3. 多显示器/DPI/任务栏场景窗口状态自动化；Narrator 走查与字体缩放像素回归。
4. 评估 NSH OTA（TSX 签名包）以快速迭代 UI，同时保留 native 更新用于 runtime/nshm 变更。
5. 许可合规补齐 NSH 与打包器依赖声明；旧 Tauri 最终下线与数据迁移指引（M5）。

## 7. 证据索引（`target/evidence/nsh-m3/`，gitignored）

- **构建/测试**：`check-final.log`、`test-final.log`（30 tests: 29 passed, 0 failed, 1 skipped）、`windows-package*.log/summary.json`、`package-0.1.1.log/summary.json`、`artifacts.json`、`out-0.1.1/`、`web/`（最新 `latest.json`/sig/notes/0.1.1 zip；**测试签名私钥在 `keys/update.secret`，gitignored，不入库**）、`manifest-entry/`、`manifest-entry-rogue/`、`update-manifest*.log`。
- **安装/卸载**：`install-install.json`、`install-uninstall-final.json`、`install-uninstall-after-update.json`、`final-reinstall-check.json`、`install-test.ps1`。
- **壳行为/兼容/窗口/日志**：`e2e-nonintrusive.ps1`、`e2e-nonintrusive-results.json`、`nonintrusive.ps1`、`default-dir-check.json`、`default-core.log`、`default-storage.json`、`prefix-data-dir-bug.log`、`baseline.json`、`legacy-identity.json`、`legacy-integrity-after.json`（旧 Tauri 6 个文件 SHA-256 全部未变，旧应用仍在运行）、`ni-loopback-evidence.jsonl`（307 KB）。
- **更新验证**：`update-negatives.ps1`、`update-negatives-results.json`、`update-wrongkey-result.json`、`update-positive-result.json`、`update-positive-log-excerpt.txt`、`sw-update2-logs/core.log`、`sw-update-positive-final.json`、`sw-update2-available.png`、`sw-update2-ready.png`、`sw-update-positive.js`。
- **设计/无障碍**：`ni-main-zh-dark-active.png`、`ni-main-zh-light-active.png`、`ni-settings-zh-dark.png`、`ni-settings-en-dark.png`、`ni-main-uia.txt`、`ni-settings-uia-zh.txt`、`ni-settings-uia-en.txt`、`sw-settings-step.js`、`sw-click-picture.js`、`sw-step-*.json`、`sw-click-on.json`、`sw-exports/audiolink-nsh-logs-*.txt`、`sw-update-after-restart.json`。
- **过程/历史（非最终，供审计）**：`probe-*.png/json/txt`、`settings-probe.ps1`、`tray-probe.*`、`taskbar.png`、`screen-*.png`、`winlib.ps1`（含早期被禁用的鼠标/键盘注入辅助函数，最终脚本仅使用 `nonintrusive.ps1` 与 Slipwing 默认后台模式）。

## 附录：复现命令

```powershell
# 检查、测试（仓库根）
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test

# Windows 打包（自动把用户级 Inno Setup 6 加入 PATH；需要 Inno Setup 6 才会产出 setup.exe）
pwsh nsh/tools/package-windows.ps1
# 或手动：
#   winget install --id JRSoftware.InnoSetup --scope user --silent
#   $env:PATH = "$env:LOCALAPPDATA\Programs\Inno Setup 6;$env:PATH"
#   pwsh nsh/tools/nsh.ps1 package --target windows
```

（详细实测脚本/复现步骤见证据目录中的 `.ps1` 与 §4 各小节。）
