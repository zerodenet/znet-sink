import type { ProbeDecision } from '$lib/types/gui-api';

const reasons: Record<string, string> = {
  initial: '首次选择',
  current_unhealthy: '原出口不可用',
  better_beyond_tolerance: '延迟改善超过容差，已切换',
  awaiting_current: '等待当前出口的测速结果',
  within_tolerance: '延迟差未超过容差，保留当前出口',
  no_healthy_member: '暂无可用候选',
};
const exclusions: Record<string, string> = {
  unavailable: '暂不可用',
  expired: '测速已过期',
  failed: '测速失败',
  no_matching_path_sample: '当前路径暂无测量',
};

/** The two latencies describe the comparison before a possible switch. */
export function decisionText(d: ProbeDecision): string {
  const parts = ['当前出口 ' + d.selected];
  if (d.previousSelected && d.previousSelected !== d.selected) {
    const latency = d.currentLatencyMs == null ? '' : ' ' + d.currentLatencyMs + ' ms';
    parts.push('原出口 ' + d.previousSelected + latency);
  }
  if (d.bestCandidate) {
    parts.push('最快可用 ' + d.bestCandidate + (d.bestLatencyMs != null ? ' ' + d.bestLatencyMs + ' ms' : ''));
  }
  if (d.currentLatencyMs != null && d.bestLatencyMs != null) {
    parts.push('相差 ' + Math.abs(d.currentLatencyMs - d.bestLatencyMs) + ' ms');
  }
  parts.push('容差 ' + d.toleranceMs + ' ms', reasons[d.reason] ?? '内核已评估');
  return parts.join(' · ');
}

export function exclusionText(d: ProbeDecision): string {
  return d.excluded.map(e => e.member + ' ' + (exclusions[e.reason] ?? '未参与比较')).join('、');
}
