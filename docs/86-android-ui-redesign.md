# 86 · Android NSH 界面重设计与旧 Compose UI 删除（2026-12-17）

> 日期：2026-12-17　|　状态：已完成本地实现与构建/headless/真机静态验证　|　范围：`nsh/AndroidApp.tsx`、`nsh/src/host.ts`、`nsh/src/design.ts`、`nsh/locales/app.yml`、`nsh/AndroidApp.test.tsx`、`nsh/README.md`、`android/`（`MainActivity`、`shell/`、`build.gradle.kts`、资源、JVM 测试）、`docs/manual/` 与导航文档；**未改 `core/` 协议/ALP/2、`desktop/`、Windows 功能与音频/Service/FFI/更新宿主逻辑**。
> 关联：设计基线 [`docs/79`](79-nsh-migration-m0.md) §6、Android 嵌入 [`docs/81`](81-nsh-migration-m2.md)、M5 收口 [`docs/84`](84-nsh-migration-m5.md)、低延迟热切换 [`docs/85`](85-low-latency-hot-apply.md)；证据目录 `target/evidence/android-ui-redesign/`（gitignored）。
> Owner 2026-12-17 要求：Android 打开 APP 无需下滑即可连接其他设备；删除旧 Compose 界面；严格按 `apple-design-skill` 开发。

## 0. 结论摘要

- **Android 首屏改为“连接优先”**：接收/发送页的第一段内容就是 `ConnectCard`（主机地址标签 + 输入框 + 连接按钮 + 已发现设备前 2 条/空态/刷新），其后紧接状态行（颜色圆点 + 文字）与唯一主操作按钮（开始/停止接收、开始推流/停止推流），全部位于滚动区最前、不依赖滚动；`SignalRibbon`、播放/遥测指标、已连接设备、引擎与“更多发现的设备”后置到下方滚动区。390×844（以及 360×780、真机 1240×2772 @560dpi ≈ 354×792dp）首屏无需滚动即可看到并操作完整连接入口与主操作。
- **NSH 成为 Android 唯一 UI**：删除 `android/.../ui/` 全部 39 个旧 Compose 文件、`ShellPreference.kt`、`ShellPreference` / `NSH_SHELL_DEFAULT` / `-PnshShellDefault`、`shell.useLegacy` 命令与全部经典界面切换文案；`MainActivity` 始终加载 `NshView`。删除 6 个旧 UI JVM 测试类与未使用 Compose/datastore 依赖后，`testDebugUnitTest` **29 类 / 248 项全过**；debug APK 明显缩小（arm64：78,172,334 → 63,227,257 B，-14,945,077 B / -19.1%；v7a：58,053,396 → 44,851,327 B，-13,202,069 B / -22.7%）。
- **保留 Android 宿主硬能力**：`AudioLinkService` 四类 FGS/通知、`AudioRecord`/`AudioTrack` 低延迟播放、MediaProjection 采集、UniFFI/JNA、更新检查与安装、`LowLatencyPreference` 热切换（最新“切换后自动重启音频引擎立即生效”文案保留）、权限/通知/设置存储均未删除；host **v1** 通道（`audiolink.v1.state` / `audiolink.v1.command`）保留，`shell.useLegacy` 已从命令表移除，`host.shell: "nsh"` 作为 v1 状态只读字段保留以免破坏现有协议形状（见 §2.3）。
- **验证**：`nsh check`、`nsh test`（38 tests：37 passed / 1 skipped，跳过的是既有真实 WASAPI 回环探针）、`build-android-bundle.ps1`、Android `testDebugUnitTest`（248/0/0/0）、`assembleDebug` 全通过；真机 `b82634a` 覆盖安装 debug APK（同 `applicationId`/签名，`adb install -r`，未清数据）后 `adb screencap` + `uiautomator dump` 验证接收/发送/设置三页首屏。
- **未验项**：浅色模式真机截图（设备当时为系统深色，未改系统主题）、真实连接/推流听感端到端、MediaProjection 授权、TalkBack/最大字号/横屏真机走查、release/R8 真机与 Android 8/9 返回键路径（详见 §6）。

## 1. apple-design-skill 评审与改进（Review → Design improvement mode）

### 1.1 上下文与诚实范围

- **平台/框架**：Android-only 产品壳（NSH 0.10.0 `NshView` 嵌入 `nsh/AndroidApp.tsx`，TSX + 原生视图组件，非 SwiftUI/UIKit）。按 `SKILL.md › Scope and limits`：Android-only app 适用该 skill 的**原则与基础**（accessibility、color、typography、layout、writing），Apple 平台专属约定不直接套用；本文按 `cross-platform.md › Vocabulary` 把 Apple 术语翻译到 Android/NSH：`Tab bar → BottomNavigationBar/TabWidget`、`Dynamic Type → 系统 fontScale`、`VoiceOver → TalkBack/Semantics`、`Safe area → window insets`、`System colors → nsh/theme.json 语义 token`。
- **产品类别/受众**：家庭/小型工作室局域网实时音频分发工具；Android 端是随身遥控器/收发端，打开后通常要立刻做两件事之一：连到已发现的主机开始接收，或把本机声音采集推给主机。用户单手竖屏、短时操作、可能弱网。
- **设计论点（thesis）**：**“打开就能连上的局域网音频遥控器”**。主屏唯一职责是“连上谁 + 现在是否在收发 + 一键开始/停止”；音频状态的可视化签名仍是 `SignalRibbon`（真实音频流动时才有波形，见 `SignalRibbon.tsx`），但退居次要滚动区；其余遥测/引擎/设备细节按需展开。
- **评审对象**：旧 `nsh/AndroidApp.tsx` 结构（接收页 `header → SignalRibbon(104) → 状态 → 错误/提示 → 主按钮 → 2×2 指标 → 引擎卡 → 已连接设备 → 发现设备 → 手动地址卡`；发送页同样把地址卡放在采集/推流/引擎/遥测/设备之后）、`nsh/theme.json`、`nsh/src/design.ts`、`nsh/locales/app.yml`、`android/MainActivity.kt` 与旧 Compose `ui/` 布局/设置页代码。局限：旧界面未留存 390×844 像素级截图，本文对旧界面“需滚动”的判断来自代码顺序与真机尺寸换算（旧接收页连接入口位于 104pt 声纹 + 指标 + 引擎 + 设备卡之后），不是从旧截图估计颜色。

