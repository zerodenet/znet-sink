import type { NodeScreenSnapshot } from '../../src/lib/types/gui-api';

let observedAt = 0;
let recovered = false;
window.addEventListener('fixture-node-recovered', () => { recovered = true; });

// A fixed observation time is intentional: reading a snapshot is not a probe.
export function nodeRecoverySnapshot(): NodeScreenSnapshot {
  observedAt ||= Date.now();
  const scope = { profileId: 'fixture', configRevision: 1, coreInstanceId: 1 };
  const params = new URLSearchParams(location.search);
  const directSuccess = params.has('direct-success');
  const groups = [
    { tag: 'proxy', kind: 'selector', selected: 'auto', memberTags: ['auto', 'node-a'] },
    { tag: 'auto', kind: 'url_test', selected: 'node-a', memberTags: ['node-a'] },
  ].map(group => ({ ...group, id: { ...scope, tag: group.tag }, runtimeAvailable: true, available: true }));
  return { revision: recovered ? 2 : 1, scope, sourceStatus: 'ready', groups, activeProbeJobs: [],
    nodes: ['auto', 'node-a'].map(tag => ({
      id: { profileId: 'fixture', configRevision: 1, tag }, tag,
      protocol: tag === 'auto' ? 'url_test' : 'shadowsocks',
      groupTags: tag === 'auto' ? ['proxy'] : ['proxy', 'auto'],
      selectedIn: tag === 'auto' ? ['proxy'] : ['auto'],
      runtimeAvailable: true, actionValid: true, activeProbeJobIds: [], history: [],
      alive: tag === 'auto' ? directSuccess : recovered,
      latencyMs: tag === 'auto' ? directSuccess ? 139 : undefined : recovered ? 180 : undefined,
      lastObservedAtUnixMs: tag === 'auto' ? observedAt : recovered ? observedAt + 60_000 : observedAt - 1_000,
      lastObservationSource: tag === 'auto' ? 'manual_outbound' : 'scheduled_policy',
    })),
  };
}
