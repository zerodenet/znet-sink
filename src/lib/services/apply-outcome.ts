import type { ApplyOutcome } from '../types/domain';

// Local saves can succeed while the kernel is offline. A rejected or
// unconfirmed apply must never reach a success toast or restart capture.
export function checkApply(outcome: ApplyOutcome | null | undefined): boolean {
  if (!outcome || outcome.status === 'not-submitted') return false;
  if (outcome.status === 'succeeded') return true;
  const reason = outcome.status === 'failed' ? '内核拒绝应用配置' : '配置运行状态尚未确认';
  throw new Error(outcome.message ? `${reason}，${outcome.message}` : reason);
}

export function selectionMessage(outcome: ApplyOutcome, name: string): string {
  return checkApply(outcome) ? `已启用 ${name}` : `已选择 ${name}，将在内核启动时应用`;
}