### 1.2 Review：旧 Android 界面的问题（按 SKILL 五透镜顺序）

#### Critical（会导致核心任务不可达/需额外滚动）

1. **连接入口埋在主屏下半部，首屏看不到也点不到**（Owner 原话：“打开 APP 第一时间需要下滑才能连接其他设备，很不方便”）。
   - **What**：旧接收页在 `ConnectCard` 之前依次渲染 104pt `SignalRibbon`、状态行、错误/提示、48pt 主按钮、2×2 指标网格（每格约 76pt）、引擎卡（约 110pt）、已连接设备卡/空态（约 95pt）、发现设备，最后才是手动地址卡；390×844 首屏仅剩约 788pt（扣 56pt tab bar），连接入口起始位置已超过首屏；真机 354×792pt 更严重。发送页地址卡同样位于采集/推流/引擎/遥测/设备之后。
   - **Why**：`layout.md › Visual hierarchy`：“Order content by relative importance… place the most important items near the top and leading side of the window or display.”；`writing.md › Best practices`：“Consider each screen's purpose… put the most important information first.”；`design-principles.md › Purpose` / `Simplicity`：设计应直接服务首要任务，每个元素都要证明自己的位置。
   - **Fix（已落地）**：把 `ConnectCard` 提到 `first-screen-priority` 最前，主操作紧随其后；次要信息后置到 `secondary-content`（同一 `Scroll` 内、首屏之后），并把发现设备超过 2 条的部分放到“更多发现的设备”滚动区。首屏优先级区不受错误/遥测/已连接设备数量影响。

#### High（明显摩擦/平台习惯/可读性）

2. **底部导航只有“接收/发送”，设置是右上角按钮，导航层级不稳定**。
   - **Why**：`tab-bars.md › Best practices`：“Use a tab bar to support navigation, not to provide actions.” 且 tab bar 应在各 section 间保持可见、标签用单词；`settings.md › Best practices` 建议把不常改的设置集中，而不是与当前任务混在一起。旧实现把设置入口放在标题右侧、打开后隐藏 tab bar，返回还依赖 `BackHandler`，属于把导航做成了临时动作。
   - **Fix（已落地）**：底部三段 tab bar 固定显示“接收 / 发送 / 设置”（`role="tablist"` + `role="tab"` + `selected`，每项 56pt 高、底部 safe-area padding）；设置页保留 tab bar 可直接切换；Android 返回键在设置 tab 时回到“接收”，其他 tab 保持系统行为。
3. **深浅模式下“选中分段”几乎不可区分**。
   - **What**：旧采集源分段按钮选中态只用 `bg-accent` vs `bg-secondary`；`theme.json` 深色两者都是 `#2C2C2E`，浅色 `#E9E9EE` vs `#E5E5EA` 也极接近，实际上主要靠文字颜色区分。`color.md › Inclusive color` 要求不能只靠颜色区分状态；`buttons.md › Style` 要求一组同等重要选项用清晰样式而非混淆的尺寸/填充。
   - **Fix（已落地）**：改用 `ToggleGroup`/`Toggle`（NSH 自带按下状态与语义），选中项为 `border-primary bg-accent text-foreground font-semibold`，未选中为 `border-transparent bg-secondary text-muted-foreground`：**边框形状 + 背景 + 字重 + 文字颜色**四通道；边框对按钮底色的对比实算 3.66:1（浅 `#0071EC` on `#E5E5EA`）/ 3.04:1（深 `#0974DF` on `#2C2C2E`），达到 UI 组件 3:1 边界；文字对比见表 §1.3。
4. **文字输入框缺少可见的外部标签，且深色下 placeholder 对比不足**。
   - **Why**：`text-fields.md › Best practices`：“Show a hint in a text field… useful to include a separate label describing the field”；`accessibility.md › Vision` 要求文字对比达标。旧实现只有 placeholder，没有“主机地址”标签；默认 placeholder 颜色在深色卡片上很低。
   - **Fix（已落地）**：新增可见 `主机地址` 标签 + 短示例 placeholder `192.168.1.5` + `accessibilityLabel="主机地址"`；Input 增加 `placeholder:text-muted-foreground`，对比实测 `#AEAEB2` on `#1C1C1E` = 7.69:1（深）/ `#636366` on `#FFFFFF` = 5.99:1（浅）。真机截图初版发现该问题后修复并重截（见 §5.4）。

