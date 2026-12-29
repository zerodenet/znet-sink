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

export function sharedProbeSnapshot(): NodeScreenSnapshot {
  observedAt ||= Date.now();
  const scope = { profileId: 'fixture', configRevision: 1, coreInstanceId: 1 };
  const params = new URLSearchParams(location.search);
  if (params.has('long-exit')) {
    const exitTag = '🇯🇵 日本 SS [0x01] [IX]';
    const siblingTag = '🇯🇵 日本 SS [0x01] [Lite]';
    const groups = [
      { tag: 'AI Suite', kind: 'selector', selected: siblingTag, memberTags: ['节点选择', siblingTag, exitTag] },
      { tag: '节点选择', kind: 'selector', selected: exitTag, memberTags: [exitTag, siblingTag] },
    ].map(group => ({ ...group, id: { ...scope, tag: group.tag }, runtimeAvailable: true, available: true }));
    return {
      revision: 1, scope, sourceStatus: 'ready', groups, activeProbeJobs: [], probeMode: 'shared',
      sharedProbes: {
        coreInstanceId: 'kernel', configGeneration: '1', networkGeneration: '1', version: '1',
        actualTargets: { '节点选择': exitTag, [siblingTag]: siblingTag, [exitTag]: exitTag },
        decisions: [],
      },
      nodes: [
        { tag: '节点选择', protocol: 'selector', latencyMs: 146, udp: false },
        { tag: siblingTag, protocol: 'shadowsocks', latencyMs: 770, udp: true },
        { tag: exitTag, protocol: 'shadowsocks', latencyMs: 146, udp: true },
      ].map(({ tag, protocol, latencyMs, udp }) => {
        const samples = tag === '节点选择'
          ? [154, 152, 158, 150, 148, 153, 160, 155, 151, 149, 156, 152, null, 158, 154, 149, 151, 147, 149, 146]
          : [latencyMs];
        return {
          id: { ...scope, tag }, tag, protocol, udp,
          groupTags: ['AI Suite'], selectedIn: tag === siblingTag ? ['AI Suite'] : [],
          runtimeAvailable: true, actionValid: true, activeProbeJobIds: [],
          alive: true, latencyMs, lastObservedAtUnixMs: observedAt - 120_000,
          history: samples.map((sample, index) => ({
            scope, targetTag: tag, selectedTag: tag === '节点选择' ? exitTag : undefined,
            observedAtUnixMs: observedAt - 120_000 - (samples.length - 1 - index) * 60_000,
            latencyMs: sample ?? undefined, reachable: sample !== null,
            source: 'manual_outbound' as const, jobKind: 'outbound' as const,
          })),
        };
      }),
    };
  }
  const selected = recovered ? 'B' : 'A';
  const groups = [
    { tag: 'AI Suite', kind: 'selector', selected: 'A', memberTags: ['auto','A','B'] },
    { tag: 'auto', kind: 'url_test', selected, memberTags: ['A','B'] },
  ].map(group => ({ ...group, id: { ...scope, tag: group.tag }, runtimeAvailable: true, available: true }));
  return {
    revision: 1, scope, sourceStatus: 'ready', groups, activeProbeJobs: [], probeMode:'shared',
    sharedProbes: {
      coreInstanceId:'kernel',configGeneration:'1',networkGeneration:'1',version:recovered?'2':'1',
      actualTargets: {auto:selected, A:'A', B:'B'},
      decisions: [{
        policyTag:'auto', selected, previousSelected:'A',bestCandidate:selected, currentLatencyMs:150,
        bestLatencyMs:recovered?80:150,toleranceMs:50, reason:recovered?'better_beyond_tolerance':'within_tolerance',
        excluded:[{member:'C',reason:'expired'}],evaluatedAtUnixMs:observedAt,
      }],
    },
    nodes: ['auto','A','B'].map(tag => {
      const actual = tag==='auto'?selected:tag;
      const latencyMs = actual==='B'?80:150;
      const observedAtUnixMs = observedAt - (actual==='B'?0:120_000);
      return {
        id: {...scope,tag}, tag, protocol:tag==='auto'?'url_test':'vless',
        groupTags:['AI Suite'],selectedIn:[],runtimeAvailable:true,actionValid:true,activeProbeJobIds:[],
        alive:true,latencyMs,lastObservedAtUnixMs:observedAtUnixMs,
        history:[{scope,targetTag:tag,selectedTag:tag==='auto'?actual:undefined,observedAtUnixMs,
          latencyMs,reachable:true,source:'manual_outbound',jobKind:'outbound'}],
      };
    }),
  };
}
