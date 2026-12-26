import assert from 'node:assert/strict';
import { test } from 'node:test';
import { formatOverviewBytes, formatOverviewSpeed, overviewTrafficTotals } from '../src/lib/services/overview-traffic.ts';
import { flagTextParts } from '../src/lib/services/flag-text.ts';
import {
  buildOverview,
  capturePresentation,
  extractOutboundEndpointMetadata,
  loadOutboundEndpointMetadata,
  trafficUnavailableReason,
  presentTrafficObservation,
  formatUptime,
} from '../src/lib/components/overview/model.ts';
import { mapConnectionStatus, mapCoreOverview } from '../src/lib/services/core.ts';
import { ForegroundRecovery } from '../src/lib/services/foreground-recovery.ts';
import {
  DEFAULT_OVERVIEW_WIDGETS,
  pluginOverviewWidgetId,
  pluginWidgetMetaList,
  resolveOverviewWidgets,
  buildOverviewPagesPatch,
} from '../src/lib/features/overview-widgets/registry.ts';
import {
  summarizeOutboundConnections,
  summarizeDnsOutcomes,
  rankSessionTraffic,
  buildNodeLatencySpread,
  buildSparklinePaths,
} from '../src/lib/features/overview-widgets/metrics.ts';
const now = 1000000;
const baseline = () => ({
  now,
  connectionAt: now,
  connectionError: null,
  connection: {
    processState: 'running',
    coreAvailable: true,
    healthy: true,
    healthStatus: 'healthy',
    forwardingReady: true,
    systemProxyEnabled: false,
    processPid: 42,
  },
  tun: null,
  tunError: null,
  core: null,
  selfTest: null,
  selfTestAt: 0,
  mode: null,
  groups: [],
});
test('nested selections display the confirmed path and the selected leaf probe', () => {
  const groups = [
    {name:'Proxy',kind:'selector',selected:'Auto',outbounds:[{tag:'Auto'}]},
    {name:'Auto',kind:'urltest',selected:'US',outbounds:[{tag:'US',alive:true,delayMs:441,lastCheckedUnixMs:now},{tag:'Japan',alive:true,delayMs:1,lastCheckedUnixMs:now}]},
  ];
  let model = buildOverview({...baseline(),groups});
  assert.equal(model.groups[0].selectedTag,'Auto');
  assert.equal(model.groups[0].selectionLabel,'Auto → US');
  assert.equal(model.groups[0].delay,'441 ms');
  assert.equal(model.groups[0].options[0].label,'Auto → US · 441 ms');
  groups[1].outbounds[0].alive = false;
  model = buildOverview({...baseline(),groups});
  assert.equal(model.groups[0].failed,true);
  assert.equal(model.groups[0].delay,'—');
  groups[1].outbounds[0].lastCheckedUnixMs = now - 400000;
  model = buildOverview({...baseline(),groups});
  assert.equal(model.groups[0].failed,false);
  assert.equal(model.groups[0].delay,'—');
});
test('missing members, cycles and multi-exit groups never invent a leaf probe', () => {
  for (const child of [
    {name:'Auto',kind:'urltest',selected:'missing',outbounds:[]},
    {name:'Auto',kind:'selector',selected:'Proxy',outbounds:[{tag:'Proxy'}]},
    {name:'Auto',kind:'loadbalance',selected:'US',outbounds:[{tag:'US',alive:true,delayMs:1,lastCheckedUnixMs:now}]},
  ]) {
    const groups=[{name:'Proxy',kind:'selector',selected:'Auto',outbounds:[{tag:'Auto'}]},child];
    const model=buildOverview({...baseline(),groups});
    assert.equal(model.groups[0].delay,'—');
    assert.equal(model.groups[0].failed,false);
  }
});
test('process existence alone never reports control-plane readiness', () => {
  const input = baseline(); input.connection.coreAvailable = false;
  const model = buildOverview(input);
  assert.equal(model.ready, false);
  assert.equal(model.tone, 'error');
  assert.match(model.findings[0].title, /控制接口未就绪/);
});
test('old or failed snapshots never label retained proxy state as confirmed', () => {
  for (const patch of [{ connectionAt: now - 16000 }, { connectionError: 'IPC disconnected' }]) {
    const input = { ...baseline(), ...patch };
    input.connection.systemProxyEnabled = true;
    const model = buildOverview(input);
    assert.equal(model.ready, false); assert.equal(model.proxy, '状态待确认');
  }
});
test('actual OS proxy status is displayed separately from managed ownership', () => {
  const model=buildOverview({...baseline(),connection:{...baseline().connection,systemProxyEnabled:false,systemProxyActualEnabled:true}});
  assert.equal(model.proxy,'已开启');
  assert.ok(model.findings.some(f=>f.title==='系统代理仍在开启' && f.target==='network'));
});
test('unhealthy tun and desired versus observed mismatch are actionable', () => {
  for (const tun of [{ enabled: true, healthy: false }, { desiredEnabled: true, enabled: false }]) {
    const model = buildOverview({ ...baseline(), tun });
    assert.equal(model.tone, 'error'); assert.equal(model.findings[0].target, 'tun');
  }
});
test('dns interception disabled does not imply broken dns or fake-ip', () => {
  const model = buildOverview({ ...baseline(), tun: { enabled: true, healthy: true, supported: true, dnsHijack: false } });
  assert.equal(model.tone, 'good'); assert.equal(model.dns, '不拦截 · 跟随系统 DNS');
});
test('old probes are not current failures and stopped core exposes no active choice', () => {
  const groups = [{ name: 'auto', selected: 'node-a', outbounds: [{ tag: 'node-a', alive: false, lastCheckedUnixMs: now - 400000 }] }];
  const model = buildOverview({ ...baseline(), groups });
  assert.equal(model.groups[0].failed, false); assert.equal(model.findings.length, 0);
  const stopped = buildOverview({ ...baseline(), groups, connection: { processState: 'stopped', coreAvailable: false } });
  assert.equal(stopped.groups[0].selected, '待内核确认');
});
test('recent selected-node failures are prioritised without inventing a global active node', () => {
  const groups = ['one', 'two'].map((name, i) => ({ name, selected: `node-${i}`, outbounds: [{ tag: `node-${i}`, alive: i === 0, lastCheckedUnixMs: now, delayMs: 10 }] }));
  const model = buildOverview({ ...baseline(), groups });
  assert.equal(model.groups[0].name, 'two');
  assert.equal(model.findings[0].target, 'nodes');
  assert.equal(model.groups.length, 2);
});
test('stale self-test failures retain their timestamp without overriding current health', () => {
  const selfTest = { checks: [], blockingIssues: ['old failure'] };
  const model = buildOverview({ ...baseline(), selfTest, selfTestAt: now - 61000 });
  assert.equal(model.selfTestStale, true); assert.equal(model.tone, 'good');
});

test('missing or expired self test never claims it passed', () => {
  assert.equal(buildOverview(baseline()).selfTestPassed, false);
  const selfTest = { ready: true, checks: [{status:'pass'}], blockingIssues: [] };
  assert.equal(buildOverview({ ...baseline(), selfTest, selfTestAt: now }).selfTestPassed, true);
  assert.equal(buildOverview({ ...baseline(), selfTest, selfTestAt: now - 61000 }).selfTestPassed, false);
});
test('selector members alone are manually switchable and stale latency is not repeated in options', () => {
  const groups = ['selector','urltest'].map((kind) => ({name:kind,kind,selected:'n',outbounds:[{tag:'n',alive:true,delayMs:42,lastCheckedUnixMs:now-400000}]}));
  const model = buildOverview({...baseline(),groups});
  assert.equal(model.groups[0].switchable,true); assert.equal(model.groups[1].switchable,false);
  assert.equal(model.groups[0].options[0].label,'n · 待探测');
});
test('failed policy reads stay actionable while age-only refreshes stay neutral', () => {
  const groups = [{name:'p',kind:'selector',selected:'n',outbounds:[{tag:'n',alive:true,delayMs:42,lastCheckedUnixMs:now}]}];
  const failed=buildOverview({...baseline(),groups,groupsAt:now,groupsError:'IPC timeout'});
  assert.equal(failed.ready,true); assert.equal(failed.groupsReady,false);
  assert.equal(failed.groups[0].selectedTag,''); assert.equal(failed.groups[0].delay,'—');
  assert.ok(failed.findings.some(finding=>finding.target==='nodes'));

  const selfTest = { ready:true,checks:[{status:'pass'}],blockingIssues:[] };
  const pending=buildOverview({...baseline(),groups,groupsAt:now-16000,selfTest,selfTestAt:now});
  assert.equal(pending.ready,true); assert.equal(pending.groupsReady,false); assert.equal(pending.groupsPending,true);
  assert.equal(pending.groups[0].selectedTag,''); assert.equal(pending.groups[0].delay,'—');
  assert.equal(pending.findings.some(finding=>finding.target==='nodes'),false);
  assert.equal(pending.tone,'neutral'); assert.equal(pending.selfTestPassed,false);
});