#### Medium（可优化/一致性与无障碍）

5. **标题副标题与状态行重复同一句“前台服务未启动”**（实现后在真机截图自查发现：标题下“前台服务未启动”与状态行重复）。
   - **Why**：`typography.md › Conveying hierarchy` 与 `Simplicity`：每个元素都要有独立信息；重复文案稀释状态行。
   - **Fix**：标题副标题改为设备身份 `name · idShort`（有则显示）或页面用途 `局域网音频接收`；服务/引擎/播放状态只由状态行（圆点 + 文字）承担。
6. **重复列表按钮的屏幕阅读器名称相同**（每个发现设备按钮都叫“连接”，TalkBack 无法分辨目标）。
   - **Why**：`accessibility.md › Vision` 要求为界面元素提供可区分标签；`buttons.md › Content` 要求按钮清晰表达目的。
   - **Fix**：发现设备按钮增加 `accessibilityLabel="连接 <主机名/地址>"`；既有 tab/role/selected/Canvas `role=image` 与双语文案保留并通过 headless 无障碍树断言。
7. **键盘弹起时点按钮可能先被“收起键盘”吞掉**（旧 `Scroll` 默认 `keyboardShouldPersistTaps="never"`）。
   - **Why**：`entering-data.md › Best practices` 支持动态校验与即时操作；`feedback.md › Best practices` 避免无响应感。
   - **Fix**：接收/发送/设置 `Scroll` 设 `keyboardShouldPersistTaps="handled"`，输入后可直接点“连接主机”或发现设备“连接”。
8. **设置页把低延迟开关做成没有语义的普通按钮**。
   - **Why**：`toggles.md › Best practices` 对两态设置要求明确状态与可访问状态；`settings.md › Best practices` 减少设置项、默认值优先。
   - **Fix**：低延迟卡保留最新热切换说明（“切换后自动重启音频引擎立即生效，当前发送/接收会短暂中断。”），按钮加 `selected={enabled}` + 开启时主色底/白字、关闭时次级底色/深字（双通道）；删除旧 Compose 设置页与旧“界面外壳/切换到经典界面”整块。

#### Craft notes

- **Point of view**：不是通用仪表盘，而是“连接优先 + 音频声纹签名”的局域网音频遥控器：打开第一眼就是主机地址/已发现设备，主操作按钮唯一使用主色填充，音频活跃时才出现绿色与声纹动效。
- **不走模板**：拒绝桌面 4 列指标照搬到窄屏；2×2 指标后置到滚动区；连接卡是产品专属的“地址 + 发现列表”一体卡；不堆无意义卡片/装饰、不做玻璃拟态（`materials.md › Liquid Glass`：Liquid Glass 是功能层材质，不得用于内容层；NSH Android 用实色语义 token）。
- **克制用色**：`branding.md › Best practices` 品牌/强调色只留给主操作与选中导航；`color.md › Best practices` 一色一义：`signal` 只表示真实音频流动/接收中，`danger` 只用于错误/失败，`warn` 留给降级/重连，`accentink` 只用于可选中的 tab 文字。
- **Removing one accessory**：删掉顶栏重复设置按钮、删掉标题副标题重复状态、删掉旧 Compose/外壳切换与旧 Compose 整套 UI；保留 `SignalRibbon` 但后置且缩到 72pt，不再抢首屏。
- **Motion**：没有新增动效；唯一持续动效仍是 `SignalRibbon`，它在 `reduceMotion()`、无流或静音时停止（`motion.md › Best practices`：让动效可选、目的明确、不阻挡操作）。
- **Self-critique / 改动记录**：初版实现后有 3 个自检修正：① `secondaryButton` 漏掉 `items-center justify-center` 导致设置页“检查更新”文字左对齐（真机截图发现，已修复）；② 深色 placeholder 默认色对比不足（真机截图发现，已修复）；③ 接收页标题副标题与状态行重复（真机截图发现，已修复）。这三个都说明“只靠 headless 布局断言不够，真机静态截图仍必要”。

### 1.3 设计 token、字号与对比度（实算）

**语义色（`nsh/theme.json` 未新增颜色；沿用并实算）：**

