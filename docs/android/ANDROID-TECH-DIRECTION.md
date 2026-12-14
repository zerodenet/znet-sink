# Zero Android 客户端：技术方向（简版）

> 范围：只给方向和已核实的事实，不是入库文档（docs/gui/ 由本地开发自己写）。
> 核实日期 2026-12-06。核实对象：zerodenet/core `develop`（0ed9863）、znet-sink `develop`（2772aded）、Android / Tauri 官方文档。
> 我没有 Android NDK，**内核能否在 Android 编过是读源码 + znet-sink todo.md 的 CORE-05 记录得出的结论，未实际编译**，标「待确认」。

## 1. 各层结论

**架构**：Tauri 2 + Svelte 继续做界面；Zero Core 跑在 VPN 服务进程里（`:vpn`），界面只做控制，界面崩溃/重启不断线。
理由：znet-sink 已有 Tauri 宿主、`native-io` 插件、Rust 业务层；`znet-mobile-runtime` 已有"原生宿主持有内核、UI 只拿控制句柄"的设计，只是还没链接进应用。

**前端 UI**：方案 A，不加第二套库；只自写两个组件（电源按钮、胶囊底栏）；主题变量写进 `src/app.css` 的 `@theme`；首版只做浅色；不用 `backdrop-filter`。
理由与现状：
- `app.css` 已有 `@theme`，`@fontsource-variable/inter`、`@lucide/svelte`、`flag-icons`、`bits-ui`、`tailwind-variants` 都已装。Geist 没装，需要补。
- 仓库**已有一套 Mobile 壳**（`components/mobile/MobileShell.svelte`：4 个底栏标签、每个标签独立导航栈、返回键 `mobile:back`、visualViewport 适配），应该在它上面换皮、换底栏，而不是另起一套路由。
- 现有移动壳里有较大的 `<style>` 块，"零手写 CSS"只能对新组件执行，旧的逐步迁。
- `test-ui-controls.mjs` 禁裸 `input/select/textarea`；按钮只能是 `Button`，或带 `data-slot="surface-button"` 的布局型点击区域。电源按钮、胶囊底栏的按钮要用后者。
- Tailwind 4 要求 Chrome 111+，与仓库现有的 WebView ≥ Chromium 111 校验一致。

**VPN 层**：Kotlin 写成 Tauri 插件，里面放 `VpnService` 子类，前台服务，`android:process=":vpn"`，和 `native-io` 并列。
- 前台服务类型：**`systemExempted`**（权限 `FOREGROUND_SERVICE_SYSTEM_EXEMPTED`）。官方文档把"在设置→网络和互联网→VPN 里配置的 VPN 应用"列为该类型的合格对象；兜底方案 `specialUse`（需写 subtype 说明，Play 审核）。**不要用 `dataSync`**：Android 15 起 dataSync 每 24 小时只能跑 6 小时，会被系统强停；它在 BOOT_COMPLETED 里也被禁止启动。
- 开机/始终开启 VPN：BOOT_COMPLETED 里被禁止启动的类型是 dataSync、camera、mediaPlayback、phoneCall、mediaProjection、microphone，`systemExempted`/`specialUse` 不在名单里。但实际行为需真机验证（待确认）。始终开启 VPN 由系统启动服务，Android 没有 API 能判断是否由系统启动，需要自己给启动 intent 打标记。
- Android 13+ 要运行时申请 `POST_NOTIFICATIONS`；拒绝后前台服务仍能跑，但通知栏不显示。在用户点电源按钮时申请，不要启动时弹。
- 快捷开关用 `TileService`（`BIND_QUICK_SETTINGS_TILE`，标 `TOGGLEABLE_TILE`）。
- 电池优化：只引导到系统设置页（`ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS`），不要直接申请 `REQUEST_IGNORE_BATTERY_OPTIMIZATIONS`。Google Play 政策禁止应用直接申请 Doze 豁免，除非核心功能受影响，有被拒风险。
- `VpnService.prepare()` 的系统授权框用 Activity result。注意 znet-sink 的 `native-io` README 写明：Tauri Android 的 PluginManager 只有一个 activity-result 回调槽，所有插件共用，需要和文件选择器串行。
- 分应用代理：`addAllowedApplication` / `addDisallowedApplication`，官方文档说二者不能同时用，且必须在 `establish()` 前设置。
- Play 上架：VPN 必须是应用核心功能，要在 Play Console 填 VpnService 声明；targetSdk ≥ 34 还要在 Play Console 声明前台服务类型。

