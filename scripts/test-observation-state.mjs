import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFile } from 'node:fs/promises';
import { SourceTextModule, SyntheticModule, createContext } from 'node:vm';
import ts from 'typescript';

const copy = value => JSON.parse(JSON.stringify(value));
const deferred = () => { let resolve; const promise = new Promise(r => {resolve=r;}); return {promise,resolve}; };
const flow = (id='one',revision=1) => ({flowId:id,revision,network:'tcp',destination:'example.test:443',bytesUp:revision,bytesDown:0,selectionChain:[],relayChain:[]});
const snapshot = (id='engine-a',flows=[flow()]) => ({runtime:{core_instance_id:id,config_revision:1},stats:{connections:flows.length},policies:[],connections:{items:flows}});

// Execute actual stores and lifecycle code. Only the Tauri and sibling-feature
// adapters are substituted; no DOM, host network, or installed kernel is used.
async function harness() {
  const state={generation:1,callbacks:new Map(),warnings:[],successes:[],startGate:null,policyGate:null,readGate:null,reads:0,stats:[],rates:[],runtimeStates:[],policyRefreshes:0,tunRefreshes:0,hostRuntimeStateActive:false,runtimes:[],stopCalls:0,startCalls:0,endpoint:'desktop/zero-control.sock',bindings:[],startEntered:deferred()};
  const stateRune = Object.assign(value => value, { raw: value => value });
  const context=createContext({$state:stateRune,console,Date,Map,Set,setTimeout,clearTimeout});
  const noOp=async()=>{};
  const core={
    startGuiEvents:async()=>{state.startCalls++;state.bindings.push(state.endpoint);state.startEntered.resolve();if(state.startGate)await state.startGate;return {generation:state.generation};},
    stopGuiEvents:async()=>{state.stopCalls++;state.generation++;},appendLog:noOp,
    getGuiObservationSnapshot:async()=>{state.reads++;return state.readGate ? await state.readGate : snapshot();},
    mapRuntimeStateSnapshot:raw=>raw,
  };
  const adapters={
    '@tauri-apps/api/core':{invoke:async()=>null},
    '@tauri-apps/api/event':{listen:async(name,callback)=>{state.callbacks.set(name,callback);return ()=>state.callbacks.delete(name);}},
    '$lib/services/core':core,
    '$lib/services/overview-data.svelte':{overviewData:{isLive:false,setLive(value){this.isLive=value;},applyStatsEvent:value=>state.stats.push(copy(value)),applyRuntimeEvent:value=>state.runtimes.push(copy(value)),applyPolicyEvent(){},applyTrafficRateSample:value=>state.rates.push(copy(value)),refreshPolicyNodes:noOp}},
    '$lib/services/gui-state.svelte':{guiState:{get hostRuntimeStateActive(){return state.hostRuntimeStateActive;},applyRuntimeStateSnapshot:(snap)=>{state.hostRuntimeStateActive=true;state.runtimeStates.push(copy(snap));return true;},refreshPolicyGroups:async()=>{state.policyRefreshes++;if(state.policyGate)await state.policyGate;},refreshTunStatus:async()=>{state.tunRefreshes++;},refreshNodeStateAfterConfigChange:noOp,applyPolicyProbeCompleted(){},probeNetwork:noOp,refreshSelfTest:noOp,setEventStreamLive(){},noteEventStreamHeartbeat(){}}},
    '$lib/services/toast.svelte':{warning(message){state.warnings.push(message);},success(message){state.successes.push(message);}},
  };
  const modules=new Map();
  async function load(url) {
    if(modules.has(url))return modules.get(url);
    const source=await readFile(new URL(url),'utf8');
    const code=ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ESNext}}).outputText;
    const module=new SourceTextModule(code,{context,identifier:url});modules.set(url,module);
    await module.link(async(specifier,reference)=>{
      if(adapters[specifier]) {
        const values=adapters[specifier];
        return new SyntheticModule(Object.keys(values),function(){for(const [key,value] of Object.entries(values))this.setExport(key,value);},{context});
      }
      const target=specifier.startsWith('$lib/') ? new URL(`../src/lib/${specifier.slice(5)}.ts`,import.meta.url) : new URL(`${specifier}.ts`,reference.identifier);
      return load(target.href);
    });
    return module;
  }
  const service=await load(new URL('../src/lib/services/core-events.svelte.ts',import.meta.url).href);
  await service.evaluate();
  const feature=modules.get(new URL('../src/lib/features/observations/connections.svelte.ts',import.meta.url).href).namespace;
  return {state,adapters,service:service.namespace.coreEvents,feature,
    status:(status,response,generation=state.generation)=>state.callbacks.get('gui:event-status')?.({payload:{generation,status,response}}),
    event:(eventType,data,generation=state.generation,sourceEventType=eventType,coreInstanceId)=>state.callbacks.get('gui:event')?.({payload:{generation,event:{eventType,sourceEventType,coreInstanceId,payload:{data}}}}),
  };
}