| 角色 | Token | 浅色 hex | 深色 hex | 对比（WCAG 2.x，`node nsh/tools/contrast.mjs` 实算） |
|---|---|---|---|---|
| 页面/根背景 | `background` (canvas) | `#F2F2F7` | `#000000` | ink on canvas 18.82:1 / 21.00:1 |
| 卡片/列表表面 | `card` (surface) | `#FFFFFF` | `#1C1C1E` | ink on card 21.00:1 / 17.01:1；ink2 on card 5.99:1 / 7.69:1 |
| 主要文字/图标 | `foreground` (ink) | `#000000` | `#FFFFFF` | 见上 |
| 次要文字/标签/空态 | `muted-foreground` (ink2) | `#636366` | `#AEAEB2` | on canvas 5.37:1 / 9.50:1；on card 5.99:1 / 7.69:1；on 次级控件底 `#E5E5EA`/`#2C2C2E` **4.77:1 / 6.30:1（补充实算）** |
| 唯一主操作/选中边框 | `primary` | `#0071EC` | `#0974DF` | primary-foreground on primary 4.59:1 / 4.59:1；边框 on secondary **3.66:1 / 3.04:1（补充实算，UI 边界 ≥3:1）** |
| 主操作文字 | `primary-foreground` | `#FFFFFF` | `#FFFFFF` | 4.59:1 / 4.59:1 |
| 选中/次级填充 | `secondary` / `accent` | `#E5E5EA` / `#E9E9EE` | `#2C2C2E` / `#2C2C2E` | 文字按 foreground/muted-foreground 实算；选中态另加 primary 边框与字重 |
| 可选中 tab 文字 | `accentink` | `#0062CE` | `#3F9EFF` | on canvas 5.17:1 / 7.55:1；on card 5.77:1 / 6.11:1 |
| 实时音频/接收中状态 | `signal` | `#1B7F37` | `#4CD964` | on canvas 4.55:1 / 11.42:1；on card 5.08:1 / 9.25:1 |
| 警告/降级 | `warn` | `#9A5B00` | `#FFD60A` | on canvas 4.86:1 / 14.88:1；on card 5.43:1 / 12.05:1 |
| 错误/断开 | `danger` | `#C62F2A` | `#FF6961` | on canvas 4.90:1 / 7.45:1；on card 5.47:1 / 6.03:1 |
| 分隔线/输入框边 | `border` / `input` | `#D1D1D6` | `#38383A` / `#48484A` | 装饰/边界，不承载文字信息 |

> 说明：`nsh/tools/contrast.mjs` 的原始输出在 `target/evidence/android-ui-redesign/contrast.txt`；表中“补充实算”两行用同一 WCAG 公式对 `secondary` 底与 `primary` 边框计算，已写入本节，未改共享 `theme.json` 以免牵动 Windows 基线。深色 `accent` 与 `secondary` 同 hex，因此选中分段不靠背景色单独表意，必须叠加 `border-primary` + 字重/文字色。

**字号阶梯（`nsh/src/design.ts`，移动端沿用 iOS Large 17pt 基准；Android 由 NSH 文本跟随系统字体缩放，未禁用 `allowFontScaling`）：**

| Role | Mobile（pt/行高/字重） | 用途 |
|---|---|---|
| `largeTitle` | 34 / 41 / 700 | 主屏标题（接收/发送/设置） |
| `title2` | 22 / 28 / 700 | 2×2 指标数值 |
| `title3` | 20 / 25 / 600 | 分区标题（连接其他设备、发现的设备外层、发送源、播放状态、遥测、引擎、关于等） |
| `headline` | 17 / 22 / 600 | 唯一主操作按钮 |
| `body` | 17 / 22 / 400 | 状态行、设备名、字段标签 |
| `callout` | 16 / 21 / 400 | 副标题、次级按钮、错误详情 |
| `subhead`（新增） | 15 / 20 / 400 | 次级说明/入口行（补齐 HIG 阶梯） |
| `footnote` | 13 / 18 / 400 | 设备地址、提示、元数据（≥11pt 最小字号） |
| `caption` | 12 / 16 / 400 | 保留用途（保留原 token） |

**间距/触控/形状：** 页面左右 `px-5` = 20pt（`tokens.md › Spacing…` 建议 16–20）；块间距 16–20pt；卡片内边距 12–16pt；卡片圆角 14pt / 控件圆角 10pt（沿用 `theme.json`）；所有主要按钮与输入框高 **48pt**（HIG 默认 44×44pt，`accessibility.md › Mobility` / `buttons.md › Best practices`，NSH/Material 常见 48dp），tab 项高 **56pt**，横向 padding ≥16pt，按钮间距 8pt，控件不重叠。

**布局线框（390×844，接收页；发送页同骨架，以发送源卡替代/追加在连接与主操作之后）：**

```text
┌──────────────────────────────────────────────┐  safe-area-top
│ 接收                                         │  LargeTitle 34/41
│ PJZ110 · ABCD1234  /  局域网音频接收          │  Callout 16/21 muted
│                                              │
│ 连接其他设备                                  │  Title3 20/25
│ ┌──────────────────────────────────────────┐ │  card radius 14
│ │ 主机地址                                  │ │  Footnote 13 muted semibold
│ │ [ 192.168.1.5            ] [ 连接主机 ]   │ │  Input 48 + Button 48（次级）
│ │ ────────────────────────────────────────  │ │  hairline
│ │ 发现的设备                        [ 刷新 ] │ │  Body 17 + Button 48
│ │ 选择一台主机连接                           │ │  Footnote 13 muted
│ │ ────────────────────────────────────────  │ │
│ │ 书房电脑                         [ 连接 ] │ │  HostRow: Body+Footnote / 48 按钮
│ │ 192.168.3.10:58290                        │ │  （最多 2 条；更多进滚动区）
│ └──────────────────────────────────────────┘ │
│ ● 正在监听 · 等待主机连接                     │  Body 17（圆点+文字双通道）
│ [             开始接收（唯一主色）          ] │  Headline 17 / 48pt
│                                              │
│ ═══════════ 以下进入 Scroll 次要区 ═══════════ │  （首屏 844pt 内可见主操作；以下滚动）
│ [错误/提示卡（仅有真实错误/notice 时）]        │
│ ~~~~ SignalRibbon 72pt（真实音频流动时才动）~~ │
│ 播放状态 / 2×2 指标 / 低延迟·播放环·队列行     │
│ 已连接设备（静音/断开 48pt）                   │
│ 引擎（节点/监听地址/指纹）                     │
│ 更多发现的设备（>2 条时）                      │
└──────────────────────────────────────────────┘
[  接收（选中 accentink） │ 发送 │ 设置  ]       │  tab bar 56pt + safe-area-bottom
```