test('Lite shares the professional freshness, partial capture and cleanup semantics', () => {
  for (const proxy of [false, true]) for (const enabled of [false, true]) for (const desired of [false, true]) {
    const input = { ...baseline(), connection: { ...baseline().connection, systemProxyEnabled: proxy }, tun: { enabled, desiredEnabled: desired, healthy: true, supported: true, autoRoute: true } };
    const model = buildOverview(input);
    const lite = capturePresentation(model, proxy, enabled, desired, false);
    assert.equal(lite.powerOn, proxy || enabled || desired);
    assert.equal(lite.healthy, (proxy || enabled) && (!desired || enabled));
    const stale = buildOverview({ ...input, connectionAt: now - 16000 });
    assert.equal(capturePresentation(stale, proxy, enabled, desired, false).healthy, false);
    assert.equal(capturePresentation(stale, proxy, enabled, desired, false).label, '运行状态待确认');
    assert.equal(capturePresentation(stale, proxy, enabled, desired, false).powerOn, lite.powerOn);
  }
});

test('TUN failure never becomes a healthy Lite power indication', () => {
  const model = buildOverview({ ...baseline(), tun: { enabled: true, healthy: false, lastError: 'route failed' } });
  const lite = capturePresentation(model, true, true, true, false);
  assert.equal(lite.healthy, false); assert.equal(lite.powerOn, true);
  assert.equal(lite.label, 'TUN 运行异常'); assert.equal(lite.warning, true);
});

test('both overview modes share one traffic availability boundary', () => {
  const model = buildOverview(baseline());
  assert.equal(trafficUnavailableReason(model, true, now, true, now), null);
  assert.equal(trafficUnavailableReason(model, true, now - 11000, true, now), '流量采样已过期，等待恢复');
  assert.equal(trafficUnavailableReason(model, true, 0, true, now), '等待第一份流量采样');
  assert.equal(trafficUnavailableReason(model, true, now, false, now), '正在建立流量采样基线');
  assert.equal(trafficUnavailableReason(model, false, now, true, now), '内核不支持流量查询');
  assert.equal(trafficUnavailableReason(buildOverview({ ...baseline(), connectionAt: 0 }), true, now, true, now), '内核未就绪，暂停展示实时速率');
});


test('uptime advances in seconds, carries units and keeps the process start across observations', () => {
  for (const [ms, expected] of [[-1000,'0 秒'],[999,'0 秒'],[1000,'1 秒'],[59999,'59 秒'],[60000,'1 分 0 秒'],[3599999,'59 分 59 秒'],[3600000,'1 小时 0 分 0 秒'],[90061000,'1 天 1 小时 1 分 1 秒'],[NaN,'—']]) assert.equal(formatUptime(ms),expected);
  const input = baseline(); input.connection.startedAtUnixMs = now - 59999;
  assert.equal(buildOverview(input).uptime, '59 秒');
  assert.equal(buildOverview({...input, now:now+1000}).uptime, '1 分 0 秒');
  assert.equal(buildOverview({...input, connectionAt:now+1000, now:now+1000}).uptime, '1 分 0 秒');
  assert.equal(buildOverview({...input, connection:{processState:'stopped'}}).uptime, '—');
});

test('address preference permits either usable family without duplicate capability warnings', () => {
  for (const policy of ['prefer_ipv4', 'prefer_ipv6', undefined]) {
    for (const [ipv4, ipv6, summary] of [['available','unavailable','IPv4 出口可用'], ['unavailable','available','IPv6 出口可用'], ['available','available','IPv4 / IPv6 出口可用']]) {
      const tun = { enabled:true, healthy:true, supported:true, dualStack:true, addressFamilyPolicy:policy, ipv4Egress:{availability:ipv4}, ipv6Egress:{availability:ipv6} };
      const model = buildOverview({...baseline(), tun});
      assert.equal(model.tone, 'good'); assert.deepEqual(model.findings, []);
      assert.equal(model.egress.summary, summary);
      assert.equal(capturePresentation(model, true, true, true, false).healthy, true);
      if (ipv6 === 'unavailable') assert.equal(model.ipv6, '不可用', 'keep the factual capability in details');
    }
  }
});

test('required or completely missing egress remains actionable in both modes', () => {
  for (const [policy, dualStack, ipv4, ipv6] of [['ipv4_only',true,'unavailable','available'], ['ipv6_only',true,'available','unavailable'], ['ipv6_only',false,'available','available'], ['prefer_ipv4',true,'unavailable','unavailable'], ['prefer_ipv6',false,'unavailable','available']]) {
    const model = buildOverview({...baseline(), tun:{enabled:true,healthy:true,supported:true,dualStack,addressFamilyPolicy:policy,ipv4Egress:{availability:ipv4},ipv6Egress:{availability:ipv6}}});
    assert.equal(model.findings.length, 1); assert.equal(model.findings[0].target, 'tun');
    assert.equal(model.egress.summary, '没有可用出口');
    const lite = capturePresentation(model, true, true, true, false);
    assert.equal(lite.healthy, false); assert.equal(lite.label, 'TUN 运行异常');
  }
});

test('optional, unknown, stopped and stale egress do not invent required-family failures', () => {
  const tun = {enabled:true,healthy:true,supported:true,dualStack:true,addressFamilyPolicy:'ipv4_only',ipv4Egress:{availability:'available'},ipv6Egress:{availability:'unavailable'}};
  assert.equal(buildOverview({...baseline(),tun}).egress.summary,'IPv4 出口可用');
  const unknown = {...tun, ipv4Egress:{availability:'unknown'}};
  assert.equal(buildOverview({...baseline(),tun:unknown}).egress.summary,'出口状态待确认');
  assert.equal(buildOverview({...baseline(),tun:unknown}).findings.length,0);
  const missing = {...tun,ipv4Egress:{availability:'unavailable'}};
  assert.equal(buildOverview({...baseline(),tun:{...missing,enabled:false}}).findings.length,0);
  assert.equal(buildOverview({...baseline(),connectionAt:now-16000,tun:missing}).findings.some(f=>f.target==='tun'),false);
  const unhealthy = buildOverview({...baseline(),tun:{...missing,healthy:false,lastError:'路由恢复失败'}});
  assert.equal(unhealthy.findings.length,1); assert.equal(unhealthy.findings[0].detail,'路由恢复失败');
});


test('stopped TUN cleanup errors stay visible in both overview modes', () => {
  const model = buildOverview({...baseline(), tun:{enabled:false,desiredEnabled:false,supported:true,healthy:false,lastError:'route cleanup failed'}});
  assert.equal(model.tunLabel, '已停止 · 待处理');
  assert.equal(model.findings[0].detail, 'route cleanup failed');
  const lite = capturePresentation(model,false,false,false,false);
  assert.equal(lite.failed,true);
  assert.equal(lite.warning,true);
  assert.equal(lite.label,'TUN 停止后仍有错误');
});


test('TUN-only capture suppresses only the obsolete disabled-proxy warning', () => {
  const legacy = 'system proxy is disabled; call gui_connect during self-test';
  const input = {...baseline(), tun: { enabled:true, healthy:true, autoRoute:true }, selfTestAt:now, selfTest: { ready:true, blockingIssues:[], checks:[{key:'systemProxy',status:'warn',message:legacy}] }};
  assert.equal(buildOverview(input).findings.length, 0);
  assert.equal(buildOverview({...input, tun:{...input.tun,healthy:false}}).findings.some(f=>f.detail===legacy),true);
  assert.equal(buildOverview({...input, tun:{...input.tun,autoRoute:false}}).findings.some(f=>f.detail===legacy),true);
  const mismatch = {...input,selfTest:{...input.selfTest,checks:[{key:'systemProxy',status:'warn',message:'wrong endpoint'}]}};
  assert.equal(buildOverview(mismatch).findings.some(f=>f.detail==='wrong endpoint'),true);
  const failedDns=buildOverview({...input,tun:{...input.tun,hostDns:{state:'error',error:'DNS guardian failed'}}});
  assert.equal(failedDns.findings.some(f=>f.target==='dns' && f.detail==='DNS guardian failed'),true);
});