test('startup buffers events until the returned generation selects the exact stream',async()=>{
  const h=await harness();const gate=deferred();h.state.startGate=gate.promise;
  const starting=h.service.start();await h.state.startEntered.promise;
  h.status('subscribed',snapshot('stale',[flow('stale')]),0);
  h.status('subscribed',snapshot());h.event('connection.updated',flow('one',2));
  assert.equal(h.feature.connectionObservations.activeConnections.length,0);
  gate.resolve();await starting;
  assert.deepEqual(copy(h.feature.connectionObservations.activeConnections).map(f=>[f.flowId,f.revision]),[['one',2]]);
  assert.equal(h.state.runtimes[0].core_instance_id,'engine-a');
});

test('slow policy refresh cannot overwrite newer connection deltas',async()=>{
  const h=await harness();await h.service.start();const gate=deferred();h.state.policyGate=gate.promise;
  h.status('subscribed',snapshot());
  h.event('connection.updated',flow('one',8));
  gate.resolve();await Promise.resolve();await Promise.resolve();
  assert.equal(h.feature.connectionObservations.activeConnections[0].revision,8);
});

test('late snapshot read after stop or reconnect never updates the new scope',async()=>{
  for(const action of ['stop','reconnect']) {
    const h=await harness();await h.service.start();h.status('subscribed',snapshot());
    const gate=deferred();h.state.readGate=gate.promise;
    h.event('core.statusChanged',{healthy:true});assert.equal(h.state.reads,1);
    if(action==='stop')await h.service.stop();else h.status('reconnecting');
    gate.resolve(snapshot('stale'));await Promise.resolve();await Promise.resolve();
    assert.deepEqual(h.state.runtimes.map(r=>r.core_instance_id),['engine-a']);
    assert.equal(h.feature.connectionObservations.activeConnections.length,0);
    assert.equal(h.feature.connectionObservations.drainDeltas().at(-1).type,'snapshot');
  }
});

test('runtime replacement permits a reused flow ID and drops old runtime history',async()=>{
  const h=await harness();await h.service.start();h.status('subscribed',snapshot());
  h.event('connection.closed',flow('one',5));
  assert.equal(h.feature.connectionObservations.connectionHistory.length,1);
  h.status('subscribed',snapshot('engine-b',[flow('one',1)]));
  assert.equal(h.feature.connectionObservations.connectionHistory.length,0);
  h.event('connection.updated',flow('one',2));
  assert.equal(h.feature.connectionObservations.activeConnections[0].revision,2);
});

test('old kernel events cannot overwrite a reused flow or replace its snapshot on the same stream', async () => {
  const h = await harness();
  await h.service.start();
  h.status('subscribed', snapshot('engine-a'));
  h.status('subscribed', snapshot('engine-b'));
  const store = h.feature.connectionObservations;
  store.drainDeltas();
  for (const [type, data] of [
    ['connection.updated', flow('one', 8)],
    ['connection.closed', flow('one', 9)],
    ['connection.started', flow('stale')],
    ['connection.snapshot', []],
  ]) {
    h.event(type, data, 1, type, 'engine-a');
    assert.equal(store.drainDeltas().length, 0, type);
  }
  assert.equal(store.activeConnections[0].coreInstanceId, 'engine-b');
  assert.equal(store.activeConnections[0].revision, 1);
  assert.equal(store.connectionHistory.length, 0);
  h.event('connection.closed', flow('one', 2), 1, 'flow.completed', 'engine-b');
  assert.equal(store.activeConnections.length, 0);
  assert.equal(store.connectionHistory[0].coreInstanceId, 'engine-b');
});