真机 354×792pt（1240×2772 @560dpi）uiautomator 证据：`first-screen-priority` 底边 y=1858px（531pt），tab bar 顶边 y=2573px（735pt），首屏富余约 204pt；`host-address-input` 高 168px（48pt），`connect-host-button` 168px（48pt），`receive-primary-action` 168px（48pt），发现的主机行/连接按钮完整可见（证据 `device-first-screen-uiautomator.xml`）。

### 1.4 设计改进模式自问：是否换成别的产品也成立？

- 换成普通工具也会做“大标题 + 卡片 + 底部 tab”，但这里的具体决定来自 AudioLink 本身：连接卡把“手动 IP:端口”和“局域网发现主机”放在同一张卡（同一项任务的两个入口，`entering-data.md › Best practices` 优先选择/系统发现，不能发现时仍可手输）；主操作是“开始接收/停止接收”与“开始推流/停止推流”而非通用“保存”；`signal` 绿与 `SignalRibbon` 只在真实音频流动时出现；接收/发送页共享同一连接卡结构，因为两端都需要先选主机；设置页只保留低延迟（热切换）、更新、关于，删除了旧界面里与诊断/外观/许可等历史项及旧 Compose 入口。
- 取舍：Owner 要求“连接入口首屏可见”与 HIG “重要控件偏中下部易单手触达”存在张力（`designing-for-ios.md › Best practices` 提到单手可达中下部）。决策：**连接卡与主操作都放在 390×844 首屏上半部/中部，而不是屏幕最底**；底部 tab 保持可见；用户在 354×792 上无需滚动，主操作按钮位于约 y≈483–531pt（仍在拇指可及的下半区附近）。`layout.md › Visual hierarchy` 的“最重要内容靠上”优先于“控件尽量靠下”的通用建议。

## 2. 实现落点

### 2.1 NSH 界面（`nsh/`）

| 文件 | 变更 |
|---|---|
| `nsh/AndroidApp.tsx` | 重写为连接优先的三 tab（接收/发送/设置）结构：`ConnectCard`（主机地址标签+48pt 输入+连接按钮+发现设备前 2 条/刷新/真实空态/错误态）、`HostRow`、`MoreDiscoveredList`、`StatusRow`（圆点+文字）、唯一主操作按钮、`ToggleGroup`/`Toggle` 采集源分段、设置页（低延迟热切换按钮+更新卡+关于卡）。主操作/错误/通知/遥测/设备/引擎全部沿用 host v1 命令与真实快照；删除 `screen` 二态页面与旧 `AddressCard`/`DiscoveredList` 拆分，删除 `shellUseLegacy`。 |
| `nsh/src/host.ts` | `Commands` 移除 `shellUseLegacy`；类型/协议保持 v1 不变（`host.shell` 字段保留）。 |
| `nsh/src/design.ts` | 新增 `subhead` 字号角色（desktop 11/14、mobile 15/20），补充移动端字号来源注释；`isWideWidth` 与既有 token 不变。 |
| `nsh/locales/app.yml` | 新增 `m.connect_title`（连接其他设备/Connect another device）、`m.address_label`、`m.discovered_more_title`、`m.receive_subtitle`、`m.settings_subtitle`、`m.sender_gate_{connect,capture,stopping,engine}`；`m.addr_placeholder` 改为短示例 `192.168.1.5`；`m.bridge_protocol_value` 只显示 `v%{api}`；**删除** `m.shell_title`、`m.shell_hint`、`m.use_legacy`、`m.back`、`m.manual_title`；低延迟最新文案 `m.low_latency_setting_hint` 原样保留。 |
| `nsh/AndroidApp.test.tsx` | 更新既有 5 项为三 tab + 无旧切换断言；新增首屏 390×844 布局断言（输入框/连接按钮/发现设备行与按钮/状态/主操作全部 `layout()` 在视口内、`clipped=false`、高≥44/48pt、不越过 tab bar 顶边，且发现设备可直接按压触发 `sender.connect`）、发送页首屏布局+交互、360×780 紧凑屏发送页（含已选系统内录提示）、touch target/无障碍树（Input label=“主机地址”、tablist 3 项、selected=接收）、深色/浅色系统方案 token 切换（`#0071ecff` ↔ `#0974dfff`）、旧 shell 文案/命令不出现。 |
| `nsh/theme.json` | 未改（沿用既有语义色与 14/10px 圆角；选中分段用 `border-primary` + 字重补足深色双 token 同值问题）。 |

### 2.2 删除的旧 Android Compose UI 与回退入口