test('embedded country flags use separate presentation without changing policy tags', () => {
  const raw = '自动选择 → 🇯🇵 日本 IX / 🇺🇸 US';
  const parts = flagTextParts(raw);
  assert.equal(parts.map(part => part.text).join(''), raw);
  assert.deepEqual(parts.filter(part => part.countryCode).map(part => part.countryCode), ['jp', 'us']);
  assert.deepEqual(flagTextParts('plain <tag>'), [{text:'plain <tag>'}]);
});
test('host DNS cleanup failures remain visible after TUN stops', () => {
  const model = buildOverview({...baseline(), tun:{enabled:false, healthy:false, hostDns:{state:'error',error:'restore failed'}}});
  assert.ok(model.findings.some(finding => finding.title === '系统 DNS 恢复未完成' && finding.detail === 'restore failed'));
});

test('global overview follows its explicit target and ignores unrelated split policy failures',()=>{
  const now=1_800_000_000_000;
  const base={now,connection:{processState:'running',coreAvailable:true},connectionAt:now,connectionError:null,
    core:{coreState:'running'},tun:null,tunError:null,selfTest:null,selfTestAt:0,groupsAt:now,groupsError:null,
    mode:{currentMode:'global',globalOutbound:'independent',availableModes:['global','rule','direct']},
    groups:[{name:'ai',kind:'selector',selected:'bad',outbounds:[{tag:'bad',alive:false,lastCheckedUnixMs:now}]}]};
  const independent=buildOverview(base);
  assert.equal(independent.globalSelection,'independent');
  assert.equal(independent.globalDelay,'—');
  assert.equal(independent.findings.some(f=>f.title==='已选出口最近探测失败'),false);
  const automatic=buildOverview({...base,mode:{...base.mode,globalOutbound:'auto'},groups:[{name:'auto',kind:'url_test',selected:'leaf',outbounds:[{tag:'leaf',alive:true,delayMs:31,lastCheckedUnixMs:now}]}]});
  assert.equal(automatic.globalSelection,'auto → leaf');
  assert.equal(automatic.globalDelay,'31 ms');
  assert.equal(buildOverview({...base,mode:{...base.mode,globalOutbound:undefined}}).globalSelection,'全局出口未确认');
});


test('overview totals preserve kernel counters, missing values and decimal byte units', () => {
  assert.deepEqual(overviewTrafficTotals(13_000_000,322_000_000,false),{up:13_000_000,down:322_000_000,total:335_000_000});
  assert.deepEqual(overviewTrafficTotals(0,128,false),{up:0,down:128,total:128});
  assert.deepEqual(overviewTrafficTotals(null,128,false),{up:null,down:128,total:null});
  assert.deepEqual(overviewTrafficTotals(0,0,true),{up:null,down:null,total:null});
  assert.deepEqual(overviewTrafficTotals(NaN,-1,false),{up:null,down:null,total:null});
  for (const [bytes, expected] of [[0,'0 B'],[999,'999 B'],[1000,'1 KB'],[1_000_000,'1.0 MB'],[1_180_000_000,'1.18 GB'],[null,'—'],[NaN,'—']]) {
    assert.equal(formatOverviewBytes(bytes),expected);
  }
});

test('overview speed units do not round positive sub-KB traffic down to zero', () => {
  for (const [rate, expected] of [[0,'0 KB/s'],[0.000064,'<1 KB/s'],[0.08,'80.0 KB/s'],[0.193,'193 KB/s'],[1.234,'1.23 MB/s'],[NaN,'—'],[-1,'—']]) {
    assert.equal(formatOverviewSpeed(rate),expected);
  }
});

test('selectors and nested references reuse the newest observation of their actual leaf', () => {
  const groups = [
    {name:'YouTube',kind:'selector',selected:'Proxy',outbounds:[{tag:'Proxy'}]},
    {name:'Proxy',kind:'selector',selected:'Auto',outbounds:[{tag:'Auto'}]},
    {name:'Manual',kind:'selector',selected:'US',outbounds:[{tag:'US',alive:true,delayMs:999,lastCheckedUnixMs:now-1000}]},
    {name:'Auto',kind:'urltest',selected:'US',outbounds:[{tag:'US',alive:true,delayMs:356,lastCheckedUnixMs:now},{tag:'JP',alive:true,delayMs:20,lastCheckedUnixMs:now}]},
  ];
  let model = buildOverview({...baseline(),groups});
  for (const name of ['YouTube','Proxy','Manual','Auto']) {
    const group = model.groups.find(g => g.name === name);
    assert.equal(group.delay,'356 ms');
    assert.equal(group.health,'最近探测成功');
    assert.match(group.options.find(option=>option.value===groups.find(g=>g.name===name).selected).label,/356 ms$/);
  }
  assert.equal(model.groups[0].selectionLabel,'Proxy → Auto → US');
  assert.equal(model.groups.find(g=>g.name==='Manual').selectedTag,'US');
  groups[3].selected='JP';
  model=buildOverview({...baseline(),groups});
  assert.equal(model.groups.find(g=>g.name==='YouTube').delay,'20 ms');
  assert.equal(model.groups.find(g=>g.name==='YouTube').selectionLabel,'Proxy → Auto → JP');
  assert.equal(model.groups.find(g=>g.name==='Manual').delay,'356 ms');
});

test('shared probe data never resurrects stale successes or crosses leaf identities', () => {
  for (const observation of [
    {tag:'US',alive:false,lastCheckedUnixMs:now-10},
    {tag:'US',alive:undefined,lastCheckedUnixMs:now-10},
    {tag:'US',alive:true,delayMs:356,lastCheckedUnixMs:now-400000},
  ]) {
    const groups=[
      {name:'Manual',kind:'selector',selected:'US',outbounds:[{tag:'US',alive:true,delayMs:999,lastCheckedUnixMs:now-500000}]},
      {name:'Auto',kind:'urltest',selected:'JP',outbounds:[observation,{tag:'JP',alive:true,delayMs:20,lastCheckedUnixMs:now}]},
    ];
    const model=buildOverview({...baseline(),groups});
    const manual=model.groups.find(g=>g.name==='Manual');
    assert.equal(manual.delay,'—');
    assert.equal(manual.failed,observation.alive===false);
    assert.equal(manual.selectedTag,'US');
    assert.doesNotMatch(manual.options[0].label,/999 ms|20 ms/);
    assert.equal(buildOverview({...baseline(),groups,groupsAt:now,groupsError:'disconnected'}).groups[0].delay,'—');
  }
});

test('policy aggregate probes and ambiguous routes cannot become a leaf measurement', () => {
  const groups=[
    {name:'Root',kind:'selector',selected:'Relay',outbounds:[{tag:'Relay',alive:true,delayMs:1,lastCheckedUnixMs:now}]},
    {name:'Relay',kind:'relay',selected:'US',outbounds:[{tag:'US'}]},
    {name:'Auto',kind:'urltest',selected:'US',outbounds:[{tag:'US',alive:true,delayMs:356,lastCheckedUnixMs:now}]},
  ];
  let model=buildOverview({...baseline(),groups});
  assert.equal(model.groups.find(g=>g.name==='Root').delay,'—');
  assert.equal(model.groups.find(g=>g.name==='Relay').delay,'—');
  groups[1].kind='selector';groups[1].selected='missing';
  assert.equal(buildOverview({...baseline(),groups}).groups.find(g=>g.name==='Root').delay,'—');
  groups[1].selected='Root';groups[1].outbounds=[{tag:'Root'}];
  assert.equal(buildOverview({...baseline(),groups}).groups.find(g=>g.name==='Root').delay,'—');
});

