import type { ApplyOutcome, RuntimeRollbackStatus, SubscriptionOptions } from '../types/domain';

export type ConfigFailurePhase =
  | 'download'
  | 'parse'
  | 'rule_set'
  | 'validation'
  | 'runtime_apply_rejected'
  | 'runtime_apply_rollback_failed'
  | 'runtime_apply_rollback_unconfirmed'
  | 'runtime_apply_non_retryable'
  | 'runtime_apply_unknown'
  | 'unknown';

export interface ConfigFailureInput {
  message?: string | null;
  phase?: string | null;
  rolledBack?: boolean | null;
  localRolledBack?: boolean | null;
  runtimeRollbackStatus?: RuntimeRollbackStatus | string | null;
  retryable?: boolean | null;
  status?: ApplyOutcome['status'] | string | null;
  code?: string | null;
}

export interface FormattedConfigFailure {
  phase: ConfigFailurePhase;
  chipLabel: string;
  summary: string;
  technicalDetails: string | null;
  isUnknown: boolean;
  rolledBack: boolean;
  localRolledBack?: boolean;
  runtimeRollbackStatus?: RuntimeRollbackStatus | null;
  retryable?: boolean | null;
  blocksAutoRetry?: boolean;
}

/**
 * Strip credentials, query tokens, and excess whitespace before exposing
 * diagnostic text inside a collapsible technical details block.
 */