| 项 | 处理 |
|---|---|
| `android/app/src/main/kotlin/com/gotkicry/audiolink/ui/` | **整目录删除（39 个文件）**：`screens/`（AudioLinkRoot、ConsoleScreen、DeviceDeck、DiagnosticsDeck、DiscoveredHosts、HostAddressCard、LicensesScreen、PowerWhitelistDeck、ReceiverDeck、ReceiverEntryCard、SenderDeck、SettingsScreen、UpdateScreen）、`components/`、`theme/`、`i18n/UiStrings.kt` 等、`host/LocalAddresses.kt`。删除前核对：`LocalAddresses` 仅被旧 `HostAddressCard` 与自身测试引用，无宿主/Service 依赖；`UiStrings` 仅旧 UI 使用；`NoticesLoader` 属 `compliance/` 保留。 |
| `android/.../shell/ShellPreference.kt` | 删除（`audiolink_shell` SharedPreferences / `nsh_shell_enabled` 不再读写）。 |
| 旧 UI 测试 | 删除 `app/src/test/kotlin/.../ui/` 下 6 个测试类（`LocalAddressesTest`、`CaptureNoteTextTest`、`DiagnosticsTextTest`、`PeerGainTextTest`、`SenderFeedbackTextTest`、`SendGateTextTest`）。 |
| `MainActivity.kt` | 始终 `startNshShell()`（`NshView` + `NshHostBridge` + `loadAssetBundle("nsh")`）；删除 `ShellPreference.isNshEnabled` 分支、Compose `setContent(AudioLinkRoot)`、`recreate()`、主题偏好/Compose 权限 launcher 分支；保留 Activity 级通知/录音权限 launcher、`enableEdgeToEdge` 透明系统栏、`onConfigurationChanged` 重算系统栏、`onNewIntent` 通知跳转、返回键与 destroy 清理。bundle 加载失败时只 `Log.e`，不再写盘/回退/重建。 |
| `NshHostBridge.kt` | 删除 `CMD_SHELL_USE_LEGACY` 处理、`afterCommand`/`recreate` 投递与 `Handler`/`Looper`；保留全部 service/sender/capture/peer/settings/update/discovery 命令、线程/权限/MediaProjection 顺序与遥测缓存；`StateInputs(shell="nsh")` 保留。 |
| `NshHostProtocol.kt` | 删除 `CMD_SHELL_USE_LEGACY` 常量与 `parseCommand` 分支；其余 v1 消息/信封/状态字段不变。 |
| `android/app/build.gradle.kts` / `android/build.gradle.kts` | 删除 Kotlin Compose 编译器插件、`buildFeatures.compose`、`BuildConfig.NSH_SHELL_DEFAULT` / `nshShellDefault` 属性；移除 Compose BOM、`ui`、`ui-tooling`、`ui-tooling-preview`、`material3`、`activity-compose`、`lifecycle-runtime-compose`、`datastore-preferences`（`PowerWhitelistProbe` 注释已注明全仓未使用）；保留 `androidx.activity:activity:1.13.0`（`ComponentActivity`/`enableEdgeToEdge`/`registerForActivityResult`）、`lifecycle-service`、`kotlinx-coroutines-android`、`kotlinx-serialization-json`、`jna@aar`、`nsh.aar`。 |
| `res/values/strings.xml`、`themes.xml` | 删除旧 Compose 专用 `empty_searching`/`empty_none_found`/`bt_latency_warning`/`action_mute`；保留 `app_name`、通知 channel/文案、`action_stop`；更新主题注释（不再引用 Compose Material3/`ui/theme`）。 |
| `AndroidManifest.xml` | 功能条目不变（四类 FGS 权限、MediaProjection 中转 Activity、FileProvider、back callback、`adjustResize` 等）；仅补注/保持现状。 |
| `NshHostProtocolTest.kt` | 新增断言 `shell.useLegacy` 返回 `E_UNKNOWN_CMD`；其余 v1 兼容/无 null 测试保留。 |
| 注释同步 | `LowLatencyPreference.kt` 去掉对已删除 `ThemePreference` 的引用；`SenderUiState.kt` 去掉对 `UiStrings` 的引用；`PowerWhitelistProbe.kt` 更新“datastore 已移除”事实。 |

### 2.3 为什么保留 `host.shell: "nsh"` 字段而不改 `API_VERSION`

任务要求保留 host **v1** 通道。`host.shell` 是 v1 状态快照的既有只读字段（`NshHostBridge` 始终写 `"nsh"`），不是切换开关；删除它会改变 v1 状态形状，按 `docs/81` 纪律需要把 `API_VERSION` 升到 2，与“保留 host v1 通道”冲突。因此本次删除的是**切换命令** `shell.useLegacy`、**回退偏好** `ShellPreference` / `NSH_SHELL_DEFAULT` / `-PnshShellDefault` 与**界面切换入口/文案**；`host.shell` 保留为 v1 兼容字段，UI 设置页只在“关于”显示 `v1` 协议版本，不再显示/切换 shell 名称。JVM 测试仍断言 `host.shell == "nsh"`，headless 测试断言旧 switch 文案/命令不存在。

## 3. 首屏“无需滚动”的保证机制与测试