test('Zero v2 TUN lifecycle, generation reconciliation, outbound devices, passive relay quarantine and device load degrade gracefully', () => {
  // Legacy kernel: omits new fields -> no spurious findings, hostLoad stays null, plain generation string.
  const legacy = buildOverview({
    ...baseline(),
    tun: { enabled: true, healthy: true, supported: true, networkGeneration: 4 },
  });
  assert.equal(legacy.tunLifecyclePhase, null);
  assert.equal(legacy.tunReconciling, false);
  assert.equal(legacy.networkGeneration, '4');
  assert.equal(legacy.hostLoad, null);
  assert.deepEqual(legacy.outboundDevices, []);
  assert.deepEqual(legacy.passiveRelayAlerts, []);
  assert.deepEqual(legacy.findings, []);

  // Reconciled TUN generation + healthy outbound device + fresh device load -> clean good state.
  const healthyV2 = buildOverview({
    ...baseline(),
    tun: {
      enabled: true,
      healthy: true,
      supported: true,
      lifecyclePhase: 'running',
      networkGeneration: 9,
      reconciledNetworkGeneration: 9,
    },
    core: {
      coreState: 'running',
      outboundDevices: [
        { tag: 'Starters', peerIndex: 0, state: 'reachable', lastHandshakeAgeMs: 5000, endpointResolutionFailed: false },
      ],
    },
    deviceLoad: {
      coreInstanceId: 'inst-1',
      sampledAtUnixMs: now,
      cpuPercent: 12.4,
      cpuAccountingBasis: 'windows_system_times',
      memory: { usedBytes: 8 * 1024 ** 3, totalBytes: 16 * 1024 ** 3, availableBytes: 8 * 1024 ** 3, accountingBasis: 'mem' },
      process: { rssBytes: 42 * 1024 * 1024, accountingBasis: 'rss' },
    },
    deviceLoadAt: now,
    passiveRelayAlerts: [
      { policyTag: 'Auto', memberTag: 'JP', target: 'example.com', port: 443, state: 'healthy' },
    ],
  });
  assert.equal(healthyV2.tone, 'good');
  assert.equal(healthyV2.tunLifecyclePhase, '运行中');
  assert.equal(healthyV2.tunReconciling, false);
  assert.equal(healthyV2.networkGeneration, '9（已收敛）');
  assert.equal(healthyV2.hostLoad?.summary, 'CPU 12% · 内存 50%');
  assert.equal(healthyV2.hostLoad?.processRssLabel, '42.0 MiB');
  assert.equal(healthyV2.outboundDevices.length, 1);
  assert.deepEqual(healthyV2.passiveRelayAlerts, []);
  assert.deepEqual(healthyV2.findings, []);

  // Stale device load hides itself instead of showing frozen metrics.
  const staleLoad = buildOverview({
    ...baseline(),
    deviceLoad: { coreInstanceId: 'inst-1', sampledAtUnixMs: now - 30000, cpuPercent: 99, cpuAccountingBasis: 'x' },
    deviceLoadAt: now - 25000,
  });
  assert.equal(staleLoad.hostLoad, null);

  // Reconciling TUN, degraded outbound device, and quarantined passive relay produce actionable warnings.
  const degradedV2 = buildOverview({
    ...baseline(),
    tun: {
      enabled: true,
      healthy: true,
      supported: true,
      lifecyclePhase: 'running',
      networkGeneration: 10,
      reconciledNetworkGeneration: 8,
    },
    core: {
      coreState: 'running',
      outboundDevices: [
        { tag: 'Starters', peerIndex: 0, state: 'degraded', endpointResolutionFailed: false },
      ],
    },
    passiveRelayAlerts: [
      { policyTag: 'Auto', memberTag: 'HK-01', target: 'hk.example', port: 443, state: 'quarantined', quarantineDurationMs: 30000 },
    ],
  });
  assert.equal(degradedV2.tone, 'warning');
  assert.equal(degradedV2.tunReconciling, true);
  assert.equal(degradedV2.networkGeneration, '10（收敛中，已收敛 8）');
  assert.ok(degradedV2.findings.some((f) => f.title === 'TUN 网络代次正在收敛' && f.target === 'tun'));
  const singleDegradedFinding = degradedV2.findings.find(
    (f) => f.title === '出站设备健康异常' && f.target === 'endpoints',
  );
  assert.ok(singleDegradedFinding);
  assert.equal(singleDegradedFinding.detail, 'Starters Peer 1 连接退化');
  assert.ok(degradedV2.findings.some((f) => f.title === '节点触发被动隔离' && f.target === 'nodes'));
});

test('multi-peer degraded outbound devices distinguish peer indices and reasons without alerting awaiting_handshake', () => {
  const macHome = buildOverview({
    ...baseline(),
    core: {
      coreState: 'running',
      outboundDevices: [
        {
          tag: 'MacHome',
          peerIndex: 0,
          state: 'degraded',
          lastHandshakeAgeMs: 104 * 60_000,
          endpointResolutionFailed: false,
        },
        {
          tag: 'MacHome',
          peerIndex: 1,
          state: 'degraded',
          lastHandshakeAgeMs: 100 * 60_000,
          endpointResolutionFailed: false,
        },
        {
          tag: 'MacHome',
          peerIndex: 2,
          state: 'awaiting_handshake',
          endpointResolutionFailed: false,
        },
      ],
    },
  });
  const finding = macHome.findings.find(
    (f) => f.title === '出站设备健康异常' && f.target === 'endpoints',
  );
  assert.ok(finding);
  assert.equal(
    finding.detail,
    'MacHome 有 2 个 Peer 连接退化：Peer 1（最近握手 104 分钟前）、Peer 2（最近握手 100 分钟前）',
  );
  assert.equal(macHome.outboundDevices.length, 3);
  assert.equal(macHome.outboundDevices[2].state, 'awaiting_handshake');

  const mixed = buildOverview({
    ...baseline(),
    core: {
      coreState: 'running',
      outboundDevices: [
        {
          tag: 'MacHome',
          peerIndex: 0,
          state: 'endpoint_unresolved',
          endpointResolutionFailed: true,
        },
        {
          tag: 'MacHome',
          peerIndex: 1,
          state: 'degraded',
          lastHandshakeAgeMs: 240_000,
          lastAuthenticatedPacketAgeMs: 200_000,
          endpointResolutionFailed: false,
        },
      ],
    },
  });
  const mixedFinding = mixed.findings.find((f) => f.title === '出站设备健康异常');
  assert.ok(mixedFinding);
  assert.equal(
    mixedFinding.detail,
    'MacHome 有 2 个 Peer 异常：Peer 1 端点地址解析失败、Peer 2 连接退化（最近握手 4 分钟前，认证包 3 分钟前）',
  );
});

