import type { RouteRuleRow, UserRuleSet } from '$lib/types/domain';
import type { MobileRuleItem } from './demo-data';

/** Describe explicit client rule bindings, not a prediction of effective routing. */
export function projectRuleSetPreviews(
  ruleSets: readonly UserRuleSet[],
  routes: readonly RouteRuleRow[],
): MobileRuleItem[] {
  const actionsByTag = new Map<string, Set<string>>();
  for (const row of routes) {
    if (!row.enabled) continue;
    const condition = row.rule.condition as { type?: unknown; tag?: unknown } | undefined;
    const action = row.rule.action as { type?: unknown } | undefined;
    if (condition?.type !== 'rule_set' || typeof condition.tag !== 'string') continue;
    let actions = actionsByTag.get(condition.tag);
    if (!actions) actionsByTag.set(condition.tag, actions = new Set());
    actions.add(typeof action?.type === 'string' ? action.type : 'unknown');
  }
  return ruleSets.slice(0, 60).map((ruleSet) => {
    const actions = actionsByTag.get(ruleSet.tag);
    const policy = actions?.size === 1 && actions.has('direct') ? 'direct'
      : actions?.size === 1 && actions.has('reject') ? 'reject' : 'auto';
    return {
      id: ruleSet.tag, type: 'RULE-SET', match: ruleSet.name, policy,
      outbound: policy === 'direct' ? '直连' : policy === 'reject' ? '拒绝' : '未确认',
      hitCount: ruleSet.entryCount ?? 0,
    };
  });
}