export function sanitizeTechnicalDetail(raw: string | null | undefined): string | null {
  if (!raw) return null;
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const redacted = trimmed
    .replace(/(https?:\/\/)([^/\s@]+)@/gi, '$1***@')
    .replace(/(https?:\/\/[^\s?#]+)\?[^\s)]+/gi, '$1?[redacted]')
    .replace(/\b(Bearer|Token)\s+[A-Za-z0-9._~+/-]+=*/gi, '$1 [redacted]');
  return redacted.length > 420 ? `${redacted.slice(0, 420)}…` : redacted;
}

function normalizePhase(phase: string | null | undefined): ConfigFailurePhase | null {
  switch (phase) {
    case 'download':
    case 'parse':
    case 'rule_set':
    case 'validation':
    case 'runtime_apply_rejected':
    case 'runtime_apply_rollback_failed':
    case 'runtime_apply_rollback_unconfirmed':
    case 'runtime_apply_non_retryable':
    case 'runtime_apply_unknown':
      return phase;
    default:
      return null;
  }
}

function normalizeRollbackStatus(
  status: RuntimeRollbackStatus | string | null | undefined,
): RuntimeRollbackStatus | null {
  switch (status) {
    case 'not_needed':
    case 'restored':
    case 'failed':
    case 'unconfirmed':
    case 'unknown':
      return status;
    default:
      return null;
  }
}

export function formatConfigFailure(input: ConfigFailureInput): FormattedConfigFailure | null {
  const raw = input.message?.trim() ?? '';
  const explicitPhase = normalizePhase(input.phase);
  const runtimeRollback = normalizeRollbackStatus(input.runtimeRollbackStatus);
  const retryable = typeof input.retryable === 'boolean' ? input.retryable : null;
  if (!raw && !explicitPhase && !input.status && !runtimeRollback) return null;

  const localRolledBack =
    input.localRolledBack === true || /已恢复本地保存配置/.test(raw);
  const details = sanitizeTechnicalDetail(raw);

  // 1. Kernel runtime rollback explicitly failed — never claim runtime restored
  //    or invite blind resubmission, even when local DB reverted.
  if (
    explicitPhase === 'runtime_apply_rollback_failed'
    || runtimeRollback === 'failed'
    || /内核运行时回滚失败|proxy rollback failed|config_rollback_failed/i.test(raw)
  ) {
    return {
      phase: 'runtime_apply_rollback_failed',
      chipLabel: '回滚失败 · 需恢复',
      summary: localRolledBack
        ? '本地配置已恢复，但内核运行时回滚失败，当前运行态异常且不建议重复提交；请查看概览或重启内核恢复。'
        : '配置应用与内核运行时回滚均未成功，不建议重复提交；请查看概览或重启内核恢复。',
      technicalDetails: details,
      isUnknown: false,
      rolledBack: false,
      localRolledBack,
      runtimeRollbackStatus: 'failed',
      retryable: false,
      blocksAutoRetry: true,
    };
  }

  // 2. Kernel runtime rollback unconfirmed — pause auto-retry and direct to overview.
  if (
    explicitPhase === 'runtime_apply_rollback_unconfirmed'
    || runtimeRollback === 'unconfirmed'
    || /内核恢复结果尚无法确认|未能确认恢复原状态|config_rollback_unconfirmed/i.test(raw)
  ) {
    return {
      phase: 'runtime_apply_rollback_unconfirmed',
      chipLabel: '恢复待确认',
      summary: localRolledBack
        ? '本地配置已恢复，但内核恢复结果尚无法确认，暂不建议重复提交；请核对运行状态或重启内核。'
        : '配置应用失败，内核恢复结果尚无法确认，暂不建议重复提交；请核对运行状态或重启内核。',
      technicalDetails: details,
      isUnknown: true,
      rolledBack: false,
      localRolledBack,
      runtimeRollbackStatus: 'unconfirmed',
      retryable: false,
      blocksAutoRetry: true,
    };
  }

  // 3. Apply outcome unknown — never encourage automatic blind retry.
  if (
    explicitPhase === 'runtime_apply_unknown'
    || input.status === 'unknown'
    || input.status === 'in-progress'
    || input.code === 'config_apply_uncertain'
    || /未确认|结果未知|尚未确认|config_apply_uncertain/.test(raw)
  ) {
    return {
      phase: 'runtime_apply_unknown',
      chipLabel: '状态待确认',
      summary: '配置已保存，但内核应用结果尚未确认。请先核对当前运行状态，切勿重复提交。',
      technicalDetails: details,
      isUnknown: true,
      rolledBack: false,
      localRolledBack: false,
      runtimeRollbackStatus: runtimeRollback ?? 'unconfirmed',
      retryable: false,
      blocksAutoRetry: true,
    };
  }

  // 4. Kernel explicitly reported non-retryable (e.g. pending cleanup or prior impairment).
  if (explicitPhase === 'runtime_apply_non_retryable' || retryable === false) {
    return {
      phase: 'runtime_apply_non_retryable',
      chipLabel: '应用失败 · 暂不可重试',
      summary: localRolledBack
        ? '本地配置已恢复，但内核当前不具备安全重试条件；请先检查运行状态或等待恢复完成后再试。'
        : '内核未能应用配置，且当前不具备安全重试条件；请先检查运行状态或重启内核恢复。',
      technicalDetails: details,
      isUnknown: false,
      rolledBack: false,
      localRolledBack,
      runtimeRollbackStatus: runtimeRollback,
      retryable: false,
      blocksAutoRetry: true,
    };
  }

  // Only treat runtime rollback as confirmed when explicitly proven (`restored`
  // or `not_needed`) or carried by legacy `rolledBack: true` without conflicting
  // `runtimeRollbackStatus: 'unknown'`.
  const runtimeConfirmedRestored =
    runtimeRollback === 'restored'
    || (runtimeRollback === null && (input.rolledBack === true || /已恢复原配置|旧配置已保留|已回滚/.test(raw)));
  const runtimeUntouched = runtimeRollback === 'not_needed';
  const rolledBack = runtimeConfirmedRestored || runtimeUntouched;

  // 5. Kernel component / IPC receive failure (e.g. Zero `Receive: Io (Component, Unknown)`).
  if (/Receive:\s*Io|Send:\s*Io|core IPC|connection closed/i.test(raw)) {
    return {
      phase: 'runtime_apply_rejected',
      chipLabel: runtimeConfirmedRestored
        ? '应用失败 · 已回滚'
        : runtimeUntouched
          ? '未生效 · 原配置未变'
          : localRolledBack
            ? '应用失败 · 恢复待确认'
            : '应用失败',
      summary: runtimeConfirmedRestored
        ? '内核组件接收数据失败，未能应用配置，本地与内核均已恢复原配置。请查看内核日志后再重试。'
        : runtimeUntouched
          ? '内核组件接收数据失败，新配置未生效，原运行状态未受影响。请查看内核日志后再重试。'
          : localRolledBack
            ? '内核组件接收数据失败，本地配置已恢复，但未能确认内核运行时恢复状态；请核对概览或日志。'
            : '内核组件接收数据失败，未能应用配置。请查看内核日志，再重试。',
      technicalDetails: details,
      isUnknown: !rolledBack && localRolledBack,
      rolledBack,
      localRolledBack,
      runtimeRollbackStatus: runtimeRollback,
      retryable,
      blocksAutoRetry: false,
    };
  }

  // 6. Explicit kernel apply rejection.
  if (
    explicitPhase === 'runtime_apply_rejected'
    || input.status === 'failed'
    || /内核拒绝应用配置|未能应用配置/.test(raw)
  ) {
    if (runtimeUntouched) {
      return {
        phase: 'runtime_apply_rejected',
        chipLabel: '未生效 · 原配置未变',
        summary: '新配置未通过内核校验，原运行状态未受影响，本地已保留原配置；可修改后重试。',
        technicalDetails: details,
        isUnknown: false,
        rolledBack: true,
        localRolledBack: localRolledBack || true,
        runtimeRollbackStatus: 'not_needed',
        retryable: retryable ?? true,
        blocksAutoRetry: false,
      };
    }
    if (runtimeConfirmedRestored) {
      return {
        phase: 'runtime_apply_rejected',
        chipLabel: '应用失败 · 已回滚',
        summary: '订阅已获取，但内核未能应用新配置，本地与内核均已确认恢复原配置。请查看内核日志后再重试。',
        technicalDetails: details,
        isUnknown: false,
        rolledBack: true,
        localRolledBack: localRolledBack || true,
        runtimeRollbackStatus: runtimeRollback ?? 'restored',
        retryable: retryable ?? true,
        blocksAutoRetry: false,
      };
    }
    return {
      phase: 'runtime_apply_rejected',
      chipLabel: localRolledBack ? '应用失败 · 恢复待确认' : '应用失败',
      summary: localRolledBack
        ? '新配置未能应用，本地配置已恢复，但未能确认内核运行时恢复状态；请查看概览或内核日志确认。'
        : '内核未能应用配置，请查看概览或内核日志确认当前运行状态。',
      technicalDetails: details,
      isUnknown: localRolledBack,
      rolledBack: false,
      localRolledBack,
      runtimeRollbackStatus: runtimeRollback ?? 'unknown',
      retryable,
      blocksAutoRetry: false,
    };
  }

  // 7. Rule-set refresh failure.
  if (explicitPhase === 'rule_set' || /rule set|规则集/.test(raw)) {
    return {
      phase: 'rule_set',
      chipLabel: '规则集异常',
      summary: '订阅主内容已检查，但部分规则集更新失败，已有规则集缓存已保留。',
      technicalDetails: details,
      isUnknown: false,
      rolledBack: false,
    };
  }

  // 8. HTTP status error during download.
  const httpStatus = /(?:subscription|rule set [^ ]+)?\s*server returned HTTP (\d{3})/i.exec(raw)
    ?? /\bHTTP\s+(\d{3})\b/.exec(raw);
  if (httpStatus) {
    return {
      phase: 'download',
      chipLabel: '更新失败',
      summary: `订阅源返回 HTTP ${httpStatus[1]}，未能拉取新内容，旧配置已保留。`,
      technicalDetails: details,
      isUnknown: false,
      rolledBack: false,
    };
  }

  // 9. Download timeout / access policy / transport error.
  if (/超时|timeout|timed out|Deadline/i.test(raw)) {
    return {
      phase: 'download',
      chipLabel: '更新失败',
      summary: '订阅源读取超时，旧配置已保留，请检查网络连接后重试。',
      technicalDetails: details,
      isUnknown: false,
      rolledBack: false,
    };
  }
  if (/访问策略拒绝|PermissionDenied|not allowed/i.test(raw)) {
    return {
      phase: 'download',
      chipLabel: '更新失败',
      summary: '订阅源读取被访问策略拒绝，请检查地址与访问权限。',
      technicalDetails: details,
      isUnknown: false,
      rolledBack: false,
    };
  }
  if (/条件请求记录|本地存储/.test(raw)) {
    return {
      phase: 'download',
      chipLabel: '更新失败',
      summary: '条件同步记录不可用，请核对本地存储，已有配置已保留。',
      technicalDetails: details,
      isUnknown: false,
      rolledBack: false,
    };
  }
  if (explicitPhase === 'download') {
    return {
      phase: 'download',
      chipLabel: '更新失败',
      summary: '订阅下载失败，旧配置已保留，请检查订阅地址与网络连接。',
      technicalDetails: details,
      isUnknown: false,
      rolledBack: false,
    };
  }

  // 10. Parse or validation failure.
  if (
    explicitPhase === 'parse'
    || explicitPhase === 'validation'
    || /校验|解析|UTF-8|Clash YAML|did not match|invalid JSON/i.test(raw)
  ) {
    return {
      phase: explicitPhase ?? 'parse',
      chipLabel: '校验失败',
      summary: '订阅内容解析或校验未通过，旧配置已保留，请检查订阅格式。',
      technicalDetails: details,
      isUnknown: false,
      rolledBack: false,
    };
  }

  return {
    phase: 'unknown',
    chipLabel: '更新失败',
    summary: '订阅更新失败，请检查订阅地址和内核日志。',
    technicalDetails: details,
    isUnknown: false,
    rolledBack: false,
  };
}

export function formatSubscriptionFailure(
  sub:
    | Pick<
        SubscriptionOptions,
        | 'lastError'
        | 'lastErrorPhase'
        | 'lastErrorRolledBack'
        | 'lastErrorLocalRolledBack'
        | 'lastErrorRuntimeRollbackStatus'
        | 'lastErrorRetryable'
      >
    | null
    | undefined,
): FormattedConfigFailure | null {
  if (!sub?.lastError && !sub?.lastErrorPhase) return null;
  return formatConfigFailure({
    message: sub.lastError,
    phase: sub.lastErrorPhase,
    rolledBack: sub.lastErrorRolledBack,
    localRolledBack: sub.lastErrorLocalRolledBack,
    runtimeRollbackStatus: sub.lastErrorRuntimeRollbackStatus,
    retryable: sub.lastErrorRetryable,
  });
}