test('outbound device health groups by tag, sorts by zero-based peerIndex, aligns peer_id/allowed_ips safely, and never treats awaiting_handshake as endpoint fault', async () => {
  const catalog = {
    capabilities: { available: true, features: [], buildFeatures: [], globalLimitations: [], errorCodes: [], permissions: [], adapters: [], sinks: [], protocols: [] },
    profileId: 'main',
    editableEndpointIds: [],
    localOverrideIds: [],
    endpoints: [
      {
        endpoint_id: 'ep-machome',
        tag: 'MacHome',
        protocol: 'wireguard',
        inbound_tags: ['MacHome'],
        outbound_tags: ['MacHome'],
        supported: { directions: { inbound: true, outbound: true }, operations: ['details'], packet: true, stream: true, datagram: true, derived_stream: true, derived_datagram: true },
        enabled: true,
        allowed: { inbound: true, outbound: true },
        effective: { inbound: true, outbound: true },
        state: 'running',
        health: 'healthy',
        state_source: 'config',
        core_instance_id: 'core-inst-1',
        generation: 7,
        observed_at_unix_ms: now,
        started_at_unix_ms: now - 10_000,
        counters: {},
        last_error: null,
      },
      // Ambiguous duplicate tag must never be matched to avoid misattributing peer details.
      {
        endpoint_id: 'ep-dup-1',
        tag: 'DupWG',
        protocol: 'wireguard',
        inbound_tags: [],
        outbound_tags: ['DupWG'],
        supported: { directions: { inbound: false, outbound: true }, operations: ['details'], packet: true, stream: true, datagram: true, derived_stream: true, derived_datagram: true },
        enabled: true,
        allowed: { inbound: false, outbound: true },
        effective: { inbound: false, outbound: true },
        state: 'running',
        health: 'healthy',
        state_source: 'config',
        core_instance_id: 'core-inst-1',
        generation: 1,
        observed_at_unix_ms: now,
        started_at_unix_ms: now - 10_000,
        counters: {},
        last_error: null,
      },
      {
        endpoint_id: 'ep-dup-2',
        tag: 'DupWG',
        protocol: 'wireguard',
        inbound_tags: [],
        outbound_tags: ['DupWG'],
        supported: { directions: { inbound: false, outbound: true }, operations: ['details'], packet: true, stream: true, datagram: true, derived_stream: true, derived_datagram: true },
        enabled: true,
        allowed: { inbound: false, outbound: true },
        effective: { inbound: false, outbound: true },
        state: 'running',
        health: 'healthy',
        state_source: 'config',
        core_instance_id: 'core-inst-1',
        generation: 1,
        observed_at_unix_ms: now,
        started_at_unix_ms: now - 10_000,
        counters: {},
        last_error: null,
      },
    ],
  };

  const metadata = await loadOutboundEndpointMetadata(['MacHome', 'DupWG'], 'core-inst-1', {
    catalog: async () => catalog,
    details: async (endpointId) => ({
      endpoint_id: endpointId,
      generation: 7,
      schema_id: 'zero.endpoint.wireguard.v1',
      schema_version: 1,
      details: {
        peers: [
          { peer_id: '  Home-MBP  ', public_key: 'SECRET-PUBKEY-0', allowed_ips: ['10.0.0.1/32', '10.0.0.1/32'] },
          { peer_id: '   ', public_key: 'SECRET-PUBKEY-1', allowed_ips: ['10.0.0.4/32', '192.168.50.0/24'] },
          { peer_id: null, public_key: 'SECRET-PUBKEY-2', allowed_ips: ['10.0.0.2/32'] },
        ],
      },
    }),
  });

  assert.ok(metadata.MacHome);
  assert.equal(metadata.DupWG, undefined);
  assert.equal(JSON.stringify(metadata).includes('SECRET-PUBKEY'), false);

  // Out-of-order records + multi-endpoint + awaiting_handshake-only endpoint.
  const model = buildOverview({
    ...baseline(),
    core: {
      coreState: 'running',
      coreInstanceId: 'core-inst-1',
      outboundDevices: [
        { tag: 'MacHome', peerIndex: 2, state: 'awaiting_handshake', endpointResolutionFailed: false },
        { tag: 'OfficeWG', peerIndex: 0, state: 'awaiting_handshake', endpointResolutionFailed: false },
        { tag: 'MacHome', peerIndex: 0, state: 'reachable', lastHandshakeAgeMs: 60_000, lastAuthenticatedPacketAgeMs: 5_000, endpointResolutionFailed: false },
        { tag: 'MacHome', peerIndex: 1, state: 'recently_handshaken', lastHandshakeAgeMs: 60_000, lastAuthenticatedPacketAgeMs: 64 * 60_000, endpointResolutionFailed: false },
      ],
    },
    outboundEndpointMetadata: metadata,
  });

  // All 4 kernel records preserved, grouped into 2 endpoints in first-seen order.
  assert.equal(model.outboundDevices.length, 4);
  assert.equal(model.outboundDeviceGroups.length, 2);
  assert.equal(model.outboundDeviceGroups[0].tag, 'MacHome');
  assert.equal(model.outboundDeviceGroups[1].tag, 'OfficeWG');

  const macGroup = model.outboundDeviceGroups[0];
  assert.equal(macGroup.protocolLabel, 'WireGuard');
  assert.equal(macGroup.peerCount, 3);
  assert.equal(macGroup.severity, 'neutral');
  assert.equal(macGroup.faultCount, 0);
  assert.equal(macGroup.awaitingHandshakeCount, 1);
  assert.equal(macGroup.summaryText, '1 个等待握手');
  assert.deepEqual(macGroup.peers.map((p) => p.peerIndex), [0, 1, 2]);
  assert.deepEqual(macGroup.peers.map((p) => p.displayName), ['Home-MBP', 'Peer 2', 'Peer 3']);
  assert.deepEqual(macGroup.peers[0].allowedIps, ['10.0.0.1/32']);
  assert.deepEqual(macGroup.peers[1].allowedIps, ['10.0.0.4/32', '192.168.50.0/24']);
  assert.deepEqual(macGroup.peers[2].allowedIps, ['10.0.0.2/32']);
  assert.equal(macGroup.peers[2].handshakeAgeLabel, '暂无记录');
  assert.equal(macGroup.peers[2].authenticatedPacketAgeLabel, '暂无记录');

  // awaiting_handshake alone never triggers an error finding or error severity.
  assert.equal(model.findings.some((f) => f.title === '出站设备健康异常'), false);
  const officeGroup = model.outboundDeviceGroups[1];
  assert.equal(officeGroup.protocolLabel, null);
  assert.equal(officeGroup.peerCount, 1);
  assert.equal(officeGroup.severity, 'neutral');
  assert.equal(officeGroup.peers[0].displayName, 'Peer 1');
  assert.deepEqual(officeGroup.peers[0].allowedIps, []);

  // Partial degradation on peerIndex 2 only: alert must reference Peer 3 (zero-based index 2), NEVER filtered row index 1.
  const partialDegraded = buildOverview({
    ...baseline(),
    core: {
      coreState: 'running',
      coreInstanceId: 'core-inst-1',
      outboundDevices: [
        { tag: 'MacHome', peerIndex: 2, state: 'degraded', lastHandshakeAgeMs: 120_000, endpointResolutionFailed: true },
        { tag: 'MacHome', peerIndex: 0, state: 'reachable', lastHandshakeAgeMs: 5_000, endpointResolutionFailed: false },
      ],
    },
    outboundEndpointMetadata: metadata,
  });
  const degradedGroup = partialDegraded.outboundDeviceGroups[0];
  assert.equal(degradedGroup.severity, 'error');
  assert.equal(degradedGroup.faultCount, 1);
  assert.equal(degradedGroup.peers[1].peerIndex, 2);
  assert.equal(degradedGroup.peers[1].displayName, 'Peer 3');
  assert.deepEqual(degradedGroup.peers[1].allowedIps, ['10.0.0.2/32']);
  assert.equal(degradedGroup.peers[1].stateLabel, '连接退化');
  assert.equal(degradedGroup.peers[1].resolutionFailureHint, '端点解析失败');
  const partialFinding = partialDegraded.findings.find((f) => f.title === '出站设备健康异常');
  assert.equal(partialFinding?.detail, 'MacHome Peer 3 端点地址解析失败');

  // Mismatched coreInstanceId or out-of-bounds peerIndex drops metadata instead of cross-wiring addresses.
  const wrongInstance = buildOverview({
    ...baseline(),
    core: {
      coreState: 'running',
      coreInstanceId: 'core-inst-2',
      outboundDevices: [
        { tag: 'MacHome', peerIndex: 0, state: 'reachable', endpointResolutionFailed: false },
      ],
    },
    outboundEndpointMetadata: metadata,
  });
  assert.equal(wrongInstance.outboundDeviceGroups[0].protocolLabel, null);
  assert.equal(wrongInstance.outboundDeviceGroups[0].peers[0].displayName, 'Peer 1');
  assert.deepEqual(wrongInstance.outboundDeviceGroups[0].peers[0].allowedIps, []);

  const outOfBounds = buildOverview({
    ...baseline(),
    core: {
      coreState: 'running',
      coreInstanceId: 'core-inst-1',
      outboundDevices: [
        { tag: 'MacHome', peerIndex: 0, state: 'reachable', endpointResolutionFailed: false },
        { tag: 'MacHome', peerIndex: 3, state: 'degraded', endpointResolutionFailed: false },
      ],
    },
    outboundEndpointMetadata: metadata,
  });
  assert.equal(outOfBounds.outboundDeviceGroups[0].peers[0].displayName, 'Peer 1');
  assert.deepEqual(outOfBounds.outboundDeviceGroups[0].peers[0].allowedIps, []);
  assert.equal(outOfBounds.outboundDeviceGroups[0].peers[1].displayName, 'Peer 4');

  // Generation mismatch in details snapshot ignores stale details cleanly.
  const mismatchedGen = extractOutboundEndpointMetadata(
    catalog,
    new Map([
      [
        'ep-machome',
        {
          endpoint_id: 'ep-machome',
          generation: 999,
          schema_id: 'zero.endpoint.wireguard.v1',
          schema_version: 1,
          details: { peers: [{ peer_id: 'WrongGen', public_key: 'k', allowed_ips: ['10.9.9.9/32'] }] },
        },
      ],
    ]),
    'core-inst-1',
  );
  assert.equal(mismatchedGen.MacHome.protocol, 'wireguard');
  assert.equal(mismatchedGen.MacHome.peers, undefined);
});

test('WireGuard health keeps public-key identities out of alerts and rejects conflicting peer mappings', () => {
  const key = Buffer.alloc(32, 7).toString('base64');
  const endpoint = { endpoint_id: 'wg', core_instance_id: 'core', generation: 3, protocol: 'wireguard', tag: 'WG', outbound_tags: ['WG'] };
  const peer = { peer_index: 0, peer_id: `wireguard:${key}`, public_key: key, allowed_ips: ['192.0.2.1/32'] };
  const metadata = (peers, endpoints = [endpoint]) => extractOutboundEndpointMetadata(
    { endpoints },
    new Map([['wg', { endpoint_id: 'wg', generation: 3, schema_id: 'zero.endpoint.wireguard.v1', schema_version: 1, details: { peers } }]]),
    'core',
  );
  const outboundEndpointMetadata = metadata([peer]);
  const model = buildOverview({
    ...baseline(), outboundEndpointMetadata,
    core: { coreState: 'running', coreInstanceId: 'core', outboundDevices: [
      { tag: 'WG', peerIndex: 0, state: 'degraded', endpointResolutionFailed: false },
    ] },
  });
  assert.equal(JSON.stringify(outboundEndpointMetadata).includes(key), false);
  assert.equal(model.outboundDeviceGroups[0].peers[0].displayName, 'Peer 1');
  assert.deepEqual(model.outboundDeviceGroups[0].peers[0].allowedIps, peer.allowed_ips);
  assert.equal(model.findings.find(f => f.title === '出站设备健康异常')?.detail, 'WG Peer 1 连接退化');
  assert.equal(metadata([{ ...peer, peer_id: key }]).WG.peers[0].peerId, null);
  assert.equal(metadata([{ ...peer, peer_index: 1 }]).WG.peers, undefined);
  assert.equal(metadata([peer], [endpoint, { ...endpoint, endpoint_id: 'other', tag: 'Other' }]).WG, undefined);
});

