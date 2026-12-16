// Closed, fixed labels for Android connect failures. Only allowlisted stage and
// reason tokens from the host are rendered; raw error text is never displayed.
const stages: Record<string, string> = {
  admission: '连接准入',
  prepare: '配置准备与校验',
  invoke: '调用移动 VPN 服务',
  service: '移动 VPN 服务启动',
  runtime: '内置内核启动',
  status: '连接状态确认',
};

const reasons: Record<string, string> = {
  kernel_config_schema: '配置结构未通过内核校验',
  kernel_dns_validation: 'DNS 配置未通过内核校验',
  kernel_config_validation: '配置未通过内核校验',
  rule_set_dependency_unavailable: '规则集依赖不可用',
  config_empty: '当前配置为空',
  switch_preflight: '配置预检未通过',
  subscription_finalize_failed: '订阅配置收尾未完成',
  active_profile_required: '尚未选择可用配置',
  invalid_argument: '配置或启动请求无效',
  conflict: '当前状态不允许此操作',
  internal: '宿主内部错误',
  not_found: '所需配置或资源不存在',
  permission_denied: '缺少所需权限',
  unsupported: '当前环境不支持该操作',
  result_unknown: '操作结果未确认',
  config_apply_uncertain: '配置应用结果未确认',
  config_apply_failed: '配置应用失败',
  timeout: '操作超时',
  core_unavailable: '代理内核不可用',
  client_core_error: '客户端核心错误',
  prepare_failed: '配置准备失败',
  admission_failed: '连接准入未通过',
  native_invoke_failed: '宿主调用移动 VPN 服务失败',
  status_unconfirmed: '命令已完成但未确认已连接',
  service_error: '移动 VPN 服务返回未归类错误',
  core_start_failed: '代理内核未能确认启动',
  other_native_exception: '其他原生异常',
  runtime_executor_unavailable: '本地内核运行环境初始化失败',
  runtime_panicked: '代理内核发生异常中断',
  runtime_config_invalid: '内置内核拒绝当前配置',
  runtime_feature_disabled: '当前内核未启用所需协议或功能',
  runtime_system_dns_disallowed: '安全模式不允许使用系统 DNS',
  runtime_protector_failed: '初始化出站套接字保护失败',
  // Closed-set native startup failure stages (diagnostic-only).
  executor_unavailable: '内核执行环境未就绪',
  system_dns_disallowed: '安全模式禁止系统 DNS',
  proxy_new: '内核实例构造失败',
  protector: '出站套接字保护失败',
  wait_ready_timeout: '内核就绪超时',
  wait_ready_failed: '内核就绪前启动失败',
  tun_attach: '外部 TUN 挂载失败',
  start_verified: '启动后状态未确认',
  start_verified_proxy: '启动后本地代理未确认',
  start_verified_tun: '启动后 TUN 与保护未确认',
  bridge_timeout: '原生调用超时',
  native_start_exception: '原生启动异常',
  invalid_start_receipt: '原生启动回执无效',
  runtime_start_failed: '代理内核启动失败',
  runtime_tun_failed: '创建或挂载 TUN 通道失败',
  runtime_tun_stop_failed: '关闭 TUN 通道失败',
  runtime_stop_failed: '停止代理内核失败',
  runtime_error: '代理内核返回未归类错误',
  runtime_start_in_progress: '代理内核正在启动',
  previous_runtime_stop_in_progress: '上一次断开操作仍在清理中',
  previous_runtime_stop_unconfirmed: '上一次代理未能确认停止',
  previous_runtime_still_running: '上一次代理实例仍在运行',
  stop_timeout_in_progress: '正在等待代理内核退出',
  start_timeout_in_progress: '内核就绪超时',
  stop_task_terminated_unexpectedly: '停止任务异常终止',
  start_task_panicked: '启动任务异常中断',
  native_panic: '原生运行时发生异常',
  runtime_library_load_failed: '内置内核动态库加载失败',
  runtime_library_security_denied: '内置内核动态库加载被拒绝',
  forbidden: '该操作被禁止',
  stale_identity: '运行实例身份已变化',
  busy: '当前已有正在进行的连接操作',
  not_running: '代理内核当前未运行',
  api_error: '内核 API 返回错误',
  'activity-unavailable': '应用当前不可用',
  'activity-recreated': '应用界面已重建',
  'invalid-vpn-start-request': '启动请求无效',
  'invalid-vpn-spec': '启动参数无效',
  'invalid-profile-id': '配置标识无效',
  'invalid-config-json': '配置内容无效',
  'invalid-tun-ipv4': 'TUN IPv4 参数无效',
  'invalid-tun-ipv6': 'TUN IPv6 参数无效',
  'unexpected-vpn-start-field': '启动请求包含未知字段',
  'missing-profile-id': '缺少配置标识',
  'missing-config-json': '缺少配置内容',
  'invalid-tun-mtu': 'TUN MTU 无效',
  'invalid-bypass-mode': '分应用代理模式无效',
  'invalid-bypass-packages': '分应用代理列表无效',
  'invalid-bypass-package-entry': '分应用代理条目无效',
  'invalid-dns-hijack': 'DNS 劫持参数无效',
  'invalid-dns-servers': 'DNS 服务器列表无效',
  'invalid-dns-server-entry': 'DNS 服务器条目无效',
  'invalid-http-proxy-port': '本地代理端口无效',
  'bundled-kernel-unavailable': '内置代理内核不可用',
  'native-start-exception': '代理内核启动异常',
  'cancelled-by-stop': '启动被停止操作取消',
  'invalid-start-receipt': '代理内核返回了无效的启动回执',
  'vpn-start-timeout': '服务等待超时',
  'foreground-service-start-not-allowed': '系统拒绝启动前台服务',
  'vpn-revoked': '系统已回收 VPN 权限',
  superseded: '新的启动请求取代了旧请求',
  'vpn-service-start-failed': '无法启动系统 VPN 前台服务',
  'vpn-not-authorized': '未授予 VPN 权限或权限已被系统回收',
  'system-proxy-unsupported': '系统代理需要 Android 10 及以上版本',
  'empty-whitelist-packages': '分应用代理未选择可用应用',
  'vpn-prepare-timeout': '等待系统 VPN 授权超时',
  'vpn-prepare-dialog-still-active': '系统 VPN 授权对话框仍在等待处理',
  'vpn-prepare-unavailable': '当前系统不支持 VPN 授权',
  'prior-runtime-stop-unconfirmed': '旧内核实例未确认停止',
  'vpn-network-callback-failed': '无法注册物理网络状态监听',
  'vpn-establish-failed': '无法创建系统 VPN 通道',
  'native-start-unconfirmed': '运行配置回读未确认',
};

