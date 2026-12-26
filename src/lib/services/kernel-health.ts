import type {
  ConfigApplyRollbackStatus,
  ConnectionStatus,
  ControlLinkPhase,
  CoreHealthStatus,
  CoreOverview,
  GuiConfigApplyHealth,
  GuiOutboundDeviceHealth,
} from '$lib/types/gui-api';

const configApplyStages: Record<string, string> = {
  prepare: '准备校验',
  reconcile: '运行切换',
  rollback: '回滚恢复',
  complete: '已完成',
};

const rollbackStatuses: Record<string, string> = {
  not_needed: '原运行状态未受影响',
  restored: '已确认恢复原配置',
  failed: '回滚失败',
  unconfirmed: '回滚结果待确认',
};

const deviceStates: Record<string, string> = {
  not_started: '未启动',
  endpoint_unresolved: '端点未解析',
  awaiting_handshake: '等待握手',
  recently_handshaken: '近期已握手',
  reachable: '近期收到认证数据',
  degraded: '连接退化',
  stopped: '已停止',
};

const controlLinkPhases: Record<string, string> = {
  disabled: '未启用',
  connecting: '连接中',
  connected: '已连接',
  backoff: '退避重试',
  stopped: '已停止',
};

export function outboundDeviceStateLabel(device: GuiOutboundDeviceHealth): string {
  return deviceStates[device.state] ?? '未知状态';
}

export function controlLinkPhaseLabel(phase: ControlLinkPhase): string {
  return controlLinkPhases[phase] ?? phase;
}

export function healthAgeLabel(ageMs: number | null | undefined): string {
  if (ageMs == null || !Number.isFinite(ageMs) || ageMs < 0) return '暂无记录';
  if (ageMs < 1_000) return '不足 1 秒前';
  if (ageMs < 60_000) return `${Math.floor(ageMs / 1_000)} 秒前`;
  return `${Math.floor(ageMs / 60_000)} 分钟前`;
}

export function controlLinkBackoffLabel(ms: number | null | undefined): string {
  if (ms == null || !Number.isFinite(ms) || ms < 0) return '—';
  if (ms < 1_000) return `${Math.round(ms)} ms`;
  return `${(ms / 1_000).toFixed(1)} s`;
}

export function configApplyStageLabel(stage: string | null | undefined): string {
  if (!stage) return '未知阶段';
  return configApplyStages[stage] ?? stage;
}

export function rollbackStatusLabel(status: ConfigApplyRollbackStatus | null | undefined): string {
  if (!status) return '回滚状态未知';
  return rollbackStatuses[status] ?? status;
}

export function configApplyHealthSummary(apply: GuiConfigApplyHealth): string {
  if (apply.succeeded) return '最近一次配置应用已生效';
  const stage = configApplyStageLabel(apply.stage);
  const rollback = rollbackStatusLabel(apply.rollbackStatus);
  const retryText = apply.retryable ? '可安全重新提交' : '暂不建议重复提交，请等待恢复或重启内核';
  return `阶段：${stage} · ${rollback} · ${retryText}`;
}

export function degradedReasonLabel(reason: string): string {
  const trimmed = reason.trim();
  if (!trimmed) return '未知降级原因';
  if (trimmed === 'pending_resource_cleanup') return '旧组件资源正在清理';
  if (trimmed === 'config_rollback_failed') return '配置回滚失败';
  if (trimmed === 'config_rollback_unconfirmed') return '配置回滚结果待确认';
  if (trimmed === 'metadata_budget_exhausted') return '内核元数据预算已耗尽';
  if (trimmed.startsWith('inbound_capacity_waiting:')) {
    const tag = trimmed.slice('inbound_capacity_waiting:'.length);
    return `入站 ${tag} 容量等待中`;
  }
  if (trimmed.startsWith('isolated_components:')) {
    const count = trimmed.slice('isolated_components:'.length);
    return `已有 ${count} 个内核组件被隔离`;
  }
  if (trimmed.startsWith('isolated_inbounds:')) {
    const count = trimmed.slice('isolated_inbounds:'.length);
    return `已有 ${count} 个入站监听被隔离`;
  }
  if (trimmed.startsWith('last_config_apply_failed:')) {
    const stage = trimmed.slice('last_config_apply_failed:'.length);
    return `最近配置应用在${configApplyStageLabel(stage)}阶段失败`;
  }
  return trimmed;
}

export function healthProbeErrorSummary(code?: string | null, rawMessage?: string | null): {
  title: string;
  detail: string;
} {
  switch (code) {
    case 'resource_exhausted':
    case 'client_busy':
      return {
        title: '控制通道繁忙',
        detail: '请求仍在排队或通道资源不足，暂时无法确认控制状态；这不代表内核已退出。',
      };
    case 'core_unavailable':
    case 'not_found':
      return {
        title: '控制接口不可达',
        detail: '请核对控制接口路径和监听状态，已有连接可能仍在转发。',
      };
    case 'timeout':
      return {
        title: '进程存活，控制接口响应超时',
        detail: '控制状态待确认，已有连接可能仍在转发。请稍后重新检查，勿重复提交未确认的操作。',
      };
    case 'connection_closed':
      return {
        title: '进程存活，控制接口连接已断开',
        detail: '控制连接意外中断；未重复启动内核，请重新检查或重启内核。',
      };
    case 'permission_denied':
      return {
        title: '进程存活，控制接口访问权限不足',
        detail: '当前用户无权访问内核控制接口，请检查运行权限或控制通道配置。',
      };
    case 'invalid_response':
      return {
        title: '控制接口响应解析失败',
        detail: '收到无法识别的健康状态数据，当前运行状态待确认，请检查内核版本兼容性。',
      };
    default:
      return {
        title: '进程存在，控制接口未就绪',
        detail: rawMessage
          ? `控制接口暂时无法通信（${rawMessage}）；未重复启动内核，请检查日志或稍后重试。`
          : '请检查内核启动和控制接口错误；进程运行不代表代理可用。',
      };
  }
}

export function resolveHealthStatus(
  core?: CoreOverview | null,
  connection?: ConnectionStatus | null,
): CoreHealthStatus {
  const explicit = core?.healthStatus ?? connection?.healthStatus;
  if (explicit === 'healthy' || explicit === 'degraded' || explicit === 'unknown') {
    return explicit;
  }
  const healthy = core?.healthy ?? connection?.healthy;
  if (healthy === true) return 'healthy';
  if (healthy === false) return 'degraded';
  return 'unknown';
}

export function effectiveForwardingReady(
  core?: CoreOverview | null,
  connection?: ConnectionStatus | null,
): boolean | undefined {
  const explicit = core?.forwardingReady ?? connection?.forwardingReady;
  if (typeof explicit === 'boolean') return explicit;
  const status = resolveHealthStatus(core, connection);
  if (status === 'unknown') return undefined;
  return status === 'healthy';
}