test('overview widget registry resolves defaults, filters unknown ids, and omits default overrides on save', () => {
  assert.deepEqual(resolveOverviewWidgets(undefined), [...DEFAULT_OVERVIEW_WIDGETS]);
  assert.deepEqual(resolveOverviewWidgets({}), [...DEFAULT_OVERVIEW_WIDGETS]);
  assert.deepEqual(
    resolveOverviewWidgets({
      overview: { widgets: ['dns_outcomes', 'unknown_widget', 'kpi_strip', 'dns_outcomes'] },
    }),
    ['dns_outcomes', 'kpi_strip'],
  );
  // Saving the exact default layout deletes `overview` so defaults are never copied into config.
  assert.deepEqual(
    buildOverviewPagesPatch({ debug: { widgets: ['frames'] }, overview: { widgets: ['kpi_strip'] } }, DEFAULT_OVERVIEW_WIDGETS),
    { debug: { widgets: ['frames'] } },
  );
  // Saving a customized order persists only the user's ordered IDs.
  assert.deepEqual(
    buildOverviewPagesPatch({}, ['kpi_strip', 'top_traffic_hosts']),
    { overview: { widgets: ['kpi_strip', 'top_traffic_hosts'] } },
  );
});

test('overview widget metrics compute outbound/DNS distributions, traffic rankings, latency spread, and sparklines', () => {
  const conns = [
    { flowId: '1', network: 'tcp', destination: 'a.com:443', targetHost: 'a.com', processName: 'chrome.exe', outboundTag: 'Proxy', bytesUp: 100, bytesDown: 900, selectionChain: [], relayChain: [] },
    { flowId: '2', network: 'tcp', destination: 'b.com:443', targetHost: 'b.com', processName: 'chrome.exe', outboundTag: 'Proxy', bytesUp: 50, bytesDown: 150, selectionChain: [], relayChain: [] },
    { flowId: '3', network: 'tcp', destination: 'c.local:5432', targetHost: 'c.local', processName: 'psql.exe', routeAction: 'direct', bytesUp: 20, bytesDown: 80, selectionChain: [], relayChain: [] },
  ];
  const outDist = summarizeOutboundConnections(conns);
  assert.equal(outDist.total, 3);
  assert.equal(outDist.slices[0].label, 'Proxy');
  assert.equal(outDist.slices[0].count, 2);
  assert.equal(outDist.slices[1].label, 'direct');

  const dnsDist = summarizeDnsOutcomes([
    { queryId: 1, occurredAtUnixMs: now, origin: 'wire', qname: 'a.com', qtype: 'A', outcome: 'cache_hit', answers: [], latencyMs: 1 },
    { queryId: 2, occurredAtUnixMs: now, origin: 'wire', qname: 'b.com', qtype: 'A', outcome: 'upstream_answer', answers: ['1.2.3.4'], latencyMs: 12 },
    { queryId: 3, occurredAtUnixMs: now, origin: 'wire', qname: 'c.bad', qtype: 'A', outcome: 'error', answers: [], latencyMs: 50, error: 'timeout' },
  ]);
  assert.equal(dnsDist.total, 3);
  assert.deepEqual(dnsDist.slices.map((s) => s.key), ['cache_hit', 'upstream_answer', 'error']);

  const hostRank = rankSessionTraffic(conns, 'host');
  assert.equal(hostRank.totalBytes, 1300);
  assert.equal(hostRank.items[0].label, 'a.com');
  const procRank = rankSessionTraffic(conns, 'process');
  assert.equal(procRank.items[0].label, 'chrome.exe');
  assert.equal(procRank.items[0].bytes, 1200);

  const spread = buildNodeLatencySpread([
    { name: 'Auto', kind: 'urltest', selected: 'JP', outbounds: [
      { tag: 'JP', type: 'vless', alive: true, delayMs: 32, lastCheckedUnixMs: now },
      { tag: 'US', type: 'vless', alive: true, delayMs: 145, lastCheckedUnixMs: now },
      { tag: 'Dead', type: 'vless', alive: false, lastCheckedUnixMs: now },
    ] },
  ], now, true);
  assert.equal(spread.fastestMs, 32);
  assert.equal(spread.slowestMs, 145);
  assert.equal(spread.unreachableCount, 1);
  assert.equal(spread.scaleMaxMs, 200);

  assert.equal(buildSparklinePaths([1], 80, 24).line, '');
  const spark = buildSparklinePaths([10, 20, null, 15, 30], 80, 24);
  assert.equal((spark.line.match(/M /g) ?? []).length, 2, 'null gaps split path segments');
});

test('large 17-group 1760-member policy graph builds lazily in O(1) lookups without eager option walk', () => {
  const leafNodes = Array.from({ length: 105 }, (_, i) => ({
    tag: `Node-${i + 1}`,
    alive: true,
    delayMs: 30 + (i % 90),
    lastCheckedUnixMs: now - 1000,
  }));
  const groups = [
    {
      name: 'Auto',
      kind: 'urltest',
      selected: 'Node-1',
      outbounds: leafNodes,
    },
    ...Array.from({ length: 16 }, (_, g) => ({
      name: `Group-${g + 1}`,
      kind: 'selector',
      selected: g === 0 ? 'Auto' : `Node-${(g % 20) + 1}`,
      outbounds: [{ tag: 'Auto' }, ...leafNodes],
    })),
  ];

  // Warmup + timed 50 iterations without opening the policy dialog (options stay lazy)
  buildOverview({ ...baseline(), groups });
  const t0 = performance.now();
  let last;
  for (let i = 0; i < 50; i += 1) {
    last = buildOverview({ ...baseline(), groups, now: now + i });
  }
  const perCallMs = (performance.now() - t0) / 50;
  assert.ok(perCallMs < 15, `expected buildOverview < 15ms per call for 17 groups / 1760 refs, got ${perCallMs.toFixed(2)}ms`);

  // Lazy options materialize accurately and cache on demand when the dialog reads them
  const g1 = last.groups.find((g) => g.name === 'Group-1');
  assert.equal(g1.selectionLabel, 'Auto → Node-1');
  const opts1 = g1.options;
  const opts2 = g1.options;
  assert.equal(opts1, opts2, 'options getter should cache per model instance');
  assert.equal(opts1.length, 106);
  assert.equal(opts1[0].label, 'Auto → Node-1 · 30 ms');
});

test('plugin declarative widgets stay opt-in and gracefully hide when disabled without mutating config', () => {
  const registered = pluginWidgetMetaList([
    {
      plugin_id: 'org.zerodenet.connect.znet-sink',
      plugin_name: 'Connect',
      id: 'quota_card',
      title: '订阅流量配额',
      description: '展示订阅流量与到期状态',
      component_id: 'connect',
      span: 'third',
      refresh_interval_seconds: 60,
    },
  ]);
  assert.equal(registered.length, 1);
  const widgetId = pluginOverviewWidgetId('org.zerodenet.connect.znet-sink', 'quota_card');
  assert.equal(registered[0].id, widgetId);
  assert.equal(registered[0].defaultVisible, false);

  // Registration alone never auto-places a plugin widget into the default layout.
  assert.deepEqual(resolveOverviewWidgets(undefined, registered), [...DEFAULT_OVERVIEW_WIDGETS]);

  // Explicit user placement resolves when the plugin is enabled.
  const pages = buildOverviewPagesPatch(undefined, [...DEFAULT_OVERVIEW_WIDGETS, widgetId]);
  assert.ok(pages.overview?.widgets?.includes(widgetId));
  assert.ok(resolveOverviewWidgets(pages, registered).includes(widgetId));

  // If the plugin is later disabled/uninstalled, the widget hides without mutating saved pages.
  assert.equal(resolveOverviewWidgets(pages, []).includes(widgetId), false);
  assert.ok(pages.overview?.widgets?.includes(widgetId));
});