function lookup(labels: Record<string, string>, key: unknown): string | undefined {
  return typeof key === 'string' && Object.prototype.hasOwnProperty.call(labels, key)
    ? labels[key]
    : undefined;
}

export function mobileConnectDiagnosticLabel(stageKey: unknown, reasonKey: unknown): string | undefined {
  const stage = lookup(stages, stageKey);
  const reason = lookup(reasons, reasonKey);
  if (!stage || !reason) return undefined;
  return `失败阶段：${stage}；原因：${reason}。`;
}

const timingFields: Array<[key: string, label: string]> = [
  ['admissionMs', '准入'],
  ['prepareMs', '准备'],
  ['startCallMs', '调用'],
  ['statusMs', '状态'],
  ['failureStageMs', '失败阶段耗时'],
  ['totalMs', '总计'],
];

function mobileConnectTimingDetail(details: Record<string, unknown>): string | undefined {
  const timings = details.connectTimings;
  if (!timings || typeof timings !== 'object' || Array.isArray(timings)) return undefined;
  const record = timings as Record<string, unknown>;
  const parts: string[] = [];
  for (const [key, label] of timingFields) {
    const value = record[key];
    if (typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 && value <= 86_400_000) {
      parts.push(`${label} ${value}ms`);
    }
  }
  return parts.length ? `耗时：${parts.join('；')}。` : undefined;
}

export function mobileConnectFailureDetail(error: unknown): string | undefined {
  const details = (error as { details?: unknown } | null)?.details;
  if (!details || typeof details !== 'object') return undefined;
  const data = details as {
    connectStage?: unknown;
    connectReason?: unknown;
    connectTimings?: unknown;
  };
  const label = mobileConnectDiagnosticLabel(data.connectStage, data.connectReason);
  if (!label) return undefined;
  const timing = mobileConnectTimingDetail(data as Record<string, unknown>);
  return timing ? `${label}${timing}` : label;
}

export function mobileConnectStatusDetail(): string {
  return mobileConnectDiagnosticLabel('status', 'status_unconfirmed')!;
}
