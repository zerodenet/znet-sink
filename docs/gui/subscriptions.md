# 订阅管理

订阅管理属于 GUI Rust 应用层能力。GUI 接收 Zero 订阅，并将支持范围内的 Clash 订阅转换为 Zero 配置。

`SubscriptionProfile.id` 和 `targetProxyConfigId` 都是 GUI 存储主键，用于管理订阅记录和其生成的代理配置记录；它们不是 zero 内核 `tag`。

插件托管订阅通过 `subscriptions.manage` 权限调用 `subscription_apply` 写入配置。配置未变化时，插件可调用 `subscription_metadata_update`，传入 `providerId`、`remoteSubscriptionId` 和 `usage: { usedBytes, totalBytes, expireAtUnixMs }`，只更新同一插件命名空间下已有订阅的只读用量。宿主拒绝不存在、手动创建或由其他插件/来源拥有的订阅；该调用不接收配置内容，也不会重置节点数、配置同步时间、用户策略选择或当前活动配置。`usedBytes` 是服务方报告的累计总用量，不被解释成上传或下载。依赖此方法的插件包必须在组件 manifest 声明 `requires_methods: ["subscription_metadata_update"]`，并用 `requires_host` 指定包含该方法的最低客户端版本。

`lastSyncAtUnixMs` 表示最近一次成功的配置同步检查，包括远端确认内容未变化的检查；它不是配置最后发生变化的时间。插件获得与已应用 revision 一致的 `not_modified` 响应后，调用 `subscription_sync_complete`，参数为 `{ providerId, remoteSubscriptionId, revision }`。宿主从授权会话获取插件身份，并核对已有订阅的所属来源和已应用版本；通过校验后使用宿主时钟更新时间并清除旧同步错误，持久化失败或授权撤销时不提交。该操作不修改配置、节点、用量或用户策略，也不重载内核。

依赖成功检查记录的插件必须声明 `requires_methods: ["subscription_sync_complete"]`。管理页面使用 `znetPlugin.subscriptions.completeSync(componentId, providerId, remoteSubscriptionId, revision)`；Rust SDK 使用 `Client::complete_subscription_sync`，TypeScript SDK 使用 `subscriptions.completeSync`。托管内容应用、用量更新及成功检查记录在持久化后发送 `subscriptions:updated` 事件，订阅页据此刷新。

## 命令

| 命令 | 说明 |
| --- | --- |
| `subscription_list` | 列出订阅 |
| `subscription_get` | 获取单个订阅 |
| `subscription_upsert` | 创建或更新订阅 |
| `subscription_sync` | 拉取订阅并生成/更新代理配置 |
| `subscription_remove` | 删除订阅 |

## 调用参数

| 命令 | 入参 | 返回 |
| --- | --- | --- |
| `subscription_list` | 无 | `SubscriptionProfile[]` |
| `subscription_get` | `{ id }` | `SubscriptionProfile` |
| `subscription_upsert` | `{ input: SubscriptionUpsert }` | `SubscriptionProfile` |
| `subscription_sync` | `{ id }` | `SubscriptionProfile` |
| `subscription_remove` | `{ id }` | `void` |

## SubscriptionProfile

```json
{
  "id": "subscription_18f6b2a7c9f42",
  "name": "机场订阅",
  "url": "https://example.com/sub",
  "enabled": true,
  "kernel": "zero",
  "format": "auto",
  "targetProxyConfigId": "proxy-config_18f6b2a7c9f43",
  "updatedAtUnixMs": 1713500000000,
  "lastSyncAtUnixMs": 1713500000000,
  "lastError": null
}
```

## 支持的订阅格式

| 值 | 说明 |
| --- | --- |
| `auto` | 自动识别 Zero base64 JSON、Clash YAML / base64 YAML，或 Base64 / 明文节点 URI 列表 |
| `zero` | Zero base64 JSON；不接收明文 Zero JSON |
| `clash` | Clash 明文或 base64 YAML，转换为 Zero 配置 |
| `uri` | Base64 或明文节点 URI 列表（支持 `vmess://`、`ss://`、`trojan://`、`vless://`、`hysteria2://` / `hy2://`），转换为 Zero 配置并生成默认 `Proxy` 选择组 |

存储层兼容 `zero-base64-json`、`base64-json`、`clash-yaml`、`clash-base64-yaml`、`base64-uri-list`、`v2rayn` 等别名。URI 列表中若包含无法解析或未支持的协议/传输行，会明确拒绝导入而不静默丢弃节点。

Clash 路由转换支持三段式 `DOMAIN`、`DOMAIN-SUFFIX`、`DOMAIN-KEYWORD`、`IP-CIDR`、`IP-CIDR6`、`GEOIP`、`RULE-SET`，以及末尾的两段式 `MATCH`。规则目标必须存在。额外修饰参数（包括 `no-resolve`）、未支持的规则类型、错误目标、非末尾 MATCH 均明确拒绝；不会删除这些规则后宣称成功。此处声明的是转换范围，实际 GEOIP 数据、协议与运行配置仍需通过 Zero 校验。

`RULE-SET` 需要可用的 provider 定义及对应本地 ZRS。provider 更新失败时可以继续使用已有的已验证产物；没有可用产物则同步失败。该限制同样适用于 Zero 配置中的嵌套规则集引用。失败信息列出缺失规则集，原有拒绝规则保持不变。

普通订阅支持经来源与材料身份核对的 ETag/Last-Modified 条件请求，304 不重应用配置。`enabled` 控制参与自动同步，关闭后保留材料和条件记录，仍可明确手动同步；`lastSyncAtUnixMs` 是内容检查时间而非额度采样时间。完整边界与测试见 [普通订阅条件同步](ordinary-subscription-conditional-sync-v0.0.3.md)。

## 同步流程

1. 拉取并按所选格式解码、解析订阅；自定义 User-Agent 完全覆盖默认值。
2. 转换配置并检查路由完整性，同步托管规则集依赖。
3. 构建候选配置，保留客户端管理的本地入口和全局 DNS 设置。
4. 若目标是运行中的活动配置，先校验并应用，再核对内核实例和配置版本。失败或超时不会自动重启内核。
5. 保存代理配置，更新托管系统代理，再记录订阅同步成功；失败仍返回错误。

前端在同步结束后只刷新配置和规则集视图，不再次启动 TUN。活动配置的流量接管由后端配置事务根据实际运行状态保留；更新非活动关联配置不会启动内核或 TUN。

普通 URL 订阅在拉取、依赖准备或配置发布返回错误时，恢复该订阅原有的规则集目录记录，同时保留其他订阅和手动规则的并发更新。已验证的 ZRS 文件按不可变代际保留，避免删除运行中或结果未确认的配置仍引用的产物。

这些步骤不代表所有存储文件和操作系统操作构成原子事务；订阅规则集产物的更新与配置提交之间仍需覆盖进程中断验收。

同步成功更新：

- `targetProxyConfigId`
- `lastSyncAtUnixMs`
- `lastError = null`

同步失败更新：

- `lastError`

同步生成的代理配置默认不会自动设为 active；如果已有 `targetProxyConfigId` 且该代理配置原本是 active，则同步后会保持 active 并同步 `localProxy`。

## 移动端周期意图

Android/iOS 原生宿主在冷启动/恢复前台时执行有界到期协调，复用同一普通订阅同步链与 per-ID guard；关闭或后台不会增加排队请求，在途请求以真实返回/持久记录核对。系统后台任务尚未适配，不能保证锁屏/睡眠期间定点执行。恢复记录、未知结果屏障与 304 核对见 [移动前台到期协调](mobile-subscription-foreground-v0.0.3.md)。