test('presentTrafficObservation separates active foreground recovery, sampling interruption, and core outage', () => {
  const ready = buildOverview(baseline());
  const unready = buildOverview({ ...baseline(), connectionAt: 0 });

  // Live fresh sample stays live.
  assert.deepEqual(presentTrafficObservation(ready, true, now - 1_000, true, now, false, null), {
    status: 'live',
    unavailableReason: null,
    statusLabel: '实时',
    retainCounters: true,
  });

  // Active foreground recovery with prior counters retains display without relaxing the 10s expiry contract.
  assert.equal(trafficUnavailableReason(ready, true, now - 15_000, true, now), '流量采样已过期，等待恢复');
  assert.deepEqual(presentTrafficObservation(ready, true, now - 15_000, true, now, true, null), {
    status: 'recovering',
    unavailableReason: null,
    statusLabel: '同步中',
    retainCounters: true,
  });

  // Active recovery with no prior baseline still avoids inventing zero counters.
  assert.deepEqual(presentTrafficObservation(ready, true, 0, false, now, true, null), {
    status: 'recovering',
    unavailableReason: '正在恢复流量观测…',
    statusLabel: '恢复中',
    retainCounters: false,
  });

  // Once recovery finishes without a fresh sample, the 10s expiry surfaces immediately.
  assert.deepEqual(presentTrafficObservation(ready, true, now - 15_000, true, now, false, null), {
    status: 'unavailable',
    unavailableReason: '流量采样已过期，等待恢复',
    statusLabel: '待采样',
    retainCounters: false,
  });

  // Failed recovery readback surfaces an explicit error instead of hiding sampling failure.
  assert.deepEqual(presentTrafficObservation(ready, true, now - 15_000, true, now, false, 'IPC timeout'), {
    status: 'unavailable',
    unavailableReason: '流量采样恢复失败：IPC timeout',
    statusLabel: '采样异常',
    retainCounters: false,
  });

  // Control-plane/network outage is never masked by recovering=true.
  assert.deepEqual(presentTrafficObservation(unready, true, now - 15_000, true, now, true, null), {
    status: 'unavailable',
    unavailableReason: '内核未就绪，暂停展示实时速率',
    statusLabel: '未就绪',
    retainCounters: false,
  });
});

test('ForegroundRecovery coalesces visibilitychange + focus bursts, skips fresh switches, and detects sleep/wake jumps', async () => {
  const docListeners = new Map();
  const winListeners = new Map();
  const prevDoc = globalThis.document;
  const prevWin = globalThis.window;
  let currentNow = 100_000;
  let stale = true;
  let recoverCalls = 0;
  let releaseRecover = null;
  let settledReasons = [];

  globalThis.document = {
    visibilityState: 'visible',
    addEventListener(type, fn) { docListeners.set(type, fn); },
    removeEventListener(type, fn) { if (docListeners.get(type) === fn) docListeners.delete(type); },
  };
  globalThis.window = {
    addEventListener(type, fn) { winListeners.set(type, fn); },
    removeEventListener(type, fn) { if (winListeners.get(type) === fn) winListeners.delete(type); },
  };

  const coordinator = new ForegroundRecovery({
    now: () => currentNow,
    minCooldownMs: 1_500,
    wakeCheckIntervalMs: 0,
    shouldRecover: (reason) => reason === 'wake' || stale,
    recover: async () => {
      recoverCalls += 1;
      await new Promise((resolve) => { releaseRecover = resolve; });
      stale = false;
    },
  });
  const unsub = coordinator.onSettled((reason) => settledReasons.push(reason));

  try {
    coordinator.start();

    // Stage Manager / desktop switch emits visibilitychange + focus in rapid succession:
    // both must coalesce into ONE single recovery flight.
    docListeners.get('visibilitychange')();
    winListeners.get('focus')();
    assert.equal(recoverCalls, 1);
    assert.equal(coordinator.isRecovering, true);

    releaseRecover();
    await new Promise((r) => setImmediate(r));
    assert.equal(coordinator.isRecovering, false);
    assert.deepEqual(settledReasons, ['visibility']);

    // Switching focus again right away while data is fresh performs zero redundant IPC.
    currentNow += 5_000;
    winListeners.get('focus')();
    assert.equal(recoverCalls, 1);

    // After returning from background (stale again) via focus-only (macOS Stage Manager where
    // visibilityState never flipped to hidden), focus triggers recovery once.
    stale = true;
    currentNow += 15_000;
    winListeners.get('focus')();
    assert.equal(recoverCalls, 2);
    releaseRecover();
    await new Promise((r) => setImmediate(r));
    assert.equal(coordinator.isRecovering, false);

    // Explicit wake trigger bypasses cooldown and recovers even if recently completed.
    currentNow += 200;
    const wakePromise = coordinator.trigger('wake');
    assert.equal(recoverCalls, 3);
    releaseRecover();
    await wakePromise;
  } finally {
    unsub();
    coordinator.stop();
    globalThis.document = prevDoc;
    globalThis.window = prevWin;
  }
});

test('Zero 55c7c951 health fields surface component isolation, pending cleanup, and failed config apply cleanly', () => {
  // Healthy succeeded config apply adds zero noise.
  const ok = buildOverview({
    ...baseline(),
    core: {
      coreState: 'running',
      isolatedComponents: 0,
      isolatedInbounds: 0,
      pendingCleanup: false,
      lastConfigApply: { succeeded: true, stage: 'complete', retryable: true, recordedAtUnixMs: now },
    },
  });
  assert.equal(ok.tone, 'good');
  assert.equal(ok.isolatedComponents, 0);
  assert.equal(ok.pendingCleanup, false);
  assert.equal(ok.lastConfigApply?.succeeded, true);
  assert.deepEqual(ok.findings, []);

  // Isolated components, pending cleanup, and non-retryable apply failure produce actionable findings.
  const degraded = buildOverview({
    ...baseline(),
    core: {
      coreState: 'running',
      isolatedComponents: 1,
      isolatedInbounds: 2,
      pendingCleanup: true,
      lastConfigApply: {
        succeeded: false,
        stage: 'reconcile',
        retryable: false,
        error: 'bind conflict',
        recordedAtUnixMs: now,
      },
    },
  });
  assert.equal(degraded.tone, 'error');
  assert.equal(degraded.isolatedComponents, 1);
  assert.equal(degraded.isolatedInbounds, 2);
  assert.equal(degraded.pendingCleanup, true);
  assert.ok(degraded.findings.some((f) => f.title === '内核正在清理旧资源'));
  assert.ok(degraded.findings.some((f) => f.title === '部分内核组件已隔离' && f.detail.includes('1 个组件') && f.detail.includes('2 个入站')));
  assert.ok(degraded.findings.some((f) => f.title === '最近一次配置应用未成功' && f.detail.includes('运行切换') && f.detail.includes('请等待清理完成后再重试')));
});

test('joint-acceptance degraded health snapshots stay IPC-ready and preserve all diagnostics end-to-end', () => {
  // Real backend payload from joint acceptance (port conflict prepare rejection):
  // healthy=false, forwarding_ready=false, process_alive=true, IPC reachable.
  const rawHealth = {
    process_alive: true,
    healthy: false,
    health_status: 'degraded',
    forwarding_ready: false,
    degraded_reasons: ['last_config_apply_failed:prepare'],
    isolated_components: 1,
    isolated_inbounds: 2,
    pending_cleanup: true,
    last_config_apply: {
      succeeded: false,
      stage: 'prepare',
      retryable: true,
      rollback_status: 'not_needed',
      error: 'inbound bind conflict on 127.0.0.1:7890',
      recorded_at_unix_ms: now,
    },
  };
  const connection = mapConnectionStatus({
    connected: false,
    stage: 'status',
    core_available: true,
    process: { state: 'running', pid: 4242, started_at_unix_ms: now - 5_000 },
    system_proxy: { enabled: true, host: '127.0.0.1', port: 7890 },
    system_proxy_owned: true,
    health: rawHealth,
  });
  const core = mapCoreOverview({
    available: true,
    process: { state: 'running', pid: 4242, started_at_unix_ms: now - 5_000 },
    health: rawHealth,
  });

  assert.equal(connection.coreAvailable, true);
  assert.equal(connection.healthy, false);
  assert.equal(connection.forwardingReady, false);

  const model = buildOverview({
    ...baseline(),
    connection,
    core,
    tun: { enabled: true, desiredEnabled: true, supported: true, healthy: true, autoRoute: true, dnsHijack: false, fakeIpEnabled: false, dnsHijackedQueries: 0, ipv6ToIpv4Fallbacks: 0, networkGeneration: 1 },
  });

  // Control plane is reachable — NEVER falsely claim IPC is unready!
  assert.equal(model.ready, true);
  assert.equal(model.tunConfirmed, true);
  assert.equal(model.isolatedComponents, 1);
  assert.equal(model.isolatedInbounds, 2);
  assert.equal(model.pendingCleanup, true);
  assert.equal(model.forwardingReady, false);
  assert.equal(model.lastConfigApply?.succeeded, false);
  assert.equal(model.lastConfigApply?.rollbackStatus, 'not_needed');
  assert.ok(!model.findings.some((f) => f.title.includes('控制接口未就绪')));
  assert.ok(!model.findings.some((f) => f.title === '系统代理已开启但内核未就绪'));
  assert.ok(model.findings.some((f) => f.title === '系统代理已开启，但内核转发未就绪'));
  assert.ok(model.findings.some((f) => f.title === '部分内核组件已隔离' && f.detail.includes('1 个组件') && f.detail.includes('2 个入站')));
  assert.ok(model.findings.some((f) => f.title === '新配置未生效，原运行状态未受影响'));

  // Lite capture presentation reflects forwarding degradation without pretending IPC is down.
  const lite = capturePresentation(model, true, true, true, false);
  assert.equal(lite.healthy, false);
  assert.equal(lite.label, '内核转发受限');
  assert.equal(lite.failed, true);
});