test('untagged host snapshots follow the baseline and legacy baselines do not inherit identity', async () => {
  const h = await harness();
  await h.service.start();
  h.status('subscribed', snapshot());
  const store = h.feature.connectionObservations;
  h.event('connection.snapshot', [flow('next')]);
  assert.equal(store.activeConnections[0].coreInstanceId, 'engine-a');
  h.status('subscribed', { runtime: {}, connections: { items: [flow('legacy')] } });
  assert.equal(store.activeConnections[0].coreInstanceId, undefined);
  h.event('connection.closed', flow('legacy', 2), 1, 'flow.completed', 'engine-a');
  assert.equal(store.activeConnections.length, 1);
  h.event('connection.closed', flow('legacy', 2));
  assert.equal(store.connectionHistory[0].flowId, 'legacy');
});

test('flow target diagnostics survive the subscription baseline and live projections', async () => {
  const h = await harness();
  await h.service.start();
  const fields = { originalIp: '198.18.0.2', hostSource: 'fake_ip', fakeIpReverseStatus: 'hit' };
  h.status('subscribed', snapshot('engine-a', [{ ...flow(), ...fields }]));
  const store = h.feature.connectionObservations;
  const check = item => {
    for (const [key, value] of Object.entries(fields)) assert.equal(item[key], value, key);
  };
  check(store.activeConnections[0]);
  h.event('connection.updated', flow('one', 2));
  check(store.activeConnections[0]);
  h.event('connection.closed', { ...flow('one', 3), ...fields });
  check(store.connectionHistory[0]);
});

test('restarted stream rejects the previous generation and releases listeners',async()=>{
  const h=await harness();await h.service.start();h.status('subscribed',snapshot());
  await h.service.stop();assert.equal(h.state.callbacks.size,0);
  h.state.generation=2;await h.service.start();h.status('subscribed',snapshot('engine-b'));
  h.event('connection.started',flow('stale'),1);h.status('offline',undefined,1);
  assert.equal(h.service.status,'subscribed');
  assert.equal(h.feature.connectionObservations.activeConnections.length,1);
});

test('startup overflow is bounded, visible, and recoverable',async()=>{
  const h=await harness();const gate=deferred();h.state.startGate=gate.promise;
  const starting=h.service.start();await h.state.startEntered.promise;
  for(let i=0;i<2001;i++)h.event('connection.updated',flow());
  gate.resolve();await starting;
  assert.equal(h.service.status,'error');assert.match(h.service.lastError,/overflow/);
  assert.equal(h.state.callbacks.size,0);assert.equal(h.state.stopCalls,1);
  h.state.startGate=null;await h.service.start();h.status('subscribed',snapshot());
  assert.equal(h.service.status,'subscribed');
});

test('rejected stale revisions never escape through the consumer delta queue',async()=>{
  const h=await harness();const store=new h.feature.ConnectionObservations();
  store.apply({type:'started',connection:flow('one',4)});store.drainDeltas();
  store.apply({type:'updated',connection:flow('one',2)});
  store.apply({type:'completed',connection:flow('one',3)});
  assert.equal(store.drainDeltas().length,0);assert.equal(store.activeConnections[0].revision,4);
  store.apply({type:'completed',connection:flow('one',5)});store.drainDeltas();
  store.apply({type:'started',connection:flow('one',1)});
  assert.equal(store.activeConnections.length,0);assert.equal(store.drainDeltas().length,0);
});

test('a slow consumer recovers from a complete bounded projection',async()=>{
  const h=await harness();const store=new h.feature.ConnectionObservations();
  for(let i=0;i<2100;i++)store.apply({type:'started',connection:flow(String(i))});
  const deltas=store.drainDeltas();assert.ok(deltas.length<=2000);
  assert.equal(deltas[0].type,'snapshot');assert.equal(deltas[0].connections.length,500);
  assert.equal(store.activeConnections.length,500);
});

