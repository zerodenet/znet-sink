# Zero Android 移动端 UI v2 实现与交付说明（Phase 1）

本文档记录 `feat/mobile-ui-v2` 分支 **Phase 1（GPT-6.2 High 全面审计 `PASS`）** 已实现并完成验证的 Zero Android 移动端 UI v2 架构、五主题与原生系统栏融合、设置子页重构、远程订阅代理拉取全栈实现、构建与测试证据，以及明确延后至 Phase 2 的上游内核与 Android 原生 `VpnService` 能力边界。

## 1. 架构方案（方案 A：单栈复用，无第二套 UI 库）

- **技术栈与代码布局**：
  - 界面层沿用仓库现有的 **Tauri 2 + Svelte 5（Runes）+ TypeScript + Tailwind CSS 4** 架构，与桌面端共用同一套 Rust 配置、订阅、规则存储与核心服务。
  - 移动端 UI v2 视图与底部面板收口在 `src/lib/components/mobile-v2/`（覆盖壳层、新手引导、首页、节点、规则、连接、配置、设置与共享组件），统一挂载入口为 `src/routes/+page.svelte` 下的 `MobileAppShell.svelte`。
  - 移动端状态、主题与导航逻辑收口在 `src/lib/features/mobile-v2/`（`state.svelte.ts`、`theme.svelte.ts`、`navigation.svelte.ts`、`onboarding.svelte.ts`、`helpers.ts`、`demo-data.ts`）。
- **共享原语与设计令牌**：
  - 统一复用 `$lib/components/ui/` 原语与 `AppSegmentedControl`：`Card`（`variant="mobile"`）、`Switch`（`size="ios"`）、`Sheet`（基于 `bits-ui` `Dialog`）、`Select`（`bits-ui` `Select`）、`Progress`、`Input`、`Textarea`。
  - 五套移动端主题令牌统一定义在 `src/app.css` 的 `--m-*` 语义变量表与自定义变体（`m-dark:`、`m-orange:`、`m-pink:`、`m-lavender:`）中，零 Tailwind `dark:` 工具类混用。
  - 图标统一使用 `@lucide/svelte`（`strokeWidth={1.75}`；底部栏「节点」拓扑图标由 `shared/NodesNetIcon.svelte` 独立封装）。
  - 字体全部本地打包，不走公网加载：`Inter Variable`（`@fontsource-variable/inter`）用于正文，数字与速率使用 `Geist Variable`（`@fontsource-variable/geist`，`OFL-1.1`）配合 `tabular-nums`（`font-num tnum`）。
- **渲染约束与生产包隔离（静态审计全绿）**：
  - `src/lib/components/mobile-v2/**/*.svelte` 中 **`0` 个 `<style>` 块**、**`0` 处 `backdrop-filter` / `backdrop-blur`**、**`0` 处 Tailwind `dark:` 工具类**、**`0` 处组件内 `demoMode` 分支**、**`0` 处裸 `<input>` / `<textarea>` / `<select>`**。
  - 演示数据仅在 store 层通过 `import.meta.env.DEV` 隔离，正式生产构建 `build/` 中 **0 字节**开发演示数据残留。

## 2. Phase 1 已交付客户端与 UI 里程碑

### 2.1 五主题系统与 Android 原生系统栏同步

- **五套主题 + 跟随系统（`light` / `dark` / `orange` / `pink` / `lavender` + `跟随系统`，含浅色、深色、暖橙、樱粉、雾紫）**：
  - 通过 `<html>` 上的 `data-mobile-theme` 属性严格隔离在移动端视口/平台（与 `src/lib/features/mobile/platform.svelte.ts` 对齐：`max-width: 640px` 或移动端/iPadOS 平台），宽屏桌面端不受影响。
  - `src/app.html` `<head>` 内置防闪烁（anti-flash）初始化脚本，首帧即应用已保存主题。
  - 独立子页 `ThemeSettingsView.svelte` 提供「跟随系统」`Switch`、2+3 对称 5 主题可视化缩略预览卡网格、实时效果预览卡片与 `180ms` View Transition 平滑切换（遵循 `prefers-reduced-motion`）。
  - `PowerOrb.svelte` 针对 5 套主题独立校准四态配色与光效层次，全程纯 CSS 渐变零模糊滤镜。
