# AudioLink

[![稳定版](https://img.shields.io/github/v/release/GotKiCry/AudioLink?label=stable)](https://github.com/GotKiCry/AudioLink/releases/latest)
[![预览版](https://img.shields.io/badge/preview-v1.1.0--alpha.1-orange)](https://github.com/GotKiCry/AudioLink/releases/tag/v1.1.0-alpha.1)
[![License: MITNC-1.1](https://img.shields.io/badge/License-MITNC--1.1-red.svg)](LICENSE)

AudioLink 让 Windows 电脑和 Android 手机在同一局域网内实时传输音频。你可以用手机收听电脑的系统声音，在电脑上播放手机麦克风采集的声音，或让多台设备同时播放同一路音频。两台 Android 手机也可以直接连接。

## 下载

**[v1.1.0-alpha.1 预览版](https://github.com/GotKiCry/AudioLink/releases/tag/v1.1.0-alpha.1)** 带来了新版 Windows 和 Android 界面。现在可以浏览其他页面并继续播放，切换广播和接收模式时再断开原有连接。

| 设备 | 下载预览版 | 使用方式 |
| --- | --- | --- |
| Windows x64 | [安装包](https://github.com/GotKiCry/AudioLink/releases/download/v1.1.0-alpha.1/AudioLink_1.1.0-alpha.1_x64-setup.exe) · [便携版](https://github.com/GotKiCry/AudioLink/releases/download/v1.1.0-alpha.1/AudioLink_1.1.0-alpha.1_x64_portable.zip) | 运行安装包，或解压整个便携包后打开 `AudioLink.exe` |
| Android 8.0+，64 位 ARM | [arm64-v8a APK](https://github.com/GotKiCry/AudioLink/releases/download/v1.1.0-alpha.1/app-arm64-v8a-release.apk) | 适用于大多数新款手机 |
| Android 8.0+，32 位 ARM | [armeabi-v7a APK](https://github.com/GotKiCry/AudioLink/releases/download/v1.1.0-alpha.1/app-armeabi-v7a-release.apk) | 适用于运行 32 位系统的 ARM 设备 |

预览版请手动下载安装。Windows 安装包尚未做代码签名，下载后可核对 [SHA-256 校验值](https://github.com/GotKiCry/AudioLink/releases/download/v1.1.0-alpha.1/SHA256SUMS.txt)。也可下载 [最新稳定版](https://github.com/GotKiCry/AudioLink/releases/latest) 或浏览 [全部版本](https://github.com/GotKiCry/AudioLink/releases)。

## 第一次连接

1. **让设备接入同一局域网。** 电脑可以接网线，手机可以连 Wi-Fi。请确认路由器允许设备之间互相访问。
2. **在有声音的设备上开启广播。** 打开「广播」页，按需点击「切换到广播」。Windows 会使用系统声音。Android 请选择「麦克风」或「系统内录」，完成授权后自动开始广播。
3. **在播放设备上连接主机。** 打开「接收」页，按需点击「切换到接收」，从发现的主机中选择广播设备。连接后自动播放。要让更多设备收听，在每台设备上重复这一步。

广播端只公布自己并等待连接，接收端负责查找和连接主机。如果列表为空，可以刷新或手动输入主机 IP。Android 的历史记录会标记当前正在广播的主机，扬声器图标显示播放或静音状态。

### 播放与延迟

- **多路混音**　接收端可同时连接多台主机，分别调节每一路的音量、静音或断开连接。
- **多设备同步**　内核通过时钟同步和预约播放对齐各设备的播放时间，组内同步目标为 ±10 ms。实际偏差会受到网络和音频输出设备影响。
- **逐设备调整**　在设备详情中选择优先降低延迟或优先保持播放稳定。每台设备的抖动缓冲策略独立保存，并同步给对端。
- **手机内录**　需要 Android 10 或更高版本，每次开始内录时都要授权。部分应用会限制音频捕获。

[中文用户手册](docs/manual/user-guide.zh-CN.md) · [故障排查](docs/manual/troubleshooting.zh-CN.md) · [English guide](docs/manual/user-guide.en-US.md) · [Troubleshooting](docs/manual/troubleshooting.en-US.md)

## 开发与构建

| 目录 | 职责 |
| --- | --- |
| [core/crates](core/crates) | 共享 Rust 内核，使用 Opus 编码、QUIC 数据报传输音频、可靠流传输控制消息，负责设备发现、时钟同步、抖动缓冲和混音 |
| [nsh](nsh) | Windows 和 Android 的 Native Shell 界面。Windows 通过 Rust 桥接内核，用 WASAPI 采集和播放 |
| [android](android) | Kotlin 宿主通过 NshView 加载界面，通过 UniFFI 调用内核，负责前台服务、系统内录和音频播放 |
| [desktop](desktop) | 旧版 Tauri 桌面客户端，供维护旧版本使用 |
| [tools](tools) | 构建、版本检查和依赖许可审计脚本 |

在 Windows 上准备 Rust、cargo-nextest、PowerShell 7 和 NSH CLI 0.10.0。Rust 工具链由根目录和 `nsh/` 各自的 `rust-toolchain.toml` 指定。生成 Windows 安装包还需 Inno Setup 6。具体环境见 [NSH 构建指南](nsh/README.md) 和 [贡献指南](CONTRIBUTING.md)。

在仓库根目录运行检查并构建 Windows 版本。

```powershell
cargo fmt --all --check
cargo clippy --workspace --exclude audiolink-desktop --all-targets --all-features -- -D warnings
cargo nextest run --workspace --exclude audiolink-desktop --lib --tests
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test
pwsh nsh/tools/package-windows.ps1
```

Android 构建需要 JDK 17、Android SDK 37、NDK 和 cargo-ndk。先生成界面资源，再由 Gradle 编译两种 ARM 架构的 Rust 内核并打包 APK。

```powershell
rustup target add aarch64-linux-android armv7-linux-androideabi
cargo install cargo-ndk --locked
$env:GRADLE_USER_HOME = Join-Path $PWD '.gradle-home'
pwsh nsh/tools/build-android-bundle.ps1
pwsh tools/gradlew.ps1 assembleDebug
```

## 文档索引

| 文档 | 内容 |
|---|---|
| [`docs/00-overview.md`](docs/00-overview.md) | 一页纸总览：定位、边界、关键决策速查 |
| [`docs/01-requirements.md`](docs/01-requirements.md) | 需求规格（FR-01…FR-40、NFR、验收标准、决策追溯表） |
| [`docs/02-architecture.md`](docs/02-architecture.md) | 总体架构：分层、线程模型、同步、混音、可观测性 |
| [`docs/03-protocol.md`](docs/03-protocol.md) | **ALP/2 协议规格**（字节级帧格式、命令表、时钟同步、测试向量） |
| [`docs/04-tech-stack.md`](docs/04-tech-stack.md) | 技术选型 ADR 与版本矩阵（含回退路径） |
| [`docs/05-roadmap.md`](docs/05-roadmap.md) | M0–M5 里程碑、验收标准、风险清单 |
| [`docs/06-dev-environment.md`](docs/06-dev-environment.md) | 开发环境、构建命令、踩坑清单、CI 设计 |
| [`docs/07-migration-notes.md`](docs/07-migration-notes.md) | 从 AudioPipe 迁移：继承什么、绝不再犯什么、合规红线 |
| [`docs/08-ui-spec.md`](docs/08-ui-spec.md) | 桌面端与 Android 端 UI 规格、文案与视觉验收（历史 Fluent 2 口径） |
| [`docs/09-benchmark-notes.md`](docs/09-benchmark-notes.md) | 对标研究（Snapcast / Jamulus / AudioRelay 等）与设计约束 |
| [`docs/79`](docs/79-nsh-migration-m0.md) – [`docs/84`](docs/84-nsh-migration-m5.md) | NSH 迁移 M0–M5：方案/真实 core/Android 嵌入/Windows 产品化/M4 评估/M5 收口与 owner 待办 |
| [`docs/85`](docs/85-low-latency-hot-apply.md) / [`docs/86`](docs/86-android-ui-redesign.md) | 低延迟热切换；Android NSH 首屏重设计、apple-design-skill 评审、旧 Compose UI 删除与验证证据 |

## 许可与归属

主分支中的 AudioLink 自有代码与文档采用 **MIT + No Capture License（MITNC-1.1）**，标识符为 `LicenseRef-MITNC-1.1`。这是一份源码可用许可。符合条款的使用者可以使用、修改、分发和销售作品，分发时须保留版权声明、完整许可证及相关归属信息。适用范围与排除条款见 [LICENSE](LICENSE) 和 [MITNC 官方说明](https://github.com/the-shop/mitnc/tree/v1.1)。

预览版 [v1.1.0-alpha.1](https://github.com/GotKiCry/AudioLink/blob/v1.1.0-alpha.1/LICENSE) 发布时采用 Apache-2.0。历史版本的许可以对应 Git 标签中的 `LICENSE` 为准。

AudioLink 参考了 [HeHang0/AudioShare](https://github.com/HeHang0/AudioShare) 的声道路由、远端音量和局域网发现设计，独立实现了 ALP/2 协议和音频内核。上游归属见 [NOTICE](NOTICE)，依赖组件的许可证见 [第三方声明](docs/compliance/THIRD-PARTY-NOTICES.md)。