test('connection events while reconnecting cannot repopulate the offline projection',async()=>{
  const h=await harness();await h.service.start();h.status('subscribed',snapshot());
  h.status('reconnecting');h.event('connection.updated',flow('stale',10));
  assert.equal(h.feature.connectionObservations.activeConnections.length,0);
});

test('an invalid fallback response does not recursively issue more queries',async()=>{
  const h=await harness();await h.service.start();h.status('subscribed',snapshot());
  h.state.readGate=Promise.resolve(null);h.event('core.statusChanged',{healthy:true});
  await Promise.resolve();await Promise.resolve();await Promise.resolve();
  assert.equal(h.state.reads,1);
});

test('kernel installation, rollback and endpoint edits rebind the stream and restore rates',async()=>{
  for(const reason of ['core.version_restarted','core.version_rollback','core.endpoint_changed']) {
    const h=await harness();await h.service.start();h.status('offline');
    const oldGeneration=h.state.generation;
    h.state.endpoint='installed/zero-control.sock';
    h.state.callbacks.get('host-network:changed')({payload:{reason}});
    // The queued start waits for the notification's stop/start transaction.
    await h.service.start();
    assert.deepEqual(h.state.bindings,['desktop/zero-control.sock','installed/zero-control.sock']);
    assert.equal(h.state.stopCalls,1);
    h.status('offline',undefined,oldGeneration);h.status('subscribed',snapshot('new-kernel'));
    const rate=h.state.callbacks.get('traffic:rate-sampled');
    rate({payload:{generation:oldGeneration,stable:true,downloadBytesPerSec:999999}});
    assert.equal(h.state.rates.length,0);
    rate({payload:{generation:h.state.generation,stable:true,sampledAtUnixMs:Date.now(),downloadBytesPerSec:12000}});
    assert.equal(h.service.status,'subscribed');assert.equal(h.state.rates.at(-1).downloadBytesPerSec,12000);
    assert.equal(h.state.callbacks.size,9);
  }
});

test('ordinary host network changes preserve the stream and late notifications cannot revive a stopped stream',async()=>{
  const h=await harness();await h.service.start();h.status('subscribed',snapshot());
  const callback=h.state.callbacks.get('host-network:changed');
  callback({payload:{reason:'system_proxy.enabled'}});await h.service.start();
  assert.equal(h.state.startCalls,1);assert.equal(h.state.stopCalls,0);
  const stopping=h.service.stop();callback({payload:{reason:'core.version_restarted'}});
  await stopping;await new Promise(resolve=>setTimeout(resolve,0));
  assert.equal(h.state.startCalls,1);assert.equal(h.state.callbacks.size,0);
});

test('automatic restart reports each capture failure and ignores a late notification after stop', async () => {
  const h=await harness();await h.service.start();
  const callback=h.state.callbacks.get('core:process-restarted');
  callback({payload:{capture:{tunRestoreError:null,systemProxyRestoreError:null}}});
  assert.deepEqual(h.state.warnings,[]);
  const capture={
    tunRestoreError:{code:'tun_restore_unconfirmed',message:'TUN 尚未就绪'},
    systemProxyRestoreError:{code:'system_proxy_ownership_changed',message:'系统代理已由外部更改'},
  };
  callback({payload:{capture}});
  assert.deepEqual(h.state.warnings,[
    '内核重启后 TUN 恢复失败：TUN 尚未就绪',
    '内核重启后系统代理恢复失败：系统代理已由外部更改',
  ]);
  await h.service.stop();
  callback({payload:{capture}});
  assert.equal(h.state.warnings.length,2);
  assert.equal(h.state.callbacks.size,0);
});

