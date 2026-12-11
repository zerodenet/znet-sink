# ZNet Sink 插件生态架构规范（v2）

本规范定义 ZNet Sink 客户端插件体系的安全边界、能力模型、UI 融合方式与开发者工作流。目标是在**不放松任何安全底线**的前提下，消除过度设计，让官方与社区插件能够低成本接入并保持与原生客户端一致的视觉与交互体验。

---

## 1. 不可妥协的 4 条安全红线

任何新插件能力、UI 扩展或打包格式演进都必须满足以下四条不变量：

1. **包完整性与发布者钉扎（Ed25519）**：
   - `.zspkg` 必须由发布者 Ed25519 私钥签名，客户端按内容寻址验证摘要并钉扎发布者公钥；升级时发布者公钥变化直接拒绝，防降级且所有安装/升级需经显式审查。
2. **最小权限与显式授权（Capability Gate）**：
   - 插件组件必须在清单声明 `required` / `optional` 能力及精确 `scope`（如 `self`、精确 HTTPS origin）。
   - 宿主每次执行 SDK 调用都重新校验组件启用状态、能力租约（Lease）和平台支持情况；权限扩张必须自动挂起并等待用户重新确认。
3. **受限沙箱与资源预算（QuickJS VM）**：
   - 插件逻辑运行在受内存、指令步数、超时和结果体积约束的 QuickJS 解释器沙箱中；默认禁止任意本地文件读写、进程启动或未授权网络访问。
4. **严格所有权隔离（Ownership Isolation）**：
   - 插件可管理自己来源的托管订阅（`subscriptions.manage`）或受限私有存储（`plugin.storage.*`），但永远不能直接篡改用户手工规则、全局端点、TUN/系统代理控制面或内核二进制。

---

## 2. 四类插件扩展形态

插件按职责划分为四类可组合扩展，均运行在同一套签名与能力框架下：

| 形态 | 典型场景 | 所需核心能力 | 宿主集成点 |
| --- | --- | --- | --- |
| **Provider（配置/订阅提供者）** | Connect 托管订阅、企业账号同步、节点源接入 | `network.configured.request`、`subscriptions.manage`、`secrets.persistent.*` | 配置页托管订阅、插件管理页 |
| **Observer + Widget（只读观测与概览卡片）** | 订阅流量配额卡、套餐到期提醒、运行状态摘要 | `runtime.status.read`、`plugin.storage.read` | 概览页**宿主原生声明式小组件**（`znet-sink.ui.widget.v1`） |
| **Transform（配置/规则辅助加工）** | 订阅元数据补全、规则集来源同步 | `materials.submit`、`plugin.storage.*` | 显式导入与配置编排链 |
| **Tool（自定义工具/管理页）** | 账号登录绑定、OAuth 回调、设备管理 | `browser.open`、`browser.callback`、`znet-sink.ui.management.v1` | 插件管理页受控 iframe |

---

## 3. 只读运行态观测能力（`runtime.status.read`）

- **能力标识**：`runtime.status.read`，允许范围仅限 `scope: "self"`。
- **SDK 方法**：`runtime_status_read`（Rust SDK `Client::read_runtime_status()`、TypeScript SDK `sdk.runtime.status()`、管理页桥接 `znetPlugin.runtime.status(componentId)`）。
- **零额外内核 IPC**：直接读取宿主单源缓存 `services::runtime_state::latest_cached()` 与当前 `traffic_sample()`。
- **脱敏边界**：仅返回非敏感摘要字段（`ready`、`coreRunning`、`proxyMode`、`tunEnabled`、`tunHealthy`、`systemProxyEnabled`、`activeProfileName`、`activeConnections`、`uploadTotalBytes`、`downloadTotalBytes`、`sampledAtUnixMs`），严禁暴露订阅 URL、节点密钥、原始配置文件或认证凭据。

---

## 4. 宿主原生渲染的声明式概览小组件（`znet-sink.ui.widget.v1`）

遵循 `.engineering/application-configuration.md#desktop-ui-composition`：**组件注册与页面摆放严格分离**。

### 4.1 声明方式（100% 向后兼容旧 `.zspkg`）

