import type { ApplyOutcome, SubscriptionOptions } from '../types/domain';

export type ConfigFailurePhase =
  | 'download'
  | 'parse'
  | 'rule_set'
  | 'validation'
  | 'runtime_apply_rejected'
  | 'runtime_apply_unknown'
  | 'unknown';

export interface ConfigFailureInput {
  message?: string | null;
  phase?: string | null;
  rolledBack?: boolean | null;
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
    case 'runtime_apply_unknown':
      return phase;
    default:
      return null;
  }
}

export function formatConfigFailure(input: ConfigFailureInput): FormattedConfigFailure | null {
  const raw = input.message?.trim() ?? '';
  const explicitPhase = normalizePhase(input.phase);
  if (!raw && !explicitPhase && !input.status) return null;

  const rolledBack = input.rolledBack === true || /已恢复原配置|旧配置已保留|已回滚/.test(raw);
  const details = sanitizeTechnicalDetail(raw);

  // 1. Apply outcome unknown — never encourage automatic blind retry.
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
    };
  }

  // 2. Kernel component / IPC receive failure (e.g. Zero `Receive: Io (Component, Unknown)`).
  if (/Receive:\s*Io|Send:\s*Io|core IPC|connection closed/i.test(raw)) {
    return {
      phase: 'runtime_apply_rejected',
      chipLabel: rolledBack ? '应用失败 · 已回滚' : '应用失败',
      summary: rolledBack
        ? '内核组件接收数据失败，未能应用配置，已自动保留原配置。请查看内核日志后再重试。'
        : '内核组件接收数据失败，未能应用配置。请查看内核日志，再重试。',
      technicalDetails: details,
      isUnknown: false,
      rolledBack,
    };
  }

  // 3. Explicit kernel apply rejection.
  if (
    explicitPhase === 'runtime_apply_rejected'
    || input.status === 'failed'
    || /内核拒绝应用配置|未能应用配置/.test(raw)
  ) {
    return {
      phase: 'runtime_apply_rejected',
      chipLabel: rolledBack ? '应用失败 · 已回滚' : '应用失败',
      summary: rolledBack
        ? '订阅已获取，但内核未能应用新配置，已自动保留原配置。请查看内核日志后再重试。'
        : '内核未能应用配置，请查看内核日志后再重试。',
      technicalDetails: details,
      isUnknown: false,
      rolledBack,
    };
  }

  // 4. Rule-set refresh failure.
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

  // 5. HTTP status error during download.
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

  // 6. Download timeout / access policy / transport error.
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

  // 7. Parse or validation failure.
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
    rolledBack,
  };
}

export function formatSubscriptionFailure(
  sub: Pick<SubscriptionOptions, 'lastError' | 'lastErrorPhase' | 'lastErrorRolledBack'> | null | undefined,
): FormattedConfigFailure | null {
  if (!sub?.lastError) return null;
  return formatConfigFailure({
    message: sub.lastError,
    phase: sub.lastErrorPhase,
    rolledBack: sub.lastErrorRolledBack,
  });
}
