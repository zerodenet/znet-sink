# Zero Android UI 调研要点 (2026-12-05)
- 数据来源: zerodenet/core main + docs 仓库 (guides/gui-integration, http-api, events, protocol-capabilities, tun-and-dns), znet-sink README
- GUI 接入: 同机用 IPC(JSON 行) 或 HTTP; 先 health→capabilities→config/runtime/stats/policies→subscribe。命令 mode.set / policies.select / policies.probe / diagnostics.probe_outbound / config.validate+apply / tun.start。
- 数据: stats 只有累计 bytes_up/down + active_sessions (stats.sampled 每秒), 速率曲线需 GUI 自己做差分; 延迟只来自 url_test 组 (policy.probe.completed); active_flows/flow.* 做连接页; 无出口 IP/国家/F/Q 字段 (F/Q 要从节点名解析)。
- 协议: VLESS(TLS/REALITY/WS/gRPC/XHTTP)、Hysteria2、Trojan、SS、VMess、mieru、SOCKS/HTTP; 无 AnyTLS/TUIC 实现 (AGENTS.md 仅列为未来目标)。
- 安卓: core 有 zero-ffi (cdylib, zero_start/query/execute C ABI), TUN 有 direct_packet_device(fd) 配置 + adopt(fd) 与 into_channels 注释写明面向 Android VpnService; 但 adopt 仅 cfg linux/macos, CI 与发行包没有 android target, 我没实际交叉编译。
- znet-sink: Tauri 2 + SvelteKit(Svelte5/TS/Tailwind4/shadcn) + Rust 后端, 通过 Unix socket/named pipe 的 JSON-line IPC 连接外部 zero 进程; 有 PR #46 在做 Android (JobScheduler/更新安装), 但 VPN/core 装配仍标注"后置"。
