export const DEFAULT_SUBSCRIPTION_INTERVAL_SECS = 24 * 60 * 60;

export const subscriptionIntervalUnits = [
  { value: '3600', label: '小时' },
  { value: '60', label: '分钟' },
  { value: '1', label: '秒' },
  { value: '0', label: '手动更新' },
];

export function subscriptionIntervalFields(seconds: number) {
  if (seconds === 0) return { amount: undefined, unit: '0' };
  const unit = subscriptionIntervalUnits.find(option => option.value !== '0' && seconds % Number(option.value) === 0)?.value ?? '1';
  return { amount: seconds / Number(unit), unit };
}

export function describeSubscriptionInterval(seconds: number) {
  const { amount, unit } = subscriptionIntervalFields(seconds);
  const label = subscriptionIntervalUnits.find(option => option.value === unit)?.label;
  return amount === undefined ? '手动更新' : `每 ${amount} ${label}更新`;
}
