import { SvelteSet } from 'svelte/reactivity';
import { isUnknownConfigApply } from './apply-outcome';

// A failed final write can leave no readable marker. A list read (or a
// remount) is not a receipt. Keep that additional guard for this session.
const uncertain = new SvelteSet<string>();
export function subscriptionUnconfirmed(id: string) {
  return uncertain.has(id);
}

export function recordSubscriptionError(id: string, cause: unknown) {
  if (!isUnknownConfigApply(cause)) return null;
  uncertain.add(id);
  const incomplete = '运行回执已返回，但订阅保存结果未能确认；不会自动重试';
  return (cause as { message?: string }).message === incomplete
    ? incomplete : '订阅结果未确认；请核对已保存配置和运行状态，不要重复提交。';
}
