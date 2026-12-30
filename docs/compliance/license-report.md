# 依赖许可审计报告（自动生成）

> 由 `tools/license-audit.ps1` 生成，**请勿手改**：改策略去改 `core/crates/audiolink-tools/src/license.rs` 的白/黑名单。
> 判定语义：`OR` 任一可用即可、`AND` 全部必须可用、`WITH` 当原子；
> 未声明的许可以及 `AND`/`OR` 混用的表达式一律进 `notice`（交给人看，不自动放行也不自动拒绝）。

| 来源 | 包数 | allowed | notice | denied |
|---|---|---|---|---|
| Rust（cargo metadata） | 839 | 809 | 30 | 0 |
| 前端（pnpm licenses） | 154 | 151 | 3 | 0 |

**Rust：无 `denied` 依赖。**

### Rust · notice（30 个，需要人看一眼）

| 包 | 版本 | 许可 |
|---|---|---|
| audiolink-audio | 1.1.0-alpha.1 | ..\..\..\LICENSE |
| audiolink-desktop | 1.1.0-alpha.1 | ..\..\LICENSE |
| audiolink-discovery | 1.1.0-alpha.1 | ..\..\..\LICENSE |
| audiolink-engine | 1.1.0-alpha.1 | ..\..\..\LICENSE |
| audiolink-ffi | 1.1.0-alpha.1 | ..\..\..\LICENSE |
| audiolink-identity | 1.1.0-alpha.1 | ..\..\..\LICENSE |
| audiolink-net | 1.1.0-alpha.1 | ..\..\..\LICENSE |
| audiolink-nsh-bridge | 0.1.0 | ../../../LICENSE |
| audiolink-proto | 1.1.0-alpha.1 | ..\..\..\LICENSE |
| audiolink-tools | 1.1.0-alpha.1 | ..\..\..\LICENSE |
| audiolink-types | 1.1.0-alpha.1 | ..\..\..\LICENSE |
| cssparser | 0.36.0 | MPL-2.0 |
| cssparser-macros | 0.6.1 | MPL-2.0 |
| dtoa-short | 0.3.5 | MPL-2.0 |
| encoding_rs | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause |
| option-ext | 0.2.0 | MPL-2.0 |
| selectors | 0.36.1 | MPL-2.0 |
| unicode-ident | 1.0.24 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| unicode-properties | 0.1.5 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| uniffi | 0.29.5 | MPL-2.0 |
| uniffi_bindgen | 0.29.5 | MPL-2.0 |
| uniffi_core | 0.29.5 | MPL-2.0 |
| uniffi_internal_macros | 0.29.5 | MPL-2.0 |
| uniffi_macros | 0.29.5 | MPL-2.0 |
| uniffi_meta | 0.29.5 | MPL-2.0 |
| uniffi_pipeline | 0.29.5 | MPL-2.0 |
| uniffi_udl | 0.29.5 | MPL-2.0 |
| webpki-root-certs | 1.0.9 | CDLA-Permissive-2.0 |
| webpki-root-certs | 1.0.12 | CDLA-Permissive-2.0 |

**前端：无 `denied` 依赖。**

### 前端 · notice（3 个，需要人看一眼）

| 包 | 版本 | 许可 |
|---|---|---|
| lightningcss | 1.32.0, 1.33.0 | MPL-2.0 |
| lightningcss-win32-x64-msvc | 1.32.0, 1.33.0 | MPL-2.0 |
| lru-cache | 11.5.2 | BlueOak-1.0.0 |

## 覆盖面（诚实清单）

- **已覆盖**：Rust workspace 的全部依赖（`cargo metadata`）、桌面前端依赖（`pnpm licenses`）；
  Android（Gradle/Maven）依赖由 `--android` 纳入 —— 是否采集见文末「Android（Gradle/Maven）依赖」一节（**未采集时那里会显式写明**，不会静悄悄缺席）。
- **未覆盖**：随包分发的二进制（.exe / .apk 内的第三方库）、字体与图标资源。
- 署名/免责文本的**投放位置已在产品内**：桌面「关于 / 第三方声明」面板读 `resource_dir()/THIRD-PARTY-NOTICES.md`，
  Android「开源许可」页读 `assets/THIRD-PARTY-NOTICES.md`（见 `docs/41-compliance-license-audit.md` §7/§9）。
## Android（Gradle/Maven）依赖

> 采集：解析 `gradlew :app:dependencies` 的依赖树 + 读 Gradle 缓存里 POM 的 `<licenses>`；
> POM 写的是自然语言许可名，规范化成 SPDX 与判定都在本 crate 里完成（可离线单测）。

| 指标 | 值 |
|---|---|
| 组件 | 47 |
| allowed | 46 |
| notice | 1 |
| denied | 0 |

| 包 | 版本 | 许可 | 判定 |
|---|---|---|---|
| com.google.guava:listenablefuture | 1.0 | (未声明) | notice |



---

# NSH 运行时组件许可清单（Android `nsh.aar` / `libnsh.so`）