1. **结构保证**：接收/发送页都把 `<View testID="first-screen-priority">` 放在 `Scroll` 内容最前，包含 `header` 之后的第一屏内容；`ConnectCard` + 状态行 + 主操作（发送页再加 48pt 发送源分段/状态）总高度在 354–390dp 宽手机上约 397–590dp；`secondary-content` 中的错误/声纹/指标/设备/引擎/更多发现设备永远排在优先区之后，不会把连接入口挤下去。
2. **发现设备上限**：优先区只呈现前 2 条已发现主机（可直接连接/点击），第 3 条起进入滚动区“更多发现的设备”，避免长列表把主操作顶出首屏；0 条时显示真实空态/扫描中/扫描失败（`text-danger`）。
3. **布局断言**：`AndroidApp.test.tsx` 使用 NSH headless `app.layout(selector)` 在 390×844（及 360×780）验证：
   - `id:host-address-input`、`id:connect-host-button`、`id:discovered-host-HOST0001`、`id:discover-connect-HOST0001`、`id:receive-primary-action` / `id:send-primary-action` 均 `hidden=false`、`clipped=false`、`y>=0`、`bottom <= tabBar.y`；
   - 按钮/输入高度 ≥44pt（主操作 ≥48pt），宽度 ≥44pt；
   - `host-address-input`、`connect-host-button` 的 `y` 小于主操作 `y`（连接入口在首屏优先区，不是后置列表下方）；
   - 不调用任何 `app.scroll` 即 `press("id:discover-connect-HOST0001")` 触发 `sender.connect`，发送页不滚动完成选源+输入+连接+开始推流；
   - 无障碍树 `tablist` 3 个 tab 且当前选中“接收”，输入框可访问名称为“主机地址”。
4. **真机静态证据**（`target/evidence/android-ui-redesign/`）：`device-first-screen.png`（接收，系统深色，发现主机可见、主操作可见、底部 tab 可见）、`device-send.png`（发送首屏，连接/未连接状态/开始推流/发送源三段/状态均在首屏）、`device-settings.png`（设置页低延迟/更新/关于与 tab bar）、对应 `*-uiautomator.xml`（含控件 bounds，证明物理像素尺寸与坐标）。`adb install -r` 仅覆盖 debug 包且 `firstInstallTime` 不变（未清数据）。

## 4. 本地构建与验证记录

> 以下为本机 2026-12-17 实测；原始日志/JSON/截图在 `target/evidence/android-ui-redesign/`（gitignored）。

### 4.1 NSH 与 Android 门禁

| 命令 | 结果 | 证据 |
|---|---|---|
| `pwsh nsh/tools/nsh.ps1 check` | 通过（`Checked audiolink-nsh-bridge`，2 条既有依赖弃用警告） | `nsh-check-desktop.log`、`nsh-android-check.log` |
| `pwsh nsh/tools/build-android-bundle.ps1` | 通过；生成 `assets/nsh/{app.json,bundle.js,bundle.js.map,bundle.nshc,capabilities.json}`（`bundle.nshc` 124,859 B / `bundle.js` 90,770 B） | `build-android-bundle.log` |
| `pwsh nsh/tools/nsh.ps1 test` | **38 tests：37 passed / 0 failed / 1 skipped**（`loopback_real_wasapi` 既有 ignored；既有 32 项测试保留） | `nsh-test.log` |
| `pwsh tools/gradlew.ps1 -JavaHome C:\Users\liuzh\scoop\apps\corretto17-jdk\current testDebugUnitTest`（另以 `-PskipRust=true` 跑过一次同样通过；最终产物用不带 skip 的命令重建校验） | **BUILD SUCCESSFUL**；Gradle XML 汇总 **29 个测试类 / 248 tests / 0 failures / 0 errors / 0 skipped**（删除 6 个旧 UI 测试类后；`shell/NshHostProtocolTest` 含 `shell.useLegacy` 拒绝用例） | `android-test.log`、`android-summary.json` |
| `pwsh tools/gradlew.ps1 -JavaHome C:\Users\liuzh\scoop\apps\corretto17-jdk\current assembleDebug`（含 `buildRustCore` 增量，两 ABI `Finished release in <1s`） | **BUILD SUCCESSFUL**；debug APK 生成 | `android-assemble.log`、`apk-final.json` |
| 真机静态验证（设备 `b82634a`，Android 16 / API 36，1240×2772 @560dpi ≈ 354×792dp） | `adb install -r` Success（同包名/签名，未清数据）；接收/发送/设置三页截图与 uiautomator dump 获取；系统深色下 placeholder/卡片/主操作/发现主机/发送源/设置均可见 | `adb-install.log`、`adb-start.log`、`device-*.png`、`device-*-uiautomator.xml` |
| 对比度 | `node nsh/tools/contrast.mjs` 全部通过/输出已知比值；补充实算 muted-on-secondary 与 primary 边框见 §1.3 | `contrast.txt` |

未跑但说明：
- **未跑 Windows `package-windows.ps1`**：本次未改 Windows 打包/安装器/更新器；共享 `nsh/locales/app.yml` 新增的 `m.*` 键只被 Android 使用，Windows `App.tsx` 使用 `app.*`/`settings.*`，`nsh check`/`test` 与既有打包测试已覆盖共享文件编译与 App.test.tsx；按要求 Windows 只跑 `nsh check/test`（未重复全量打包）。
- **未跑根 Rust 门禁/cargo nextest/desktop build**：本次零改动 `core/`、`desktop/`、根 `Cargo.toml`；`nsh check/test` 已覆盖 NSH Rust bridge 编译/测试；仍如实列为未跑项，不宣称根门禁全绿。

### 4.2 本地构建产物（不提交、未 push/PR/Release）

