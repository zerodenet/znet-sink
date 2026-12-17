import type { ApplyOutcome, ProxyConfig } from '../types/domain';
import { formatConfigFailure } from './config-errors';

export interface ApplyCheckError extends Error {
  applyOutcome?: ApplyOutcome;
  updatedConfig?: ProxyConfig;
  technicalDetails?: string | null;
  failurePhase?: string;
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
  if (/Receive:\s*Io|Send:\s*Io|core IPC|connection closed/i.test(rawMessage)) {
    const formatted = formatConfigFailure({
      message: rawMessage,
      status: outcome.status,
      phase: outcome.status === 'failed' ? 'runtime_apply_rejected' : 'runtime_apply_unknown',
    });
    const error: ApplyCheckError = new Error(
      formatted?.summary ?? '内核组件接收数据失败，未能应用配置。请查看内核日志，再重试。',
    );
    error.applyOutcome = outcome;
    error.updatedConfig = updatedConfig;
    error.technicalDetails = formatted?.technicalDetails ?? rawMessage;
    error.failurePhase = formatted?.phase;
    throw error;
  }
  const reason = outcome.status === 'failed' ? '内核拒绝应用配置' : '配置运行状态尚未确认';
  const error: ApplyCheckError = new Error(rawMessage ? `${reason}，${rawMessage}` : reason);
  error.applyOutcome = outcome;
  error.updatedConfig = updatedConfig;
  error.technicalDetails = rawMessage || null;
  error.failurePhase = outcome.status === 'failed' ? 'runtime_apply_rejected' : 'runtime_apply_unknown';
  throw error;
}

export function selectionMessage(outcome: ApplyOutcome, name: string): string {
  return checkApply(outcome) ? `已启用 ${name}` : `已选择 ${name}，将在内核启动时应用`;
}