test('startup buffers early traffic rate samples until the active generation resolves', async () => {
  const h=await harness();
  const gate=deferred();
  h.state.startGate=gate.promise;
  const starting=h.service.start();
  await h.state.startEntered.promise;
  const rate=h.state.callbacks.get('traffic:rate-sampled');
  rate({payload:{generation:0,stable:true,sampledAtUnixMs:1000,downloadBytesPerSec:999}});
  rate({payload:{generation:h.state.generation,stable:true,sampledAtUnixMs:2000,downloadBytesPerSec:42000}});
  assert.equal(h.state.rates.length,0);
  gate.resolve();
  await starting;
  assert.equal(h.state.rates.length,1);
  assert.equal(h.state.rates[0].downloadBytesPerSec,42000);
});

test('runtime:state host pushes hydrate guiState and suppress redundant policy/TUN fan-out queries', async () => {
  const h=await harness();
  await h.service.start();
  const push=h.state.callbacks.get('runtime:state');
  assert.ok(push);
  push({payload:{seq:1,eventStreamStatus:'subscribed'}});
  assert.equal(h.state.runtimeStates.length,1);
  assert.equal(h.state.hostRuntimeStateActive,true);

  h.event('policy.selected',{policyTag:'auto',selected:'jp-01'});
  h.event('tun.statusChanged',{state:'started'});
  assert.equal(h.state.policyRefreshes,0);
  assert.equal(h.state.tunRefreshes,0);
});

test('degraded core.statusChanged preserves live telemetry while engine.stopped clears it', async () => {
  const h=await harness();
  await h.service.start();
  h.status('subscribed',snapshot());
  h.event('core.statusChanged',{healthy:true},h.state.generation,'engine.started');
  assert.equal(h.adapters['$lib/services/overview-data.svelte'].overviewData.isLive,true);

  h.event('core.statusChanged',{healthy:false,healthStatus:'degraded',processAlive:true},h.state.generation,'engine.health');
  assert.equal(h.adapters['$lib/services/overview-data.svelte'].overviewData.isLive,true);

  h.event('core.statusChanged',{healthy:false},h.state.generation,'engine.stopped');
  assert.equal(h.adapters['$lib/services/overview-data.svelte'].overviewData.isLive,false);
});

test('native theme updates coalesce, stay ordered and retry a rejected write', async () => {
  const writes = [];
  const windows = [];
  const gate = deferred();
  let failure = false;
  const adapters = {
    '$app/environment': { browser: true },
    './store.svelte': { store: {} },
    '@tauri-apps/api/tray': { TrayIcon: { getById: async () => null } },
    '@tauri-apps/api/window': { getCurrentWindow: () => ({ setIcon: async bytes => windows.push(bytes[0]) }) },
    '@tauri-apps/api/core': { invoke: async (name, { iconBytes }) => {
      assert.equal(name, 'tray_set_theme_icon');
      writes.push(iconBytes[0]);
      if (failure) throw new Error('tray unavailable');
      await gate.promise;
    } },
  };
  const context = createContext({
    console,
    document: { documentElement: { classList: { toggle() {} } }, querySelector: () => null },
    window: { __TAURI_INTERNALS__: {}, matchMedia: () => ({ matches: true }) },
    fetch: async path => ({ ok: true, arrayBuffer: async () => [path === '/app-icon.png' ? 1 : 2] }),
  });
  const source = await readFile(new URL('../src/lib/services/theme.svelte.ts', import.meta.url), 'utf8');
  const code = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  const theme = new SourceTextModule(code, { context });
  await theme.link(async specifier => {
    const values = adapters[specifier];
    return new SyntheticModule(Object.keys(values), function () {
      for (const [key, value] of Object.entries(values)) this.setExport(key, value);
    }, { context });
  });
  await theme.evaluate();
  const { applyTheme } = theme.namespace;
  const settle = () => new Promise(resolve => setImmediate(resolve));
  applyTheme('dark');
  await settle();
  for (let i = 0; i < 100; i++) applyTheme('system');
  applyTheme('light');
  await settle();
  assert.deepEqual(writes, [1]);
  gate.resolve();
  await settle();
  applyTheme('light');
  await settle();
  assert.deepEqual(writes, [1, 2]);
  failure = true;
  applyTheme('dark');
  await settle();
  failure = false;
  applyTheme('dark');
  await settle();
  assert.deepEqual(writes, [1, 2, 1, 1]);
  assert.deepEqual(windows, writes);
});