**内核接入**：
- 内核由 `znet-mobile-runtime`（Rust，`RuntimeOwner`）在 `:vpn` 进程里持有，走 Rust 嵌入，**不走 zero-ffi**。理由：zero-ffi 只导出 `zero_start / zero_shutdown / zero_query / zero_execute / zero_free_string / zero_last_error`，`zero_start` 只创建 `EngineHandle`，没有 Proxy 完整生命周期，也没有 TUN/fd 入口。
- fd 交接：`establish()` → `detachFd()` → JNI → Rust。Tauri 官方文档明确支持"插件用 JNI 调 Rust，WebView 挂起时也可用"；Kotlin `System.loadLibrary` 加载的库名要核对，`:vpn` 进程是另一份进程，会再加载一次库（建议单独编一个只含内核+JNI 的小库，不带 Tauri，待确认）。
- 控制通道（界面进程 → `:vpn` 进程）：`ControlHandle` 只有 `query`/`command` 两个入口，**没有事件订阅**；而且 core 的 IPC 服务和 HTTP 服务都在 `zero` 二进制 crate 里（`src/ipc`、`src/http_adapter`），不是库，嵌入时用不了。所以首版方案是：`:vpn` 进程内写一个很薄的本地服务（Unix socket + JSON，沿用 `zero.api` 的 query/command 结构），`mobile_host` 作为客户端连；实时数据先每秒轮询 `stats`，等内核事件桥补上再换订阅。备选是 core 自带的 `zero-grpc`（可选 feature）。这条路径需要决策（待确认）。
- 现有限制：`ControlHandle` 会拒绝 `tun.start/stop/recover`，`RuntimeOwner::start` 拒绝带 `runtime.tun` 的配置。Android 接入时这两处要改。

**调试数据**：真实存储 + 仅开发版的演示开关，在 store 层替换，release 编译掉；内核未接入时在电源键下显示灰字「安卓内核尚未接入」，不弹窗。MuMu 调试用 `docs/gui/android-debug-usb-v0.0.3.md` 里已有的 debug 构建（x86 可选，`ZNET_ANDROID_DEBUG_TARGET=i686`）。

## 2. 内核侧必须改的点（均为静态阅读结论）

1. **Android 编译（CORE-05）**：`crates/tun/src/lib.rs` 的 `create() -> io::Result<impl TunDevice>` 只有 linux/macos/windows 分支，Android 上返回类型无法推断，报 E0282（todo.md 记录的错误位置在 lib.rs:165）。需要补 Android 分支或统一返回类型。
2. **`adopt(fd)` 的 cfg 门控**：`adopt`、`owned_adopt`、`AdoptedTunOwner` 等只在 `any(target_os="linux", target_os="macos")` 下导出；Linux 后端是 `target_os="linux"`，Android 的 `target_os` 是 `"android"`，要改成 `any(linux, android)`。`crates/tun/Cargo.toml` 里 `libc` 依赖也只挂在 linux/macos 下，需加 android。
3. **runtime 里的 linux cfg**：`runtime/.../packet_device/original.rs`（Descriptor 绑定检查与 `AdoptedTunOwner` 字段）等约 14 处 `target_os="linux"` 要逐个决定是否包含 android。
4. **系统 TUN 入口接受 fd（CORE-01）**：`start_managed_tun` 写死 `PacketDeviceBinding::Create`；`Descriptor { fd, interface }` 已存在但只接在"direct packet"出站上，没接到系统 TUN 入站。需要新增从 Descriptor 启动的路径，且 `auto_route=false`（路由/DNS 由 `VpnService.Builder` 管）。`TunConfig` 里没有 fd 字段，IPC/HTTP 的 `tun.start` 是 JSON，传不了 fd，所以必须走 Rust 嵌入。
5. **接口名校验**：`adopt(fd, expected_interface)` 在 Linux 上用 `TUNGETIFF` 核对接口名，Android 需要拿到 tun 接口名（`LinkProperties.getInterfaceName()` 或 ioctl 读出），SELinux 是否允许待确认。`adopt` 要求 fd ≥ 3，内部 dup，原 fd 仍归宿主。
6. **（可选，长期）protect 钩子（CORE-02）**：`egress.rs` 里 Android 没有绑定分支，也没有宿主 protect 回调。
7. **（仅在选 C 接口时）zero-ffi**：补完整 Proxy 生命周期与 fd 接入（CORE-04）。

## 3. 防回环

首版用 `addDisallowedApplication(自己的包名)`（内核与服务同 UID、同包，不需要改内核）。分应用"仅这些应用走代理"模式下，自己的包名不进允许名单即可（两种名单不能混用）。
副作用：界面自己的 HTTP（订阅拉取）会直连；"通过所选节点更新"要走本机混合入站 127.0.0.1:7890。"阻止无 VPN 的连接"（锁定）模式下自己被排除时的行为，待真机确认。长期更干净的做法是内核加 protect 钩子。

## 4. 关键风险

- 内核 Android 编译与 TUN fd 接入是最大阻塞，且是内核仓库的改动；znet-sink 的 todo.md 已把它列为 CORE-01/02/05、CLIENT-01。
- Play 上架：VpnService 声明、前台服务类型声明、电池优化政策。
- 两个进程各载一份 Rust 库，内存和启动开销待测；`:vpn` 进程里的内核日志与崩溃上报要单独设计。
- 事件订阅缺失，首版只能轮询。
- Galaxy S8（API 24）、WebView 版本、始终开启 + 锁定模式，都只能真机验证。