> 适用范围：`android/app/libs/nsh.aar`（官方 NSH v0.10.0 `nsh-embed-android.zip` 的 release AAR，SHA-256 `9fc0b6373dbbbbeab8941216e7a612663763fe2611647b791c57dc67acd41af7`）内嵌的 `libnsh.so` 与 Java 运行时（`classes.jar`）。
> 生成依据：官方源码 tag `v0.10.0`（`longbridge/nsh`，Apache-2.0）的 `Cargo.lock` + `crates/nsh-platform-android/Cargo.toml` 默认 features（`js,shader,editor,emoji-picker,highlight,math,plot,rich-editor,term,zlib,crypto,websocket,updater,svg`）在 `--locked --filter-platform aarch64-linux-android` 下的 `cargo metadata` 依赖闭包；并用 `nsh.aar` 中 `libnsh.so` 的符号抽样（`target/evidence/nsh-m4/aar-inspect.txt`、`aar-heavy-components.txt`：QuickJS、wgpu/naga、taffy、brotli、html5ever、markdown、skrifa/font、resvg/tiny_skia）交叉核对。
> 完整组件表（604 个可达 package，含 13 个 NSH 自身 workspace crate）见同目录 [`nsh-aar-components.json`](nsh-aar-components.json)。本清单为人工核对后的摘要；自动化 `tools/license-audit.ps1` 无法解析二进制 AAR，因此本节由 `tools/license-audit.ps1` 追加到 `license-report.md` / `THIRD-PARTY-NOTICES.md` 并随 Android assets 分发。另：`nsh/ext/audiolink-nsh-bridge` 的独立 Cargo workspace 依赖已由 `tools/license-audit.ps1` 合并进主审计表（Rust 共 839 包，含 `nsh-core`/`nsh-updater` 及其传递依赖），不在本节重复列出。

## 1. NSH 本体与包装

| 组件 | 版本 | 许可 | 证据/来源 |
|---|---|---|---|
| Native Shell / NSH（含 `nsh-platform-android`、`nsh-core`、`nsh-engine`、`nsh-base`、`nsh-js`、`nsh-gpu`、`nsh-updater` 等 13 个 workspace crate） | 0.10.0 (`138a434`) | Apache-2.0 | 官方 tag `v0.10.0` 的 `Cargo.toml`（`license = "Apache-2.0"`）与 `LICENSE-APACHE`（Copyright 2026 Longbridge）；发行包 <https://github.com/longbridge/nsh/releases/download/v0.10.0/nsh-embed-android.zip> |
| nsh 嵌入运行时 Java 类（`com.longbridge.nsh.*`，250 个 class） | 0.10.0 | Apache-2.0 | 与 NSH 同源；`classes.jar` 位于 `nsh.aar` |

## 2. `libnsh.so` 内嵌运行时组件（按实际存在/符号核对）

下表的 crate 均在 `cargo metadata` 闭包中，并与 `libnsh.so` 带符号版本的符号/字符串证据对应（见 `docs/83-nsh-migration-m4.md` §5.1）：

| 组件 | 版本 | 许可（crate 声明） | 用途/符号证据 |
|---|---|---|---|
| QuickJS-JIT：`quickjs-jit` / `quickjs-jit-core` / `quickjs-jit-macro` / `quickjs-jit-sys` | 0.15.0 | MIT（crate）；内嵌 QuickJS C 源 `quickjs/LICENSE` 为 MIT | `js` feature；`libnsh.so` 含 `JS_CallInternal` 等 QuickJS 符号 |
| `quickjs-jit-stdlib` | 0.15.0 | Apache-2.0（crate 声明） | `js` feature；stdlib |
| `wgpu` / `wgpu-core` / `wgpu-hal` / `wgpu-types` / `wgpu-naga-bridge` | 30.0.2 | MIT OR Apache-2.0 | `shader` feature；`libnsh.so` 约 3,714 个 wgpu 符号 |
| `naga` / `naga-types` | 30.0.2 | MIT OR Apache-2.0 | shader 翻译层；约 3,400 个 naga 符号 |
| `taffy` | 0.16.0 | MIT | 布局引擎；约 430 个 taffy 符号 |
| `skrifa` / `read-fonts` | 0.44.0 / 0.41.0 | MIT OR Apache-2.0 | 字体解析/排版；约 3,097 个 skrifa/font 符号 |
| `resvg` / `usvg` / `tiny-skia` | 0.48.1 / 0.48.1 / 0.12.0 | Apache-2.0 OR MIT / Apache-2.0 OR MIT / BSD-3-Clause | `svg` feature；约 1,062 个 resvg/tiny_skia 符号 |
| `brotli` / `brotli-decompressor` | 9.1.3 / 6.4.0 | BSD-3-Clause AND MIT / BSD-3-Clause/MIT | `zlib` feature；约 712 个 brotli 符号 |
| `html5ever` / `markup5ever` | 0.27.0 / 0.12.1 | MIT OR Apache-2.0 | HTML 解析；约 218 个 html5ever 符号 |
| `syntect` | 5.3.0 | MIT | `highlight` feature；语法高亮 |
| `ropey` / `imara-diff` | 1.6.1 / 0.2.0 | MIT / Apache-2.0 | `editor` / `rich-editor` feature |
| `vte` | 0.15.0 | Apache-2.0 OR MIT | `term` feature |
| `zstd` / `zstd-sys` | 0.14.3 / 2.1.2+zstd.1.5.7 | BSD-3-Clause | `zlib` feature；Zstandard（`zstd-sys` 内嵌 zstd C 库，BSD-3-Clause） |
| `rustls` / `tokio` / `jni` / `serde_json` / `log` | 0.23.46 / 1.53.3 / 0.21.1 & 0.22.4 / 1.0.154 / 0.4.34 | Apache-2.0 OR ISC OR MIT / MIT / MIT/Apache-2.0 / MIT OR Apache-2.0 / MIT OR Apache-2.0 | 运行时基础库、WebSocket/updater、JNI 桥 |
| `ratex-parser` 等 RaTeX、`wuff`、`simd-json`、`hashbrown`、`unicode-ident` | 见 JSON | 见 JSON（含 `(MIT OR Apache-2.0) AND Unicode-3.0` 等混合表达式） | `math`/字体/JSON/集合/Unicode 数据 |