- **Android 原生状态栏与导航栏深度融合（API 24–36）**：
  - `NativeSystemIntegration.kt` + `MainActivity.kt` 采用双层 `LayerDrawable` 窗口背景（Layer 0 状态栏底色 + Layer 1 按实时 `bars.bottom` inset 动态调整高度的 `Gravity.BOTTOM` 导航栏底色），在 API 24–36 均准确生效；API < 35 同步写入 `window.statusBarColor` / `window.navigationBarColor`，API 28+ 设置 `window.navigationBarDividerColor = Color.TRANSPARENT` 消除导航栏灰线割裂。
  - `SharedPreferences` 持久化状态栏与导航栏配色，冷启动首帧即恢复上次外观。
  - **API 24–25 浅色主题对比度保护**：`NativeSystemIntegration.resolveEffectiveNavBarColor` 在 API < 26（系统无法将导航键切换为深色）且处于浅色主题时，自动保留深色导航栏底色（`#151518`），同时状态栏继续使用主题色。
  - 接入真实 `Configuration.uiMode` 系统夜间模式探测与 `mobile:system-theme-change` 事件推送。

### 2.2 Option A 贴底导航栏与 `oil-ui` 视觉打磨

- **全宽贴底导航栏（`FloatingBottomNav.svelte` + `MobileAppShell.svelte`）**：
  - 移除浮动胶囊与 92px 底部渐变遮罩，升级为全宽 `56px` `bg-m-card` 贴底导航栏（顶部 `0.5px` `border-m-line` 细线、`size={22}` 图标、激活 `text-m-blue` / 非激活 `text-m-sub`、`font-medium` 防 CJK 标签宽度抖动）。
  - 根标签页（`showBottomNav === true`）自动将 Android 原生导航栏同步为卡片色（浅色/暖橙/樱粉/雾紫 `#FFFFFF`，深色 `#151518`），与贴底栏无缝融合；进入子页面后自动回切为页面底色（`--m-bg`）。
  - 4 个主标签页（`HomeView`、`NodesView`、`ConnectionsView`、`SettingsView`）底部留白从 `112px` 收敛为 `pb-6`，净回收 `+36px` 垂直内容可视空间；Toast 定位按根标签页/子页自动避让。
- **顶栏排版与启动图标**：
  - 「设置」「节点」「连接」三页顶栏标题统一收敛至 `22px / 28px`（`font-semibold`），副标题 `13px / 18px`；`NodesView` 右侧 3 图标胶囊启用 `data-mobile-compact` 保持紧凑视觉（`h-8`）同时以扩展伪元素维持 `44×44px` 触控热区。
  - Android 自适应与传统启动图标升级为与桌面端一致的 Option A 方案（`mipmap-anydpi-v26` + 15 张 Lanczos 高清 PNG，同步维护在 `src-tauri/icons/android/` 与 `src-tauri/gen/android/app/src/main/res/`）。

### 2.3 重构后的设置子页体系

- **代理设置（`TunDetailView.svelte`）**：提供系统代理、TUN 模式、绕过局域网、IPv6、协议栈和分应用代理入口。DNS 接管由有效配置决定，不在此页提供独立开关；DNS 泄漏检测页根据运行状态显示是否接管。
- **测速设置（`UrlTestView.svelte`）**：
  - 在配置源头 `src-tauri/src/models/app_config.rs` 将默认测速地址切换为 Cloudflare（`https://cp.cloudflare.com/generate_204`），前端默认值与预设顺序（`Cloudflare` / `Google` / `Apple`）保持一致，历史持久化配置不受破坏。
  - 「测速地址」卡片采用 `测速源` 下拉框（`$lib/components/ui/select`，含 `Cloudflare` / `Google` / `Apple` / `自定义`）+ 下方地址展示（预设只读、仅 `自定义` 可编辑），配合行内 `延迟容差` 输入行与条件显示的「恢复配置值」。
  - 具备首读权威快照加载门控（`initialLoaded` 未完成前禁用编辑/保存）、按字段脏标记部分提交（未编辑字段绝不覆盖）、陈旧保存回调路由保护（`activeInstance && currentRoute?.page === 'url-test'`）与原始数字校验（不静默剔除 `-1` / `12.5` 等非法输入）。