test('watchdog phases are host-owned, not inferred from event loss or child readiness', async () => {
  const h = await harness();
  await h.service.start();
  const health = h.state.callbacks.get('core:process-health');
  const exit = h.state.callbacks.get('core:process-exited');
  const started = h.state.callbacks.get('core:process-restarted');
  h.status('reconnecting');
  h.status('offline');
  assert.equal(h.service.processPhase, 'unknown');
  health({payload:{generation:9,phase:'unconfirmed'}});
  assert.equal(h.service.processPhase, 'unconfirmed');
  assert.deepEqual(h.state.warnings, []);
  exit({payload:{generation:9,reason:'watchdog',code:null}});
  assert.equal(h.service.processPhase, 'exited');
  assert.match(h.state.warnings[0], /持续无响应/);
  health({payload:{generation:9,phase:'reconnecting'}});
  assert.equal(h.service.processPhase, 'reconnecting');
  started({payload:{generation:10,capture:{tunRestoreError:null,systemProxyRestoreError:null}}});
  health({payload:{generation:9,phase:'recovered'}});
  exit({payload:{generation:9,reason:'crashed',code:23}});
  assert.equal(h.service.processPhase, 'verifying');
  assert.deepEqual(h.state.successes, []);
  assert.equal(h.state.warnings.length, 1);
  health({payload:{generation:10,phase:'recovered'}});
  assert.equal(h.service.processPhase, 'recovered');
  assert.equal(h.state.successes.length, 1);
  h.status('offline');
  assert.equal(h.service.processPhase, 'recovered');
  started({payload:{generation:11,capture:{tunRestoreError:{message:'未确认'}}}});
  assert.equal(h.service.processPhase, 'capture_failed');
  assert.equal(h.state.successes.length, 1);
  await h.service.stop();
  health({payload:{generation:12,phase:'recovered'}});
  assert.equal(h.service.processPhase, 'unknown');
  assert.equal(h.state.successes.length, 1);
});