| 产物 | 大小（字节） | 变化 vs 本分支改前 | SHA-256 |
|---|---:|---:|---|
| `android/app/build/outputs/apk/debug/app-arm64-v8a-debug.apk` | **63,227,257** | 78,172,334 → -14,945,077（-19.1%） | `779D5C27D30D4938F996083E27E85C9CD0A1FFCE6076070E194365852595BE1F` |
| `android/app/build/outputs/apk/debug/app-armeabi-v7a-debug.apk` | **44,851,327** | 58,053,396 → -13,202,069（-22.7%） | `B74E0923B518AE63D78C341CC50DED6021A0FDAEAE381654F2EA9F9A256F9455` |

> 注：上表为最终一次 `assembleDebug` 的产物（最终 `nsh/AndroidApp.tsx` 改动后重新执行 `build-android-bundle.ps1` + `testDebugUnitTest` + `assembleDebug`）；如果后续再改 `nsh/AndroidApp.tsx` 需重跑 `build-android-bundle.ps1` + `assembleDebug` 并更新哈希。

### 4.3 代码与文案清理核对

- 全仓（除历史文档/证据/旧 bundle 构建前文本）检索 `com.gotkicry.audiolink.ui`、`ShellPreference`、`NSH_SHELL_DEFAULT`、`nshShellDefault`、`shell.useLegacy`、`m.shell_title`、`m.shell_hint`、`m.use_legacy`：主代码/测试/`nsh/src`/locales 无残留引用；仅在 `docs/81`/`docs/84`/`docs/85` 历史事实处保留并追加 2026-12-17 更新说明，以及 `NshHostProtocolTest` 的“拒绝 `shell.useLegacy`”断言/`AndroidApp.test.tsx` 的“不包含旧文案”断言中作为反例出现。
- `MainActivity` 无 `androidx.compose.*`/`ShellPreference`/`AudioLinkRoot` 引用；`AndroidManifest` 仍声明 `enableOnBackInvokedCallback`/`adjustResize`/四类 FGS 权限与 `MediaProjectionRequestActivity`/`FileProvider`。

## 5. 未验 / 注意点

- **浅色模式真机截图未取**：验证时设备为系统深色；未修改系统主题。浅色 token 已由 `theme.json` + `contrast.mjs`（ink2 5.99/5.37 等）+ headless `setColorScheme` 测试覆盖，但未做真机浅色像素走查。
- **真机交互仅静态/点击切 tab**：`adb screencap`/`uiautomator dump` 与点击 tab 验证首屏布局；未在真机上执行“开始接收/停止接收、连接主机、开始推流/停止推流、麦克风/MediaProjection 授权、低延迟热切换”的完整端到端（这些链路由既有 JVM/headless 测试 + 上一轮 `docs/81`/`docs/85` 证据覆盖，代码未改 Service/host 逻辑）；未连接真实 PC 验证音频听感。
- **TalkBack / 最大字号 / 横屏 / 大字体真机**：headless 断言了无障碍角色/标签与 360×780 默认字号布局；未手工走 TalkBack 朗读、系统 2× 字号/显示大小、横屏与分屏。大字号下首屏可能需要滚动（HIG 允许通过滚动容纳放大的文字），但未实测；未改固定按钮高度 48pt，如后续需要可改 `min-h-12`。
- **Android 8/9 返回键与预测返回**：仅保持现有 `onBackPressed`/`NshView.handleBack()` 与 `BackHandler` 逻辑；未在 Android 8/9 真机验证。
- **release/R8**：只构建 debug；删除 Compose/datastore 后未跑 `assembleRelease`/minify/真机启动（R8 keep JNA/UniFFI 规则未改，`nsh.aar` AAR 自带 keep 规则仍在）。
- **旧 Compose 删除的行为边界**：旧 Compose 界面里独有的诊断面板/省电白名单引导/许可页/经典更新页不再存在于 UI；NSH 版本保留低延迟、更新检查/下载/安装、设备列表/静音/断开/增益命令、发现、错误/真实空态，但旧 Compose 的“诊断/许可/省电白名单”入口已随旧 UI 删除；如需在 NSH 中补回诊断/许可应另立任务（本次按 Owner“旧界面不需要，可以把之前的界面删掉”执行）。
- **`host.shell` 字段**：保留为 v1 只读字段（值为 `"nsh"`），不是切换入口；删除命令/偏好/开关，详见 §2.3。若未来要移除字段，须按 `docs/81` 纪律升 `API_VERSION=2` 并同步双端与测试。
- **真机系统栏/edge-to-edge**：截图深色下状态栏/导航栏透明正常；未在浅色和多厂商 ROM 上验证系统栏图标对比。

## 6. 复现命令

```powershell
# 仓库根
pwsh nsh/tools/nsh.ps1 check
pwsh nsh/tools/nsh.ps1 test
pwsh nsh/tools/build-android-bundle.ps1

$env:GRADLE_USER_HOME = 'C:\_Project\AudioLink\.gradle-home'
pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' testDebugUnitTest -PskipRust=true
pwsh tools/gradlew.ps1 -JavaHome 'C:\Users\liuzh\scoop\apps\corretto17-jdk\current' assembleDebug

# 真机静态验证（同包名/签名 debug 覆盖安装，不清数据）
adb install -r android\app\build\outputs\apk\debug\app-arm64-v8a-debug.apk
adb shell am start -n com.gotkicry.audiolink/.MainActivity
adb exec-out screencap -p > target\evidence\android-ui-redesign\device-first-screen.png
adb exec-out uiautomator dump /dev/tty > target\evidence\android-ui-redesign\device-first-screen-uiautomator.xml
```