- **混合端口（`MixedPortView.svelte`）**：收口为单张 `本地入站` 卡片（`监听地址`、`端口`、`允许局域网连接` 开关），同样具备首读门控、按字段部分提交、陈旧保存回调路由保护与原始数字严格校验。
- **DNS 设置（`DnsView.svelte`）**：保留解析模式、上游 DNS 和 IP 版本。默认折叠的高级选项含代理节点 DNS，以及仅在 Fake-IP 模式下显示的排除域名。Fake-IP 网段不在手机表单编辑；保存其他 Fake-IP 设置不改变已有网段或可选的 IPv6 地址池。写入只走后端 CAS（`mobile_get_effective_dns_snapshot` / `mobile_save_effective_dns_cas`）；保存回执不是运行时应用回执。
- **检查更新（`ClientUpdateView.svelte`）**：
  - 顶部 Hero 卡片集中展示 `ZNet Sink`、`Version`、`Core` 版本与全宽主按钮「检查更新」（有更新时提供「下载并安装」/「立即安装」/「前往发布页」）。
  - 中部新增「关于内核」卡片：第 1 行展示 `内核 Version`，第 2 行提供 `切换内核版本`（`bits-ui Select` 下拉框）与 `检查更新内核`（直连 `MobileReleaseBrowser(..., 'kernel')` 读取 `zerodenet/core` 发行目录）。
  - 下部为精简 2 行「更新偏好」（`更新渠道` 三段选择器 + `自动检查更新` 开关），即时持久化并在 `saved-awaiting-confirm` 状态提供受 `reviewBinding` 约束的 `preferences.confirm()` 恢复入口，彻底清除冗余工程术语。
- **关于我们（`AboutView.svelte`）**：移除冗余更新入口与「构建标识」，展示真实 `版本号`、`Zero Core` 与静态 `官网地址`（`zerodenet.org`），下方「开源与支持」采用 4 行统一 `30px` 柔和色底图标（`支持 · 觉得不错，Star 一下！`、`项目源码`、`内核源码`、`开源许可 · MPL-2.0`）。

### 2.4 远程订阅「使用代理拉取订阅」（`useProxy`）全栈实现

- **共享能力与安全边界（`znet-client-capabilities`）**：引入显式 `Route` 路由枚举、按 `(user_agent, Route)` 隔离的 `ConditionalGetBatch` 批量请求复用，以及单连接回环拨号桥 `GuardedDialBridge`。
- **运行时宿主隔离（`runtime_host`）**：引入 `DialGate` 与 `config_apply_lock`，严格串行化 `pre_invalidate → apply → confirm → reopen` 生命周期；`blocked_managed_proxy_endpoints` 对回环地址与通配监听执行对称匹配拦截，防止托管代理自环与错误路由。
- **跨平台系统代理解析（`system_proxy::http_proxy_for_url`）**：实现按协议与 bypass / `NO_PROXY` 规则感知的 macOS / Windows / Linux HTTP(S) 系统代理解析器，显式拒绝纯 SOCKS5 代理以免协议误用。
- **订阅与规则集服务（`subscription.rs`、`rule_set.rs`）**：支持 `useProxy` 持久化与传递；规则集刷新按 `RoutePolicy` 串行执行并在策略不满足时立即中止。
- **双端界面接入**：移动端 v2（`ProfileAddSheet.svelte`、`ProfileDetailView.svelte`、`ImportLinkView.svelte`）与桌面端（`SubscriptionEditor.svelte`、`SubscriptionSources`）均已完整接入「使用代理拉取订阅」开关与持久化状态。

### 2.5 既有基础体验与数据诚实性