依赖闭包中许可证分布（按 `cargo metadata` 原始声明；604 个可达 package）：
`MIT OR Apache-2.0` 233、`MIT` 163、`Apache-2.0 OR MIT` 62、`Unicode-3.0` 22、`MIT/Apache-2.0` 14、`BSD-3-Clause` 13、`Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` 10、`Apache-2.0` 9（另有 NSH workspace 13 个 Apache-2.0）、`Apache-2.0/MIT` 9、`Unlicense OR MIT` 8、其余为 ISC/Zlib/BSD-2/CC0/BSL/0BSD/CDLA-Permissive-2.0 及少量混合表达式。
**判定说明**：`Apache-2.0 OR GPL-2.0-only` 等 `OR` 表达式按 `license.rs` 规则取宽松选项（Apache-2.0）为可接受；`(MIT OR Apache-2.0) AND Unicode-3.0`、`BSD-3-Clause AND MIT` 等混用/叠加表达式按工具规则进入 `notice` 并人工确认（两项均为宽松许可）；无 GPL/AGPL/SSPL 强 copyleft 依赖。`CDLA-Permissive-2.0` 进 `notice`（与 root 依赖 `webpki-root-certs` 同类）。

## 3. AAR 内非 Cargo 资产（同样实际打入）

| 组件 | 位置 | 许可 | 来源/文本 |
|---|---|---|---|
| KaTeX 字体（`KaTeX_*.ttf` zstd 打包 `katex.pack.zst`） | `nsh-base/fonts` | SIL Open Font License 1.1（OFL-1.1） | NSH 源码 `crates/nsh-base/fonts/katex.LICENSE.txt`（Copyright 2009-2010 Design Science, Inc. / 2014-2018 Khan Academy）。**OFL-1.1 不在白名单，按 `notice` 人工确认：允许嵌入分发，但字体不得单独出售且保留版权/许可声明。** |
| Emoji 名称数据（`emoji.tsv`） | `nsh-base/src/emoji_picker` | MIT（emojibase-data）+ Unicode License V3（CLDR） | NSH 源码 `crates/nsh-base/src/emoji_picker/emoji.LICENSE.txt`（Copyright 2017-2019 Miles Johnson；Unicode Copyright © 1991-2026 Unicode, Inc.） |

## 4. 来源与复现

- 官方源码：`https://github.com/longbridge/nsh` tag `v0.10.0`（tarball SHA-256 记录在 `target/evidence/nsh-m5/nsh-source-sha256.txt`，原始件不入库）。
- 复现命令（需 NSH 0.10.0 源码与 Rust >= 1.97）：
  ```powershell
  cargo +1.99.1 metadata --format-version 1 --locked `
    --manifest-path <nsh-src>/crates/nsh-platform-android/Cargo.toml `
    --filter-platform aarch64-linux-android > nsh-android-metadata.json
  ```
  以 `resolve.root` 为根遍历 `resolve.nodes[].deps` 得到 604 个可达 package，逐项取 `packages[]` 的 `name/version/license` 写入 `nsh-aar-components.json`。
- AAR 自身校验：`android/app/libs/README.md`（size 81,543,765 B，SHA-256 `9fc0b637…41af7`）；符号核对证据 `target/evidence/nsh-m4/aar-inspect.txt`、`aar-heavy-components.txt`。
- 相关但不在 AAR 内：Windows NSH 打包产物随附 `dxcompiler.dll` 及其 `dxcompiler.LICENSE-{LLVM,MIT,MS}.txt`（LLVM NCSA + Microsoft MIT；见 `nsh/.nsh/out/AudioLink/`），已在 Windows 分发产物中原样附带。