test('unified contract scenarios B, D (forwarding ok), E, F, G, and H map accurately', () => {
  // Scenario B: failed apply, restored old config, service healthy + forwarding_ready=true.
  const bModel = buildOverview({
    ...baseline(),
    connection: { ...baseline().connection, systemProxyEnabled: true, healthy: true, healthStatus: 'healthy', forwardingReady: true },
    core: {
      coreState: 'running',
      healthy: true,
      healthStatus: 'healthy',
      forwardingReady: true,
      lastConfigApply: { succeeded: false, stage: 'reconcile', retryable: true, rollbackStatus: 'restored', recordedAtUnixMs: now },
    },
    tun: { enabled: true, desiredEnabled: true, supported: true, healthy: true, autoRoute: true, dnsHijack: false, fakeIpEnabled: false, dnsHijackedQueries: 0, ipv6ToIpv4Fallbacks: 0, networkGeneration: 1 },
  });
  assert.equal(bModel.ready, true);
  assert.equal(bModel.tone, 'warning');
  assert.ok(bModel.findings.some((f) => f.title === '新配置未能应用，已恢复原配置' && f.detail.includes('安全重新提交')));
  const bLite = capturePresentation(bModel, true, true, true, false);
  assert.equal(bLite.healthy, true);

  // Scenario D (localized isolation, forwarding still ready): IPC controllable, non-blocking warning.
  const dOk = buildOverview({
    ...baseline(),
    core: {
      coreState: 'running',
      healthy: false,
      healthStatus: 'degraded',
      forwardingReady: true,
      isolatedComponents: 1,
      degradedReasons: ['isolated_components:1'],
    },
  });
  assert.equal(dOk.ready, true);
  assert.equal(dOk.forwardingReady, true);
  assert.equal(dOk.tone, 'warning');
  assert.ok(dOk.findings.some((f) => f.title === '部分内核组件已隔离' && f.detail.includes('其余流量不受影响')));

  // Scenario E: rollback failed/unconfirmed & non-retryable warns against blind resubmit.
  for (const rollbackStatus of ['failed', 'unconfirmed']) {
    const eModel = buildOverview({
      ...baseline(),
      core: {
        coreState: 'running',
        healthy: false,
        healthStatus: 'degraded',
        forwardingReady: false,
        lastConfigApply: { succeeded: false, stage: 'rollback', retryable: false, rollbackStatus, recordedAtUnixMs: now },
      },
    });
    assert.equal(eModel.tone, 'error');
    assert.ok(eModel.findings.some((f) => f.detail.includes('不建议重复提交')));
  }

  // Scenario F: subsequent succeeded config apply clears historical error completely.
  const fModel = buildOverview({
    ...baseline(),
    core: {
      coreState: 'running',
      healthy: true,
      healthStatus: 'healthy',
      forwardingReady: true,
      lastConfigApply: { succeeded: true, stage: 'complete', retryable: true, recordedAtUnixMs: now },
    },
  });
  assert.equal(fModel.tone, 'good');
  assert.deepEqual(fModel.findings, []);

  // Scenario G: process alive + real IPC failure differentiates timeout / disconnect / permission / parse.
  for (const [code, expectedTitle] of [
    ['client_busy', '控制通道繁忙'],
    ['resource_exhausted', '控制通道繁忙'],
    ['core_unavailable', '控制接口不可达'],
    ['timeout', '进程存活，控制接口响应超时'],
    ['connection_closed', '进程存活，控制接口连接已断开'],
    ['permission_denied', '进程存活，控制接口访问权限不足'],
    ['invalid_response', '控制接口响应解析失败'],
  ]) {
    const gModel = buildOverview({
      ...baseline(),
      connection: {
        processState: 'running',
        coreAvailable: false,
        healthProbeErrorCode: code,
        healthProbeError: `simulated ${code}`,
        systemProxyEnabled: false,
        processPid: 42,
      },
    });
    assert.equal(gModel.ready, false);
    assert.equal(gModel.tone, 'error');
    assert.ok(gModel.findings.some((f) => f.title === expectedTitle), `expected ${expectedTitle} for ${code}`);
  }

  // Scenario H / 10: legacy ping fallback keeps IPC controllable while reporting health as unknown,
  // and Lite capture MUST NOT render green confirmed healthy.
  const pingConnection = mapConnectionStatus({
    connected: false,
    stage: 'status',
    core_available: true,
    process: { state: 'running', pid: 4242, started_at_unix_ms: now - 5_000 },
    system_proxy: { enabled: true, host: '127.0.0.1', port: 7890 },
    system_proxy_owned: true,
    health: {
      process_alive: true,
      healthy: false,
      health_status: 'unknown',
      probe_source: 'ping_fallback',
    },
  });
  const pingCore = mapCoreOverview({
    available: true,
    process: { state: 'running', pid: 4242, started_at_unix_ms: now - 5_000 },
    health: {
      process_alive: true,
      healthy: false,
      health_status: 'unknown',
      probe_source: 'ping_fallback',
    },
  });
  const hPing = buildOverview({
    ...baseline(),
    connection: pingConnection,
    core: pingCore,
    tun: { enabled: true, desiredEnabled: true, supported: true, healthy: true, autoRoute: true, dnsHijack: false, fakeIpEnabled: false, dnsHijackedQueries: 0, ipv6ToIpv4Fallbacks: 0, networkGeneration: 1 },
  });
  assert.equal(hPing.ready, true);
  assert.equal(hPing.healthStatus, 'unknown');
  assert.equal(hPing.forwardingReady, undefined);
  assert.ok(hPing.findings.some((f) => f.title === '内核健康状态待确认' && f.detail.includes('旧版内核')));
  const pingLite = capturePresentation(hPing, true, true, true, false);
  assert.equal(pingLite.powerOn, true);
  assert.equal(pingLite.healthy, false, 'unknown ping-only health must NEVER render green healthy');
  assert.equal(pingLite.unconfirmed, true);
  assert.equal(pingLite.failed, false, 'unknown health must NOT render as a hard failure');
  assert.equal(pingLite.label, '系统代理与 TUN 已开启 · 健康待确认');

  // Scenario 11: health fields completely omitted while coreAvailable=true -> stays unknown (never green).
  const missingHealth = buildOverview({
    ...baseline(),
    connection: { processState: 'running', coreAvailable: true, systemProxyEnabled: true, processPid: 42 },
    core: { coreState: 'running' },
    tun: { enabled: false, desiredEnabled: false, supported: true, healthy: true, autoRoute: true, dnsHijack: false, fakeIpEnabled: false, dnsHijackedQueries: 0, ipv6ToIpv4Fallbacks: 0, networkGeneration: 1 },
  });
  assert.equal(missingHealth.ready, true);
  assert.equal(missingHealth.healthStatus, 'unknown');
  assert.equal(missingHealth.forwardingReady, undefined);
  const missingLite = capturePresentation(missingHealth, true, false, false, false);
  assert.equal(missingLite.healthy, false);
  assert.equal(missingLite.unconfirmed, true);
  assert.equal(missingLite.failed, false);
  assert.equal(missingLite.label, '仅系统代理已开启 · 健康待确认');

  // Scenario 14: IPC disconnect followed by healthy recovery clears error state completely.
  const disconnected = buildOverview({
    ...baseline(),
    connection: {
      processState: 'running',
      coreAvailable: false,
      healthProbeErrorCode: 'connection_closed',
      healthProbeError: 'broken pipe',
      systemProxyEnabled: true,
      processPid: 42,
    },
  });
  assert.equal(disconnected.ready, false);
  assert.equal(disconnected.tone, 'error');
  const recovered = buildOverview({
    ...baseline(),
    connection: {
      processState: 'running',
      coreAvailable: true,
      healthy: true,
      healthStatus: 'healthy',
      forwardingReady: true,
      systemProxyEnabled: true,
      processPid: 42,
    },
    core: { coreState: 'running', healthy: true, healthStatus: 'healthy', forwardingReady: true },
    tun: { enabled: true, desiredEnabled: true, supported: true, healthy: true, autoRoute: true, dnsHijack: false, fakeIpEnabled: false, dnsHijackedQueries: 0, ipv6ToIpv4Fallbacks: 0, networkGeneration: 1 },
  });
  assert.equal(recovered.ready, true);
  assert.equal(recovered.tone, 'good');
  assert.equal(capturePresentation(recovered, true, true, true, false).healthy, true);
});
