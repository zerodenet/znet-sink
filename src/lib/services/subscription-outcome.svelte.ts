import { SvelteSet } from 'svelte/reactivity';
import { isUnknownConfigApply } from './apply-outcome';
import { inspectProfileOperation, isBlockedByUnconfirmedRow, profileWriteUnconfirmed } from './config';
import type { SubscriptionOptions } from '../types/domain';
import { subscriptionFailureSummary } from '../features/mobile/subscription-usage';

export function subscriptionHistory(sub?: SubscriptionOptions | null) {
  if (sub?.lastErrorReason === 'unknown') {
    return { unknown: true, message: '订阅结果未确认；请先核对已保存材料与运行状态，不要重复提交。' };
  }
  return subscriptionFailureSummary(sub?.lastError);
}

// A failed final write can leave no readable marker. A list read (or a
// remount) is not a receipt. Keep that additional guard for this session.
const uncertain = new SvelteSet<string>();
let selectionUnknown = $state(false);

export function selectionUnconfirmed() {
  return selectionUnknown;
}

export async function inspectSelectionFailure() {
  const status = await inspectProfileOperation(null);
  if (status === null) return null;
  const labels = {
    pending: '宿主尚无终态', committed: '选择已写入，发布未确认', published: '宿主已发布，原回执未收到',
    failed: '宿主记录操作失败', unknown: '无法确认原操作结果',
  };
  return labels[status] + '。请核对配置和运行状态，不要重复提交。';
}

export function selectionFailure(cause: unknown) {
  const code = (cause as { code?: string } | null)?.code;
  if (isBlockedByUnconfirmedRow(cause) || code === 'invalid_argument' || code === 'conflict' || code === 'not_found' || code === 'config_apply_failed') {
    return '配置已变化或未能应用，请重新核对。';
  }
  selectionUnknown = true;
  return '配置选择结果未确认，请刷新列表核对，不要重复提交。';
}

export function subscriptionUnconfirmed(id: string) {
  return uncertain.has(id) || profileWriteUnconfirmed(id);
}

export function recordSubscriptionError(id: string, cause: unknown) {
  if (!isUnknownConfigApply(cause)) return null;
  uncertain.add(id);
  const incomplete = '运行回执已返回，但订阅保存结果未能确认；不会自动重试';
  return (cause as { details?: { reason?: string } }).details?.reason === 'subscription_finalize_failed'
    ? incomplete : '订阅结果未确认；请核对已保存配置和运行状态，不要重复提交。';
}
