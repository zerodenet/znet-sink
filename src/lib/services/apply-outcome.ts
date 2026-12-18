import type { ApplyOutcome, ProxyConfig } from '../types/domain';
import { formatConfigFailure } from './config-errors';

export interface ApplyCheckError extends Error {
  applyOutcome?: ApplyOutcome;
  updatedConfig?: ProxyConfig;
  technicalDetails?: string | null;
  failurePhase?: string;
}

function outcomeFailurePhase(outcome: ApplyOutcome): string {
  if (outcome.status === 'unknown' || outcome.status === 'in-progress') {
    return 'runtime_apply_unknown';
  }
  if (outcome.runtimeRollbackStatus === 'failed') {
    return 'runtime_apply_rollback_failed';
  }
  if (outcome.runtimeRollbackStatus === 'unconfirmed') {
    return 'runtime_apply_rollback_unconfirmed';
  }
  if (outcome.retryable === false) {
    return 'runtime_apply_non_retryable';
  }
  return 'runtime_apply_rejected';
}

// Local saves can succeed while the kernel is offline. A rejected or
// unconfirmed apply must never reach a success toast or restart capture.
export function checkApply(
  outcome: ApplyOutcome | null | undefined,
  updatedConfig?: ProxyConfig,
): boolean {
  if (!outcome || outcome.status === 'not-submitted') return false;
  if (outcome.status === 'succeeded') return true;
  const rawMessage = outcome.message?.trim() ?? '';
  const phase = outcomeFailurePhase(outcome);
  const formatted = formatConfigFailure({
    message: rawMessage,
    status: outcome.status,
    phase,
    localRolledBack: outcome.localRolledBack,
    runtimeRollbackStatus: outcome.runtimeRollbackStatus,
    retryable: outcome.retryable,
  });
  if (
    formatted
    && (formatted.phase === 'runtime_apply_rollback_failed'
      || formatted.phase === 'runtime_apply_rollback_unconfirmed'
      || formatted.phase === 'runtime_apply_non_retryable'
      || /Receive:\s*Io|Send:\s*Io|core IPC|connection closed/i.test(rawMessage))
  ) {
    const error: ApplyCheckError = new Error(formatted.summary);
    error.applyOutcome = outcome;
    error.updatedConfig = updatedConfig;
    error.technicalDetails = formatted.technicalDetails ?? (rawMessage || null);
    error.failurePhase = formatted.phase;
    throw error;
  }
  const reason = outcome.status === 'failed' ? '内核拒绝应用配置' : '配置运行状态尚未确认';
  const error: ApplyCheckError = new Error(rawMessage ? `${reason}，${rawMessage}` : reason);
  error.applyOutcome = outcome;
  error.updatedConfig = updatedConfig;
  error.technicalDetails = rawMessage || null;
  error.failurePhase = formatted?.phase ?? phase;
  throw error;
}

export function selectionMessage(outcome: ApplyOutcome, name: string): string {
  return checkApply(outcome) ? `已启用 ${name}` : `已选择 ${name}，将在内核启动时应用`;
}