- **5 屏配置管理与 3 步新手引导**：完整保留优化后的 `ProfilesView`、`ProfileAddSheet`、`ProfileMoreSheet`、`ProfileDetailView`、`ProfileDeleteSheet`（接入规范 `RemovalSession`），以及首次启动 3 步自适应聚光灯引导（`OnboardingView.svelte`，与设置页开关双向同步）。
- **真实数据与硬件返回键**：涵盖速率换算（`MB/s → B/s`）、2s 实时连接轮询、真实节点测速任务（`startProbeJob` / `getProbeJob` / `cancelProbeJob`）、本地 Clash YAML 自动转换与错误提示、统一 `mobile:back` / `Escape` 栈式返回守卫，以及 Android 10+ 自启动后台拉起限制诚实提示与 OEM 电池优化回执区分。

## 3. 固定内核版本与依赖合规

- **统一固定 `zerodenet/core` 修订**：Cargo 清单固定于 `0ed986312a56651a0f2d165451da8d0fa6ff30f8`（`v0.0.3-dev.202612050148`），Phase 1 未对上游内核源码做本地修改，`Cargo.lock` 保持锁定未改动。
- **桌面托盘条件编译隔离**：`crate::desktop::tray::*` 调用通过 `#[cfg(not(any(target_os = "android", target_os = "ios")))]` 隔离，确保 `aarch64-linux-android` 交叉编译通过。
- **许可证审计**：`test:licenses`（`55/55`）与 `license-artifact`（`520` 条依赖记录）全部通过，`@fontsource-variable/geist` 遵循 `OFL-1.1`。

## 4. Phase 1 审计结论与验证证据

- **安全与代码质量终审（GPT-6.2 High）**：**`PASS`**（**`0` P0 / `0` P1 / `0` P2**）。
- **双技能视觉与交互审计（Kiro Opus 5.5）**：`impeccable critique` `PASS`、`impeccable detect` `0` 违规项、`oil-ui` 主题/贴底导航/顶栏/设置子页打磨全部验收通过。
- **最新已签名 `arm64-v8a` Debug APK 产物**：
  - 文件：`app-universal-debug.apk`
  - 大小：`136,803,608` 字节
  - SHA-256：`97e2782619dba33398f495cd75cfcfbbbc2c17e196f0d7fb66d171928c035a60`
  - 签名与产物校验：`verify-debug-android-apk` `PASS`、`apksigner verify -v` `PASS`
- **自动化验证全量结果**：
  - `svelte-check`：`0` errors、`0` warnings
  - `pnpm test:ui-controls`：`PASS`（扫描 `178` 个消费组件）
  - `pnpm test:mobile`：`384/384 PASS`
  - `node --test scripts/test-mobile-v2-settings.mjs`：`26/26 PASS`
  - `test-debug-android-apk`：`32/32 PASS`
  - `pnpm test:licenses`：`55/55 PASS`；`license-artifact`：`520` 条记录 `PASS`
  - Android Gradle JVM 单元测试：`34/34 PASS`（`7` 个测试套件，含 `NativeSystemIntegrationTest`）
  - 生产构建 `build/` 演示数据泄露扫描：`0` 处残留；`Cargo.lock` 未改动

## 5. Phase 2 诚实能力边界（Android 内嵌内核与 `VpnService`）

当前 Android 客户端在 UI 层与平台快照中保持完全诚实的运行状态声明，不伪造未接入的原生网络能力：

- **当前平台状态**：`bundled_kernel_available: false`、`vpn_supported: false`、`adaptation_state: "not-adapted"`。
- **延后至 Phase 2（UI 评审签收后启动）的上游内核与原生 Android 工作项**：
  - 上游 `zerodenet/core` fork 与 Android 随包内嵌内核集成；
  - **`CORE-01`**：原生 Android `VpnService` 插件持有 `ParcelFileDescriptor`，并由内核 `adopt(tun_fd)` 接管 TUN 数据面；
  - **`CORE-02`**：内核外层出站 socket 回调 `VpnService.protect(fd)` / `Network.bindSocket`，防止系统 VPN 路由环路；
  - **`CORE-05`**：修复上游 `0ed9863` 针对 Android 目标的 `libc` 相关回归项；
  - 以及 Android 原生连接主动断开、应用列表桥接、Android 13+（API 33+）`POST_NOTIFICATIONS` 运行时权限接入等后续原生能力。