在包清单（`plugin.json` 或 legacy `Payload`）中增加可选字段 `widgets`（单插件最多 4 个；线上目录需声明 surface `znet-sink.ui.widget.v1`）：

```json
{
  "widgets": [
    {
      "id": "quota_overview",
      "title": "订阅流量配额",
      "description": "展示主账号剩余流量、到期时间与同步状态",
      "component_id": "connect",
      "action": "render_quota_widget",
      "span": "third",
      "refresh_interval_seconds": 60
    }
  ]
}
```

约束：
- `component_id` 必须归属当前插件包；
- `refresh_interval_seconds` 若声明，必须在 `10..=3600` 秒之间，且页面隐藏时自动暂停；
- 插件未启用、被阻止或卸载后，其小组件自动从概览隐藏，不会污染用户已保存的 `AppConfig.ui.pages.overview.widgets`（存储格式为 `plugin:<plugin_id>:<widget_id>`）；
- 新安装的插件小组件**绝不自动强塞进用户概览页**，统一由用户在 **概览 → 编辑仪表盘** 中显式开关与排序。

### 4.2 声明式数据契约（`PluginWidgetData`）

宿主通过 `plugins_widget_render(plugin_id, widget_id)` 在沙箱中执行声明的 `action`（入参 `{ "widgetId": "<id>" }`），并对返回 JSON 进行严格校验与裁剪（`PluginWidgetData::validate_and_clamp()`）：

- **纯文本结构，禁止任何 HTML / SVG / CSS / 脚本注入**；
- `title`（必填，1..=80 字）、`subtitle`（<=140 字）、`statusLabel`（<=32 字）+ `statusTone`（`neutral | success | warning | danger`）；
- `metrics`（最多 6 项 `{ label, value, tone? }`）；
- `progress`（可选 `{ label?, percent: 0..100, detail?, tone? }`）；
- `rows`（最多 8 项 `{ label, value, tone? }`）；
- `updatedAtUnixMs`（可选时间戳）；
- `action`（可选跳转 `{ label, pageId, route, reference? }`，宿主强制校验 `pageId` 属于该插件已验签的管理页面）。

---

## 5. 自定义管理页主题同步契约（`znet-sink.ui.management.v1`）

为了避免自定义插件管理页与宿主视觉割裂，`PluginPageFrame.svelte` 自动提供：

1. **首屏注入宿主 Design Tokens**：
   - 将 `--background`、`--foreground`、`--card`、`--surface`、`--border`、`--primary`、`--primary-foreground`、`--secondary`、`--muted`、`--muted-foreground`、`--accent`、`--input`、`--ring`、`--destructive`、`--success`、`--warning`、`--radius`、`--font-sans`、`--font-mono` 以及 `color-scheme` 注入 iframe `:root`，并在 `<html>` 上同步 `.dark` 与 `data-znet-theme="light" | "dark"`。
   - 自动隐藏 iframe 内部冗余滚动条，与桌面端视觉保持一致。
2. **实时深浅色切换同步**：
   - 宿主通过 `MutationObserver` 监听主题切换，并通过受控生命周期通道（`id: 0, phase: 'theme'`）实时更新 iframe `:root` CSS 变量与 `.dark` 类。
   - 插件管理页可通过 `window.znetPlugin.theme.current()` 与 `window.znetPlugin.theme.subscribe(fn)` 响应主题变更，无需重新加载页面。

---

## 6. 开发者工具链与后续演进

- **现有打包工具**：`src-tauri/crates/plugin-sandbox` 内置 `znet-plugin` CLI（支持 application 包签名与校验）。
- **SDK 入口**：
  - Rust 契约与类型：`sdk/rust`（`znet-sink-plugin-sdk`）
  - TypeScript 契约与客户端：`sdk/typescript/index.ts`
- **后续阶段（按需推进）**：
  - 为 `znet-plugin` 补充 `init` / `dev` 脚手架模板（含示例 Provider 与声明式 Widget 模板）；
  - 针对规则集转换器（Transform）定义只读入参 / 受控输出管道，继续保持零权限逃逸。