## 5. 待确认

1. 内核在 `aarch64-linux-android` 上真实编译结果（本机无 NDK）。
2. 控制通道定案：薄本地服务 vs. zero-grpc vs. 内核补事件桥。
3. Android 上 `SO_BINDTODEVICE` 对普通应用是否可用（影响不用 protect 时的出站绑定）。
4. `systemExempted` / `specialUse` 从 BOOT_COMPLETED 启动的实际行为；Play 审核对 `systemExempted` 的接受度（sing-box-for-android 用 `systemExempted`，v2rayNG 用 `specialUse`，两者都在开源清单里能看到）。
5. 锁定模式下排除自己包名的行为；tun 接口名获取方式。
6. 内核固定版本：`mobile-runtime` 固定在 core `e74561f`，当前 develop 是 `0ed9863`，改内核时要决定在哪个基线上改、是否同步升固定版本。

## 6. 推荐开发顺序

1. 内核：让 `zero-tun` / runtime 在 Android 目标上编过（CORE-05），再放开 `adopt` 门控。
2. 内核：加"从 Descriptor 启动系统 TUN、不装路由"的入口（CORE-01）。
3. `znet-mobile-runtime` 接受 tun fd，放开 `tun.start` 限制，编成 Android 库。
4. Kotlin：`:vpn` 进程的 `VpnService` + 前台服务 + 通知，先用写死配置跑通"建立隧道 → adopt → 能上网"。
5. 控制通道：`:vpn` 内的薄服务 + `mobile_host` 客户端，接 `stats`、`policies.select/probe`、`mode.set`。
6. 界面（与第 1–5 步并行）：设计变量 + 电源按钮/胶囊底栏 → 首页三态 → 配置页 → 节点/连接/设置；演示开关在 store 层。
7. 补齐：分应用、快捷开关、始终开启/开机、电池优化引导、Play 声明。

## 来源

- Android VPN 指南：https://developer.android.com/develop/connectivity/vpn
- 前台服务类型（systemExempted / specialUse）：https://developer.android.com/develop/background-work/services/fgs/service-types
- 后台启动前台服务限制：https://developer.android.com/develop/background-work/services/fgs/restrictions-bg-start
- Android 15 行为变更（dataSync 6 小时、BOOT_COMPLETED 受限类型）：https://developer.android.com/about/versions/15/behavior-changes-15
- 通知权限：https://developer.android.com/develop/ui/views/notifications/notification-permission
- 快捷设置 Tile：https://developer.android.com/develop/ui/views/quicksettings-tiles
- Doze 与电池优化政策：https://developer.android.com/training/monitoring-device-state/doze-standby
- Play VpnService 政策：https://support.google.com/googleplay/android-developer/answer/12564964 、https://support.google.com/googleplay/android-developer/answer/9888170
- Tauri 2 移动插件（Kotlin 插件、JNI 调 Rust、权限、事件 trigger、16KB 页）：https://v2.tauri.app/develop/plugins/develop-mobile/
- Tailwind 4 浏览器要求：https://tailwindcss.com/docs/compatibility
- core：[tun/lib.rs](https://github.com/zerodenet/core/blob/develop/crates/tun/src/lib.rs)、[tun/adopt.rs](https://github.com/zerodenet/core/blob/develop/crates/tun/src/adopt.rs)、[tun/Cargo.toml](https://github.com/zerodenet/core/blob/develop/crates/tun/Cargo.toml)、[ffi/src/lib.rs](https://github.com/zerodenet/core/blob/develop/crates/ffi/src/lib.rs)、[proxy/inbound/tun/managed.rs](https://github.com/zerodenet/core/blob/develop/crates/proxy/src/inbound/tun/managed.rs)、[platform/tokio/egress.rs](https://github.com/zerodenet/core/blob/develop/crates/platform/tokio/src/egress.rs)、[packet_device.rs](https://github.com/zerodenet/core/blob/develop/crates/platform/tokio/src/contract/component/packet_device.rs)
- znet-sink：[todo.md](https://github.com/zerodenet/znet-sink/blob/develop/todo.md)、[mobile-platform-v0.0.3.md](https://github.com/zerodenet/znet-sink/blob/develop/docs/gui/mobile-platform-v0.0.3.md)、[embedded-mobile-runtime-v0.0.3.md](https://github.com/zerodenet/znet-sink/blob/develop/docs/gui/embedded-mobile-runtime-v0.0.3.md)、[mobile-runtime/control.rs](https://github.com/zerodenet/znet-sink/blob/develop/src-tauri/crates/mobile-runtime/src/control.rs)、[android-debug-usb](https://github.com/zerodenet/znet-sink/blob/develop/docs/gui/android-debug-usb-v0.0.3.md)、[native-io README](https://github.com/zerodenet/znet-sink/blob/develop/src-tauri/crates/native-io/android/README.md)
- 开源参照清单：sing-box-for-android、v2rayNG 的 AndroidManifest（前台服务类型选择）