test('hidden overviewData coalesces 1Hz reactive writes while preserving full history, session bytes, and live transitions', async () => {
  const stateRune = Object.assign(value => value, { raw: value => value });
  const context = createContext({ $state: stateRune, console, Date, Map, Set, Math, Number, Array });
  const source = await readFile(new URL('../src/lib/services/overview-data.svelte.ts', import.meta.url), 'utf8');
  const code = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  const mod = new SourceTextModule(code, { context });
  await mod.link(async specifier => {
    if (specifier === '$lib/services/core') {
      return new SyntheticModule(['getCorePolicies'], function () {
        this.setExport('getCorePolicies', async () => ({}));
      }, { context });
    }
    return new SyntheticModule([], () => {}, { context });
  });
  await mod.evaluate();
  const { overviewData } = mod.namespace;

  // Establish visible live baseline and active capture session.
  overviewData.applyTrafficRateSample({
    uploadBytesPerSec: 1_000_000,
    downloadBytesPerSec: 2_000_000,
    totalUploadBytes: 10_000,
    totalDownloadBytes: 20_000,
    connectionCount: 3,
    sampledAtUnixMs: 100_000,
    stable: true,
  });
  overviewData.beginCaptureSession();
  const visibleHistoryRef = overviewData.speedHistory;
  const visibleConnRef = overviewData.connectionHistory;

  // Hide main window and push 120 1Hz samples.
  overviewData.setVisible(false);
  for (let i = 1; i <= 120; i++) {
    overviewData.applyTrafficRateSample({
      uploadBytesPerSec: i * 100_000,
      downloadBytesPerSec: i * 200_000,
      totalUploadBytes: 10_000 + i * 1_000,
      totalDownloadBytes: 20_000 + i * 2_000,
      connectionCount: 3 + (i % 5),
      sampledAtUnixMs: 100_000 + i * 1_000,
      stable: true,
    });
  }

  // Reactive public fields remained completely untouched while hidden (0 repaints),
  // while non-reactive freshness accessors still reflect the newest sample.
  assert.equal(overviewData.speedHistory, visibleHistoryRef);
  assert.equal(overviewData.connectionHistory, visibleConnRef);
  assert.equal(overviewData.totalDownBytes, 20_000);
  assert.equal(overviewData.captureSessionDownBytes, 0);
  assert.equal(overviewData.lastSampleAtUnixMs, 100_000);
  assert.equal(overviewData.latestSampleAtUnixMs, 220_000);
  assert.equal(overviewData.latestIsLive, true);

  // Stale pull while hidden must not overwrite newer hidden push.
  assert.equal(overviewData.applyTrafficRateSample({
    uploadBytesPerSec: 0,
    downloadBytesPerSec: 0,
    totalUploadBytes: 10_000,
    totalDownloadBytes: 20_000,
    connectionCount: 0,
    sampledAtUnixMs: 150_000,
    stable: true,
  }, { source: 'pull' }), false);

  // Resume visibility -> one atomic flush restores full 120-sample curve and session totals.
  overviewData.setVisible(true);
  assert.equal(overviewData.speedHistory.length, 300);
  assert.equal(overviewData.speedHistory.at(-1).up, 12);
  assert.equal(overviewData.speedHistory.at(-1).down, 24);
  assert.equal(overviewData.speedHistory.at(-120).up, 0.1);
  assert.equal(overviewData.totalUpBytes, 130_000);
  assert.equal(overviewData.totalDownBytes, 260_000);
  assert.equal(overviewData.captureSessionUpBytes, 120_000);
  assert.equal(overviewData.captureSessionDownBytes, 240_000);
  assert.equal(overviewData.lastSampleAtUnixMs, 220_000);

  // Hidden disconnect transition must not be overwritten by earlier hidden samples.
  overviewData.setVisible(false);
  overviewData.applyTrafficRateSample({
    uploadBytesPerSec: 500_000,
    downloadBytesPerSec: 500_000,
    totalUploadBytes: 131_000,
    totalDownloadBytes: 261_000,
    connectionCount: 1,
    sampledAtUnixMs: 221_000,
    stable: true,
  });
  overviewData.setLive(false);
  assert.equal(overviewData.latestIsLive, false);
  assert.equal(overviewData.isLive, true);
  overviewData.setVisible(true);
  assert.equal(overviewData.isLive, false);
});

test('hidden overviewDigest coalesces 1Hz updates and flushes the latest digest on resume', async () => {
  const stateRune = Object.assign(value => value, { raw: value => value });
  const context = createContext({ $state: stateRune, console });
  const source = await readFile(new URL('../src/lib/features/observations/overview-digest.svelte.ts', import.meta.url), 'utf8');
  const code = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
  const mod = new SourceTextModule(code, { context });
  await mod.link(async specifier => {
    if (specifier === '@tauri-apps/api/core') {
      return new SyntheticModule(['invoke'], function () {
        this.setExport('invoke', async () => null);
      }, { context });
    }
    return new SyntheticModule([], () => {}, { context });
  });
  await mod.evaluate();
  const { overviewDigest } = mod.namespace;

  const makeDigest = seq => ({
    generation: 1,
    sampledAtUnixMs: 100_000 + seq * 1_000,
    activeConnections: seq,
    outboundDistribution: { total: seq, buckets: [] },
    topHosts: { totalBytes: seq * 10, items: [] },
    topProcesses: { totalBytes: seq * 10, items: [] },
    dnsSummary: { total: seq, buckets: [], recent: [] },
  });

  overviewDigest.apply(makeDigest(1));
  const initialRef = overviewDigest.digest;
  overviewDigest.setVisible(false);
  for (let i = 2; i <= 60; i++) overviewDigest.apply(makeDigest(i));
  assert.equal(overviewDigest.digest, initialRef);
  // Stale pull while hidden is still rejected against the buffered latest timestamp.
  assert.equal(overviewDigest.apply(makeDigest(10), { source: 'pull' }), false);

  overviewDigest.setVisible(true);
  assert.equal(overviewDigest.digest.activeConnections, 60);
  assert.equal(overviewDigest.digest.sampledAtUnixMs, 160_000);
});
