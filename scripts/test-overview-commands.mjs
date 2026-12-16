import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFile } from 'node:fs/promises';
import { SourceTextModule, SyntheticModule, createContext } from 'node:vm';
import ts from 'typescript';
import { buildOverview } from '../src/lib/components/overview/model.ts';

// Exercise the real store methods with command/query adapters replaced at the
// import boundary. These tests do not launch a kernel or change the host network.
async function harness(environment = {}, { ready = true } = {}) {
  const state = {
    connection: { state:'connected',processState:'running',coreAvailable:true,systemProxyEnabled:true },
    mode: { currentMode:'rule',availableModes:['rule','global','direct'] },
    tun: { key:'tun',supported:true,enabled:true,desiredEnabled:true,healthy:true,addresses:[],ipv4Egress:{availability:'available'},ipv6Egress:{availability:'available'} },
    groups: [{name:'manual',scope:{profileId:'main',configRevision:'11',coreInstanceId:1},kind:'selector',selected:'a',outbounds:[{tag:'a'},{tag:'b'},{tag:'auto',type:'urltest'}]}, {name:'auto',kind:'urltest',selected:'a',outbounds:[{tag:'a'}]}],
    reject: false, readFailure: false, connectionReadFailure: false, connectionReads: 0, connectionWait: null, modeWait: null, groupsWait: null, calls: [], notifications: [], wait: null,
  };
  const copy = value => structuredClone(value);
  const command = async (name, effect) => { state.calls.push(name); if (state.wait) await state.wait; if (state.reject) throw new Error('command rejected'); effect(); };
  const core = {
    getGuiSelfTestSnapshot: async()=>({ready:true,checks:[],blockingIssues:[],activeProxyConfigId:'main'}),
    getGuiConnectionStatus: async()=>{state.connectionReads++;const fail=state.connectionReadFailure;const snapshot=copy(state.connection);if(state.connectionWait)await state.connectionWait;if(fail)throw new Error('status timeout');return snapshot;},
    getGuiProxyModeStatus: async()=>{const snapshot=copy(state.mode);if(state.modeWait)await state.modeWait;return snapshot;},
    guiSetProxyMode: async (mode,_restart,globalOutbound)=>{await command('mode',()=>{state.mode.currentMode=mode;if(globalOutbound&&!state.ignoreTarget)state.mode.globalOutbound=globalOutbound;});return copy(state.mode);},
    guiSelectPolicy: async (group,target,scope)=>{
      state.calls.push('policy');state.sentScope=copy(scope);
      if(state.wait)await state.wait;
      if(state.reject)return {accepted:false,message:'not accepted'};
      state.groups.find(item=>item.name===group).selected=target;
      return {accepted:true,policyTag:group,targetTag:target,selected:target};
    },
    getGuiCoreOverview: async()=>({coreState:'running'}),
    getGuiRuntimeState: undefined,
    getGuiPolicyGroups: async()=>{if(state.readFailure)throw new Error('query failed');const snapshot=copy(state.groups);if(state.groupsWait)await state.groupsWait;return snapshot;},
    getConfigProxyNodes: async()=>[], getConfigPolicyGroups:async()=>copy(state.groups),
    getGuiZeroCapabilities:async()=>({available:true,features:['query']}),
    getGuiDeviceLoad:async()=>null,
    getGuiRecentDnsQueries:async()=>[],
    guiNetworkProbe:async()=>({ip:'192.0.2.1'}),trayUpdateStatus:async(...args)=>{state.tray=args;},
    getAppConfig:async()=>({core:{autoConnect:false},tun:{enabled:state.tun.desiredEnabled}}),
    enableSystemProxy:async()=>command('proxy-on',()=>{if(!state.ignoreOwnership)state.connection.systemProxyEnabled=true;state.connection.systemProxyActualEnabled=true;}),
    disableSystemProxy:async()=>command('proxy-off',()=>{state.connection.systemProxyEnabled=false;}),
    resetSystemProxy:async()=>command('proxy-reset',()=>{state.connection.systemProxyEnabled=false;state.connection.systemProxyActualEnabled=false;}),
    guiConnect:async()=>{await command('connect',()=>{state.connection.systemProxyEnabled=true;});return copy(state.connection);},
    guiDisconnect:async()=>{await command('disconnect',()=>{state.connection.systemProxyEnabled=false;});return copy(state.connection);},
    startCoreProcess:async()=>{},restartCoreProcess:async()=>{},
  };
  const tun = {
    getGuiTunStatus:async()=>copy(state.tun),
    recoverGuiTun:async()=>{await command('tun-recover',()=>{state.tun.healthy=true;});return copy(state.tun);},
    enableGuiTun:async()=>{await command('tun-on',()=>{state.tun.enabled=state.tun.desiredEnabled=true;});return copy(state.tun);},
    disableGuiTun:async()=>{await command('tun-off',()=>{state.tun.enabled=state.tun.desiredEnabled=false;});return copy(state.tun);},
  };
  const stateRune = Object.assign(value => value, { raw: value => value });
  const context = createContext({ $state:stateRune,console:{warn(){}},Date,Set,Map,setTimeout,clearTimeout,setInterval,clearInterval,...environment });
  const adapters = { './core':core, './tun':tun, './toast.svelte':{error(message){state.notifications.push(['error',message]);},success(message){state.notifications.push(['success',message]);},warning(message){state.notifications.push(['warning',message]);}}, './telemetry':{tracedOperation:async(_area,_name,action)=>action()} };
  const cache=new Map();
  async function load(url) {
    if(cache.has(url))return cache.get(url);
    const source=await readFile(url.endsWith('/gui-state.svelte.ts') && process.env.OVERVIEW_STORE_BASELINE ? process.env.OVERVIEW_STORE_BASELINE : new URL(url),'utf8');
    const code=url.endsWith('.ts') ? ts.transpileModule(source,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.ESNext}}).outputText : source;
    const module=new SourceTextModule(code,{context,identifier:url});cache.set(url,module);
    await module.link(async(specifier,ref)=>{
      if(adapters[specifier]) {
        const exports=adapters[specifier];
        return new SyntheticModule(Object.keys(exports),function(){for(const [key,value] of Object.entries(exports))this.setExport(key,value);},{context});
      }
      if (specifier.startsWith('$lib/')) {
        const path = specifier.slice(5);
        return load(new URL(`../src/lib/${path.match(/\.(ts|js)$/) ? path : `${path}.ts`}`, import.meta.url).href);
      }
      return load(new URL(specifier.match(/\.(ts|js)$/)?specifier:`${specifier}.ts`,ref.identifier).href);
    });
    return module;
  }
  const module=await load(new URL('../src/lib/services/gui-state.svelte.ts',import.meta.url).href);
  await module.evaluate();
  const gui=module.namespace.guiState;
  if (ready) {
    gui.isInitializing=false;
    await gui.refreshAll();
  }
  const tray=await load(new URL('../src/lib/services/tray-actions.ts',import.meta.url).href);
  await tray.evaluate();
  return {state,gui,handleTrayAction:tray.namespace.handleTrayAction};
}

test('startup unlocks the shell while runtime observations continue in the background', async t => {
  const {gui,state}=await harness({}, {ready:false});t.after(()=>gui.destroy());
  let finishConnection;
  state.connectionWait=new Promise(resolve=>{finishConnection=resolve;});

  const initialization=gui.initialize();
  await Promise.resolve();

  assert.equal(gui.isInitializing,false);
  assert.equal(gui.connection,null);
  assert.equal(gui.canConnect,false);
  assert.equal(gui.canStartCore,false);
  assert.equal(gui.canEnableSystemProxy,false);
  assert.equal(gui.canEnableTun,false);

  finishConnection();
  await initialization;
  assert.ok(gui.connection);
});

test('an unguarded OS proxy remains visible and is not silently taken over', async t => {
  const {gui,state}=await harness();t.after(()=>gui.destroy());
  state.connection.systemProxyEnabled=false;
  state.connection.systemProxyActualEnabled=true;
  state.tun.enabled=state.tun.desiredEnabled=false;
  await gui.refreshAll();
  assert.equal(gui.isSystemProxyEnabled,true);
  assert.equal(gui.isCaptureEnabled,true);
  assert.equal(gui.isConnected,false);
  assert.equal(gui.canDisableSystemProxy,false);
  const result=await gui.toggleSystemProxy();
  assert.equal(result.ok,false);
  assert.match(result.message,/未由本应用接管/);
  assert.deepEqual(state.calls,[]);
});

test('capture session uses actual proxy state independently of ownership and spans TUN', async t => {
  const {gui,state}=await harness();t.after(()=>gui.destroy());
  for(const [owned,actual,tun,expected] of [
    [false,true,false,true],[true,true,false,true],[true,false,false,false],
    [false,false,true,true],[false,false,false,false],
  ]) {
    Object.assign(state.connection,{systemProxyEnabled:owned,systemProxyActualEnabled:actual});
    state.tun.enabled=state.tun.desiredEnabled=tun;
    await gui.refreshAll();
    assert.equal(gui.isCaptureEnabled,expected,JSON.stringify({owned,actual,tun}));
  }
});

test('explicit takeover establishes ownership and reset clears an unmanaged proxy without touching TUN', async t => {
  const {gui,state}=await harness();t.after(()=>gui.destroy());
  state.connection.systemProxyEnabled=false;state.connection.systemProxyActualEnabled=true;
  await gui.refreshAll();
  assert.equal(gui.hasUnmanagedSystemProxy,true);
  assert.equal((await gui.enableSystemProxy()).ok,true);
  assert.equal(gui.hasUnmanagedSystemProxy,false);
  state.connection.systemProxyEnabled=false;await gui.refreshConnectionStatus();
  assert.equal((await gui.resetSystemProxy()).ok,true);
  assert.equal(gui.isSystemProxyEnabled,false);assert.equal(gui.isTunEnabled,true);
  assert.deepEqual(state.calls,['proxy-on','proxy-reset']);
});

test('reset does not require a ready kernel or active configuration and blocks duplicate commands', async t => {
  const {gui,state}=await harness();t.after(()=>gui.destroy());
  gui.selfTest=null;state.connection.coreAvailable=false;state.connection.processState='stopped';
  state.connection.systemProxyEnabled=false;state.connection.systemProxyActualEnabled=true;
  await gui.refreshConnectionStatus();
  assert.equal(gui.canEnableSystemProxy,false);assert.equal(gui.canResetSystemProxy,true);
  let finish;state.wait=new Promise(resolve=>finish=resolve);
  const first=gui.resetSystemProxy();
  assert.equal(gui.isSwitchingSystemProxy,true);
  assert.equal((await gui.resetSystemProxy()).ok,false);
  assert.equal((await gui.enableSystemProxy()).ok,false);
  finish();assert.equal((await first).ok,true);
  assert.deepEqual(state.calls,['proxy-reset']);
});

test('takeover requires ownership readback and reset reports failures without hiding the proxy', async t => {
  const {gui,state}=await harness();t.after(()=>gui.destroy());
  state.connection.systemProxyEnabled=false;state.connection.systemProxyActualEnabled=true;
  await gui.refreshConnectionStatus();state.ignoreOwnership=true;
  assert.equal((await gui.enableSystemProxy()).ok,false);
  state.reject=true;assert.equal((await gui.resetSystemProxy()).ok,false);
  assert.equal(gui.hasUnmanagedSystemProxy,true);assert.equal(gui.isSwitchingSystemProxy,false);
  state.reject=false;state.connectionReadFailure=true;
  assert.equal((await gui.resetSystemProxy()).ok,false);
  assert.equal(state.notifications.some(([kind])=>kind==='success'),false);
});

test('mode request is serialized and failures retain confirmed mode with a returned error',async()=>{
  const {gui,state}=await harness();let finish;state.wait=new Promise(resolve=>{finish=resolve;});
  const first=gui.setProxyMode('global');
  assert.equal(gui.proxyMode.currentMode,'rule');assert.equal(gui.isSwitchingMode,true);
  assert.equal((await gui.setProxyMode('direct')).ok,false);
  state.reject=true;finish();const result=await first;
  assert.equal(result.ok,false);assert.match(result.message,/rejected/);
  assert.equal(gui.proxyMode.currentMode,'rule');assert.equal(gui.isSwitchingMode,false);
  assert.deepEqual(state.calls,['mode']);
});
test('only selector direct members may be chosen, including nested group tags',async()=>{
  const {gui,state}=await harness();
  assert.equal((await gui.selectPolicy('auto','a')).ok,false);
  assert.equal((await gui.selectPolicy('manual','foreign')).ok,false);
  assert.equal(state.calls.length,0);
  assert.equal((await gui.selectPolicy('manual','auto')).ok,true);
  assert.equal(gui.policyGroups[0].selected,'auto');
});
test('selection binds the displayed scope and rejects missing or replaced scope even for identical names',async()=>{
  const {gui,state}=await harness();
  const original=structuredClone(gui.policyGroups[0].scope);
  state.groups[0].scope.profileId='other';
  assert.equal((await gui.selectPolicy('manual','b')).ok,false);
  assert.deepEqual(state.sentScope,original);
  delete gui.policyGroups[0].scope;
  assert.equal((await gui.selectPolicy('manual','a')).ok,false);
  assert.deepEqual(state.calls,['policy']);
});
test('rejected selection leaves state unchanged while accepted but unreadable selection is unconfirmed',async()=>{
  const {gui,state}=await harness();state.reject=true;
  const rejected=await gui.selectPolicy('manual','b');
  assert.equal(rejected.ok,false);assert.equal(rejected.message.includes('not accepted'),false);
  assert.equal(gui.policyGroups[0].selected,'a');
  state.reject=false;state.readFailure=true;
  const result=await gui.selectPolicy('manual','b');
  assert.equal(result.ok,false);assert.match(result.message,/尚未确认/);
  assert.equal(state.groups[0].selected,'b');assert.equal(gui.policyGroups[0].selected,'a');
  assert.equal(gui.policyGroupsError,'query failed');assert.equal(gui.isSelectingPolicy,false);
});
test('failed TUN close preserves enabled and desired state; successful close leaves system proxy enabled',async()=>{
  const {gui,state}=await harness();state.reject=true;
  assert.equal((await gui.toggleTun()).ok,false);
  assert.equal(gui.isTunSwitchOn,true);assert.equal(gui.isSwitchingTun,false);
  state.reject=false;assert.equal((await gui.toggleTun()).ok,true);
  assert.equal(gui.isTunSwitchOn,false);assert.equal(gui.isSystemProxyEnabled,true);
  assert.deepEqual(state.calls,['tun-off','tun-off']);
});
test('system proxy failure is returned; successful close does not touch TUN',async()=>{
  const {gui,state}=await harness();state.reject=true;
  assert.equal((await gui.toggleSystemProxy()).ok,false);assert.equal(gui.isSystemProxyEnabled,true);
  state.reject=false;assert.equal((await gui.toggleSystemProxy()).ok,true);
  assert.equal(gui.isSystemProxyEnabled,false);assert.equal(gui.isTunSwitchOn,true);
});

test('accepted proxy command with failed readback reports uncertainty without success toast',async()=>{
  const {gui,state}=await harness();state.connectionReadFailure=true;
  const result=await gui.toggleSystemProxy();
  assert.equal(result.ok,false);assert.match(result.message,/尚未确认/);
  assert.equal(state.connection.systemProxyEnabled,false);
  assert.equal(state.notifications.some(([kind])=>kind==='success'),false);
  assert.equal(state.notifications.at(-1)[0],'warning');
});
test('enabled but unhealthy readback never confirms a successful TUN enable',async()=>{
  const {gui,state}=await harness();state.tun.enabled=state.tun.desiredEnabled=false;
  await gui.refreshTunStatus();state.tun.healthy=false;
  const result=await gui.toggleTun();assert.equal(result.ok,false);
  assert.equal(gui.isTunEnabled,true);assert.equal(gui.tunStatus.healthy,false);
  assert.equal(state.notifications.some(([kind])=>kind==='success'),false);
});

const settled = () => new Promise(resolve => setImmediate(resolve));
const viewOf = gui => buildOverview({ now:Date.now(),connection:gui.connection,connectionAt:gui.connectionUpdatedAt,connectionError:gui.connectionError,
  core:gui.coreOverview,tun:gui.tunStatus,tunError:gui.tunStatusError,selfTest:gui.selfTest,selfTestAt:gui.selfTestUpdatedAt,
  mode:gui.proxyMode,groups:gui.policyGroups,groupsAt:gui.policyGroupsUpdatedAt,groupsError:gui.policyGroupsError });

test('unchanged running kernel stays confirmed beyond 15 seconds without status events',async t=>{
  t.mock.timers.enable({apis:['Date','setInterval','setTimeout'],now:100_000});
  const {gui,state}=await harness();t.after(()=>gui.destroy());
  await gui.initialize();await gui.initialize();
  const initialReads=state.connectionReads;
  for(let step=0;step<6;step++) {
    t.mock.timers.tick(5000);await settled();
    assert.equal(viewOf(gui).stale,false);
    assert.equal(viewOf(gui).groupsReady,true);
    assert.equal(gui.canRestartCore,true);
  }
  assert.equal(state.connectionReads,initialReads+6,'one observer must own polling across repeated initialization');
  assert.deepEqual(state.calls,[],'observation must not submit proxy, TUN, mode or lifecycle commands');
});

test('healthy live event stream reduces periodic polling while keeping state confirmed and resumes recovery on drop', async t => {
  t.mock.timers.enable({ apis: ['Date', 'setInterval', 'setTimeout'], now: 200_000 });
  const { gui, state } = await harness();
  t.after(() => gui.destroy());
  await gui.initialize();

  gui.setEventStreamLive(true);
  const startReads = state.connectionReads;
  for (let step = 0; step < 5; step++) {
    t.mock.timers.tick(5000);
    gui.noteEventStreamHeartbeat(Date.now());
    await settled();
    assert.equal(viewOf(gui).stale, false);
    assert.equal(viewOf(gui).groupsReady, true);
  }
  const liveReads = state.connectionReads - startReads;
  assert.equal(liveReads, 2, 'live event stream polls connection status every 10s instead of 5s');

  gui.setEventStreamLive(false);
  const afterDropStart = state.connectionReads;
  t.mock.timers.tick(5000);
  await settled();
  assert.equal(state.connectionReads - afterDropStart, 1);
});

test('periodic observation yields to active commands and resumes without depending on lifecycle events',async t=>{
  t.mock.timers.enable({apis:['Date','setInterval','setTimeout'],now:100_000});
  const {gui,state}=await harness();t.after(()=>gui.destroy());await gui.initialize();
  const initialReads=state.connectionReads;
  for(const flag of ['isStartingCore','isStoppingCore','isConnecting','isDisconnecting','isSwitchingSystemProxy','isSwitchingTun','isSwitchingMode','isSelectingPolicy']) {
    gui[flag]=true;t.mock.timers.tick(5000);await settled();
    assert.equal(state.connectionReads,initialReads,flag);gui[flag]=false;
  }
  // An observed transition must still be polled after the local command ends.
  gui.connection={...gui.connection,processState:'starting'};
  t.mock.timers.tick(5000);await settled();
  assert.equal(state.connectionReads,initialReads+1);assert.equal(viewOf(gui).stale,false);
  assert.equal(gui.connection.processState,'running');assert.deepEqual(state.calls,[]);
});

test('hidden application pauses observation and visibility or focus immediately refreshes it',async t=>{
  t.mock.timers.enable({apis:['Date','setInterval','setTimeout'],now:100_000});
  const document=Object.assign(new EventTarget(),{visibilityState:'visible'});const window=new EventTarget();
  const {gui,state}=await harness({document,window});t.after(()=>gui.destroy());await gui.initialize();
  const initialReads=state.connectionReads;document.visibilityState='hidden';
  t.mock.timers.tick(60_000);await settled();
  assert.equal(state.connectionReads,initialReads);assert.equal(viewOf(gui).stale,true);
  document.visibilityState='visible';document.dispatchEvent(new Event('visibilitychange'));await settled();
  assert.equal(viewOf(gui).stale,false);assert.equal(state.connectionReads,initialReads+1);
  window.dispatchEvent(new Event('focus'));await settled();assert.equal(state.connectionReads,initialReads+2);
  gui.destroy();window.dispatchEvent(new Event('focus'));t.mock.timers.tick(60_000);await settled();
  assert.equal(state.connectionReads,initialReads+2);
});

test('focus refresh keeps an old policy snapshot neutral while its query is pending',async t=>{
  t.mock.timers.enable({apis:['Date','setInterval','setTimeout'],now:100_000});
  const document=Object.assign(new EventTarget(),{visibilityState:'visible'});const window=new EventTarget();
  const {gui,state}=await harness({document,window});t.after(()=>gui.destroy());await gui.initialize();
  document.visibilityState='hidden';t.mock.timers.tick(60_000);await settled();
  let finish;state.groupsWait=new Promise(resolve=>{finish=resolve;});
  document.visibilityState='visible';document.dispatchEvent(new Event('visibilitychange'));await settled();
  const pending=viewOf(gui);
  assert.equal(pending.stale,false);assert.equal(pending.groupsReady,false);assert.equal(pending.groupsPending,true);
  assert.equal(pending.findings.some(finding=>finding.target==='nodes'),false);
  state.groupsWait=null;finish();await settled();
  assert.equal(viewOf(gui).groupsReady,true);
});

test('slow observations do not overlap and stop does not accept a late connection response',async t=>{
  t.mock.timers.enable({apis:['Date','setInterval','setTimeout'],now:100_000});
  const {gui,state}=await harness();t.after(()=>gui.destroy());await gui.initialize();
  let finish;state.connectionWait=new Promise(resolve=>{finish=resolve;});
  const initialReads=state.connectionReads;const confirmedAt=gui.connectionUpdatedAt;
  t.mock.timers.tick(5000);await settled();t.mock.timers.tick(20_000);await settled();
  assert.equal(state.connectionReads,initialReads+1);assert.equal(viewOf(gui).stale,true);
  gui.destroy();finish();await settled();
  assert.equal(gui.connectionUpdatedAt,confirmedAt);
  t.mock.timers.tick(60_000);await settled();assert.equal(state.connectionReads,initialReads+1);
});

test('query failure stays uncertain and recovery is observed without a new core event',async t=>{
  t.mock.timers.enable({apis:['Date','setInterval','setTimeout'],now:100_000});
  const {gui,state}=await harness();t.after(()=>gui.destroy());await gui.initialize();
  state.connectionReadFailure=true;t.mock.timers.tick(5000);await settled();
  assert.equal(viewOf(gui).stale,true);assert.equal(gui.connectionError,'status timeout');
  assert.equal(gui.canRestartCore,true,'owned process recovery must remain available');
  state.connectionReadFailure=false;t.mock.timers.tick(5000);await settled();
  assert.equal(viewOf(gui).stale,false);assert.equal(gui.connectionError,null);
});

test('older failed query cannot overwrite a newer confirmed observation',async()=>{
  const {gui,state}=await harness();let finish;
  state.connectionReadFailure=true;state.connectionWait=new Promise(resolve=>{finish=resolve;});
  const old=gui.refreshConnectionStatus();state.connectionWait=null;state.connectionReadFailure=false;
  state.connection.systemProxyEnabled=false;await gui.refreshConnectionStatus();finish();await old;
  assert.equal(gui.connectionError,null);assert.equal(gui.isSystemProxyEnabled,false);
});

test('connection command acknowledgement invalidates an older pending observation',async()=>{
  const {gui,state}=await harness();let finish;
  state.connectionWait=new Promise(resolve=>{finish=resolve;});const old=gui.refreshConnectionStatus();
  state.connectionWait=null;await gui.disconnect();finish();await old;
  assert.equal(gui.isSystemProxyEnabled,false);assert.equal(gui.isTunSwitchOn,false);
  assert.equal(state.connection.systemProxyEnabled,false);assert.equal(gui.connectionError,null);
});

test('mode command acknowledgement cannot be replaced by an older periodic query',async()=>{
  const {gui,state}=await harness();let finish;
  state.modeWait=new Promise(resolve=>{finish=resolve;});const old=gui.refreshProxyMode();
  state.modeWait=null;assert.equal((await gui.setProxyMode('global')).ok,true);
  finish();await old;assert.equal(gui.proxyMode.currentMode,'global');
});

test('view-owned notifications preserve command and readback semantics without duplicate toasts', async () => {
  for (const method of ['toggleSystemProxy','toggleTun','setProxyMode']) {
    for (const reject of [false,true]) {
      const {gui,state}=await harness(); state.reject=reject;
      const result = method === 'setProxyMode' ? await gui.setProxyMode('global',{notify:false}) : await gui[method]({notify:false});
      assert.equal(result.ok,!reject); assert.deepEqual(state.notifications,[]);
      if (method==='toggleSystemProxy') assert.equal(gui.isSystemProxyEnabled,reject);
      if (method==='toggleTun') assert.equal(gui.isTunSwitchOn,reject);
      if (method==='setProxyMode') assert.equal(gui.proxyMode.currentMode,reject ? 'rule' : 'global');
    }
  }
  const {gui,state}=await harness();state.connectionReadFailure=true;
  const result=await gui.toggleSystemProxy({notify:false});
  assert.equal(result.ok,false);assert.match(result.message,/尚未确认/);assert.deepEqual(state.notifications,[]);
});

 test('manual TUN recovery preserves the enabled intent and reports completion', async()=>{
  const {gui,state}=await harness();state.tun.healthy=false;
  assert.equal((await gui.recoverTun()).ok,true);
  assert.equal(gui.isTunEnabled,true);
  assert.equal(gui.isTunSwitchOn,true);
  assert.equal(gui.isSwitchingTun,false);
  assert.deepEqual(state.calls,['tun-recover']);
});

test('global target selection confirms the exact outbound without changing policy selections', async t => {
  const {gui,state}=await harness();t.after(()=>gui.destroy());
  const previous=structuredClone(state.groups);
  assert.equal((await gui.setProxyMode('global',{globalOutbound:'a',notify:false})).ok,true);
  assert.equal(gui.proxyMode.globalOutbound,'a');
  assert.deepEqual(state.groups,previous);
  assert.deepEqual(state.calls,['mode']);
  state.ignoreTarget=true;
  assert.equal((await gui.setProxyMode('global',{globalOutbound:'b',notify:false})).ok,false);
  assert.equal(gui.proxyMode.globalOutbound,'a');
});

test('tray carries actual proxy state, ownership, observation validity and routing mode separately', async t => {
  const {gui,state}=await harness();t.after(()=>gui.destroy());
  state.connection.systemProxyEnabled=false;
  state.connection.systemProxyActualEnabled=true;
  await gui.refreshConnectionStatus();
  assert.deepEqual(Array.from(state.tray), [true,true,true,false,true,'rule']);
  state.connectionReadFailure=true;
  await gui.refreshConnectionStatus();
  assert.deepEqual(Array.from(state.tray), [true,true,true,false,false,'rule']);
  state.connectionReadFailure=false;
  await gui.refreshConnectionStatus();
  assert.equal((await gui.setProxyMode('global',{notify:false})).ok,true);
  assert.equal(state.tray[5],'global');
});

test('unmanaged proxy tray intents open recovery without disabling TUN or starting a kernel', async t => {
  for (const uiMode of ['lite','pro']) {
    for (const action of ['toggle_proxy','toggle_system_proxy','recover_system_proxy']) {
      const {gui,state,handleTrayAction}=await harness();t.after(()=>gui.destroy());
      state.connection.systemProxyEnabled=false;
      state.connection.systemProxyActualEnabled=true;
      state.connection.processState='stopped';state.connection.coreAvailable=false;gui.selfTest=null;
      // Intentionally do not refresh beforehand: the open menu has an older snapshot.
      await handleTrayAction(gui,uiMode,action);
      assert.equal(gui.systemProxyRecoveryOpen,true);
      assert.deepEqual(state.calls,[]);
      assert.equal(state.tun.enabled,true);
      assert.equal(gui.canEnableSystemProxy,false);
      assert.equal(gui.canResetSystemProxy,true);
    }
  }
});

test('tray does not mutate capture after failed observation and respects ongoing operations', async t => {
  const {gui,state,handleTrayAction}=await harness();t.after(()=>gui.destroy());
  state.connectionReadFailure=true;
  await handleTrayAction(gui,'lite','toggle_proxy');
  assert.equal(gui.systemProxyRecoveryOpen,true);
  assert.deepEqual(state.calls,[]);
  gui.systemProxyRecoveryOpen=false;gui.isSwitchingTun=true;
  const reads=state.connectionReads;state.tray=null;
  await handleTrayAction(gui,'pro','toggle_system_proxy');
  assert.equal(state.connectionReads,reads);
  assert.deepEqual(Array.from(state.tray),[true,true,true,true,false,'rule']);
  assert.equal(gui.systemProxyRecoveryOpen,false);
});

test('owned tray capture retains independent pro and combined lite controls', async t => {
  for (const uiMode of ['lite','pro']) {
    const {gui,state,handleTrayAction}=await harness();t.after(()=>gui.destroy());
    await handleTrayAction(gui,uiMode,'toggle_proxy');
    assert.equal(gui.systemProxyRecoveryOpen,false);
    assert.ok(state.calls.includes(uiMode === 'pro' ? 'proxy-off' : 'disconnect'));
    assert.equal(state.tun.enabled,uiMode === 'pro');
  }
});


test('global proxy rescue remains usable with an unavailable config and a stale starting kernel', async t => {
  const {gui,state}=await harness();t.after(()=>gui.destroy());
  gui.selfTest=null;
  Object.assign(state.connection,{processState:'starting',coreAvailable:false,systemProxyEnabled:false,systemProxyActualEnabled:true});
  await gui.refreshConnectionStatus();
  assert.equal(gui.isCoreBusy,true);
  assert.equal(gui.canResetSystemProxy,true);
  assert.equal((await gui.resetSystemProxy()).ok,true);
  assert.deepEqual(state.calls,['proxy-reset']);
  assert.equal(state.tun.enabled,true);
});

test('event stream heartbeats throttle reactive connectionUpdatedAt and policyGroupsUpdatedAt writes to at most once per 8s', async t => {
  const { gui } = await harness();
  t.after(() => gui.destroy());
  await gui.refreshConnectionStatus();
  await gui.refreshPolicyGroups();
  gui.setEventStreamLive(true);

  const policyBaseline = gui.policyGroupsUpdatedAt;
  const connBaseline = gui.connectionUpdatedAt;
  assert.ok(policyBaseline > 0);
  assert.ok(connBaseline > 0);
  // Rapid heartbeats (e.g. 100 connection/DNS events within 1s) must NOT churn reactive timestamps
  for (let offset = 100; offset < 7_900; offset += 200) {
    gui.noteEventStreamHeartbeat(Math.max(policyBaseline, connBaseline) + offset);
  }
  assert.equal(gui.policyGroupsUpdatedAt, policyBaseline);
  assert.equal(gui.connectionUpdatedAt, connBaseline);

  // Once >= 8s elapsed, heartbeat refreshes both timestamps to stay well inside the 15s freshness window
  const nextTick = Math.max(policyBaseline, connBaseline) + 8_100;
  gui.noteEventStreamHeartbeat(nextTick);
  assert.equal(gui.policyGroupsUpdatedAt, nextTick);
  assert.equal(gui.connectionUpdatedAt, nextTick);

  // Disconnecting the live stream stops heartbeat freshness immediately
  gui.setEventStreamLive(false);
  gui.noteEventStreamHeartbeat(nextTick + 9_000);
  assert.equal(gui.connectionUpdatedAt, nextTick);
});

test('phase-offset live event stream never flashes stale between 5s observer ticks', async t => {
  t.mock.timers.enable({ apis: ['Date', 'setInterval', 'setTimeout'], now: 300_000 });
  const { gui, state } = await harness();
  t.after(() => gui.destroy());
  await gui.initialize();

  // Simulate setEventStreamLive arriving 400ms after RuntimeStatusObserver started
  // (previously caused 10_000ms gate to miss at T=10s and slip past the 15s stale boundary).
  t.mock.timers.tick(400);
  gui.setEventStreamLive(true);
  const startReads = state.connectionReads;

  for (let sec = 1; sec <= 30; sec++) {
    t.mock.timers.tick(1000);
    gui.noteEventStreamHeartbeat(Date.now());
    await settled();
    const view = viewOf(gui);
    assert.equal(view.stale, false, `unexpected stale flash at +${sec}s`);
    assert.equal(view.ready, true, `unexpected unready flash at +${sec}s`);
  }
  assert.ok(state.connectionReads - startReads >= 2, 'periodic OS proxy poll still runs every ~10s');
});

test('host runtime:state projection enforces monotonic seq, disables frontend polling, and collapses refreshAll to one IPC', async t => {
  t.mock.timers.enable({ apis: ['Date', 'setInterval', 'setTimeout'], now: 500_000 });
  const { gui, state } = await harness();
  t.after(() => gui.destroy());
  await gui.initialize();

  const makeSnapshot = (seq, overrides = {}) => ({
    seq,
    sampledAtUnixMs: Date.now(),
    eventStreamStatus: 'subscribed',
    connection: { state: 'connected', processState: 'running', coreAvailable: true, systemProxyEnabled: true, processPid: 999 },
    connectionError: null,
    coreOverview: { coreState: 'running', version: '0.0.16-dev' },
    tun: { key: 'tun', supported: true, enabled: true, desiredEnabled: true, healthy: true, addresses: ['10.66.0.1/24'] },
    tunError: null,
    savedTunEnabled: true,
    proxyMode: { currentMode: 'rule', availableModes: ['rule', 'global', 'direct'] },
    proxyModeError: null,
    capabilities: { available: true, features: ['query', 'device_load_v1', 'dns_query_events_v1'] },
    policyGroups: [{ name: 'auto', kind: 'urltest', selected: 'jp-01', outbounds: [{ tag: 'jp-01', type: 'vless', alive: true, delayMs: 28 }] }],
    policyGroupsUpdatedAtUnixMs: Date.now(),
    policyGroupsError: null,
    configNodes: [{ tag: 'jp-01', protocol: 'vless', isSelector: false }],
    configPolicyGroups: [{ name: 'auto', kind: 'urltest', selected: 'jp-01', outbounds: [{ tag: 'jp-01', type: 'vless' }] }],
    ...overrides,
  });

  // Apply host push seq=5: switches store to host-driven mode and stops JS 5s polling.
  assert.equal(gui.applyRuntimeStateSnapshot(makeSnapshot(5), 'push'), true);
  assert.equal(gui.hostRuntimeStateActive, true);
  assert.equal(gui.connection?.processPid, 999);
  assert.equal(gui.coreOverview?.version, '0.0.16-dev');
  assert.equal(gui.supportsDeviceLoad, true);
  assert.equal(gui.supportsRecentDnsQueries, true);
  assert.equal(gui.policyGroups[0]?.selected, 'jp-01');

  // Out-of-order older seq=4 or duplicate seq=5 must be ignored.
  assert.equal(gui.applyRuntimeStateSnapshot(makeSnapshot(4, { coreOverview: { coreState: 'stopped', version: 'stale' } }), 'pull'), false);
  assert.equal(gui.applyRuntimeStateSnapshot(makeSnapshot(5, { coreOverview: { coreState: 'stopped', version: 'dup' } }), 'push'), false);
  assert.equal(gui.coreOverview?.version, '0.0.16-dev');

  // Advancing timers must not trigger legacy frontend RuntimeStatusObserver polling.
  const readsBeforeTimers = state.connectionReads;
  t.mock.timers.tick(35_000);
  await settled();
  assert.equal(state.connectionReads, readsBeforeTimers);

  // statusTick must not trigger redundant 7-IPC refreshRuntimeState cascade while host projection is active.
  gui.refreshOnTick(99);
  await settled();
  assert.equal(state.connectionReads, readsBeforeTimers);

  // syncTrayStatus must not bounce redundant trayUpdateStatus IPC back to Rust while host owns tray sync.
  state.tray = null;
  gui.syncTrayStatus();
  assert.equal(state.tray, null);
  // Explicit recovery dialog still forces tray re-sync on macOS check menu item click.
  gui.openSystemProxyRecovery();
  assert.ok(state.tray !== null);
});

test('foreground resume hydrates same-seq policy groups, updates traffic without late-pull overwrite, and surfaces readback failure', async t => {
  t.mock.timers.enable({ apis: ['Date', 'setInterval', 'setTimeout'], now: 600_000 });
  const { gui, state } = await harness();
  t.after(() => gui.destroy());

  // Load real overviewData and overviewDigest with mocked core adapter.
  const stateRune = Object.assign(value => value, { raw: value => value });
  let trafficPullGate = null;
  let trafficPullResult = {
    uploadBytesPerSec: 12_000,
    downloadBytesPerSec: 180_000,
    totalUploadBytes: 4_000_000,
    totalDownloadBytes: 50_000_000,
    connectionCount: 46,
    sampledAtUnixMs: 600_000,
    stable: true,
  };
  let trafficPullError = null;
  let trafficPullCalls = 0;

  const ctx = createContext({ $state: stateRune, console: { warn() {} }, Date, Set, Map, setTimeout, clearTimeout, setInterval, clearInterval });
  const loadStore = async (rel, mocks) => {
    const url = new URL(`../src/lib/${rel}`, import.meta.url).href;
    const source = await readFile(new URL(url), 'utf8');
    const code = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext } }).outputText;
    const mod = new SourceTextModule(code, { context: ctx, identifier: url });
    await mod.link(async (spec) => {
      if (mocks[spec]) {
        const exp = mocks[spec];
        return new SyntheticModule(Object.keys(exp), function () {
          for (const [k, v] of Object.entries(exp)) this.setExport(k, v);
        }, { context: ctx });
      }
      throw new Error(`unexpected import ${spec}`);
    });
    await mod.evaluate();
    return mod.namespace;
  };

  const { overviewData } = await loadStore('services/overview-data.svelte.ts', {
    '$lib/services/core': { getCorePolicies: async () => [] },
  });
  const { overviewDigest } = await loadStore('features/observations/overview-digest.svelte.ts', {
    '@tauri-apps/api/core': { invoke: async () => null },
  });

  // Seed initial live traffic and push digest before entering background.
  assert.equal(overviewData.applyTrafficRateSample({
    uploadBytesPerSec: 1_000,
    downloadBytesPerSec: 20_000,
    totalUploadBytes: 1_000_000,
    totalDownloadBytes: 10_000_000,
    connectionCount: 18,
    sampledAtUnixMs: 600_000,
    stable: true,
  }), true);
  overviewDigest.apply({
    generation: 1,
    sampledAtUnixMs: 600_000,
    activeConnections: 18,
    outboundDistribution: { total: 18, buckets: [] },
    topHosts: { totalBytes: 100, items: [] },
    topProcesses: { totalBytes: 100, items: [] },
    dnsSummary: { total: 10, buckets: [], recent: [] },
  }, { source: 'push' });

  // Same-seq host push omits unchanged policyGroups, followed by forced pull with full policyGroups:
  // pull must hydrate policyGroups and refresh policyGroupsUpdatedAt so exit latency recovers.
  const baseHostSnapshot = {
    seq: 10,
    sampledAtUnixMs: Date.now(),
    eventStreamStatus: 'subscribed',
    connection: { state: 'connected', processState: 'running', coreAvailable: true, systemProxyEnabled: true, processPid: 777 },
    connectionError: null,
    coreOverview: { coreState: 'running', version: '0.0.16-dev' },
    tun: { key: 'tun', supported: true, enabled: true, desiredEnabled: true, healthy: true, addresses: ['10.66.0.1/24'] },
    tunError: null,
    savedTunEnabled: true,
    proxyMode: { currentMode: 'rule', availableModes: ['rule', 'global', 'direct'] },
    proxyModeError: null,
    capabilities: { available: true, features: ['query'] },
    policyGroupsUpdatedAtUnixMs: Date.now(),
    policyGroupsError: null,
  };
  assert.equal(gui.applyRuntimeStateSnapshot({ ...baseHostSnapshot, policyGroups: undefined }, 'push'), true);
  t.mock.timers.tick(25_000);
  const freshCheckedAt = Date.now();
  assert.equal(gui.applyRuntimeStateSnapshot({
    ...baseHostSnapshot,
    policyGroups: [{ name: 'Proxy', kind: 'selector', selected: 'jp-01', outbounds: [{ tag: 'jp-01', alive: true, delayMs: 42, lastCheckedUnixMs: freshCheckedAt }] }],
    policyGroupsUpdatedAtUnixMs: freshCheckedAt,
  }, 'pull'), true);
  assert.equal(gui.policyGroups[0]?.outbounds[0]?.delayMs, 42);
  assert.equal(gui.policyGroupsUpdatedAt, freshCheckedAt);

  // Simulate late traffic pull resolving AFTER a newer push already arrived:
  // late pull must NOT overwrite the newer push sample.
  overviewData.beginRecovery();
  assert.equal(overviewData.isRecovering, true);
  let releasePull;
  trafficPullGate = new Promise(resolve => { releasePull = resolve; });
  const pullPromise = (async () => {
    trafficPullCalls += 1;
    await trafficPullGate;
    if (trafficPullError) throw new Error(trafficPullError);
    overviewData.applyTrafficSnapshot(trafficPullResult);
  })();

  // Newer live push arrives first at t = 626_000 (50 active connections).
  t.mock.timers.tick(1_000);
  assert.equal(overviewData.applyTrafficRateSample({
    uploadBytesPerSec: 25_000,
    downloadBytesPerSec: 400_000,
    totalUploadBytes: 5_000_000,
    totalDownloadBytes: 60_000_000,
    connectionCount: 50,
    sampledAtUnixMs: 626_000,
    stable: true,
  }, { source: 'push' }), true);
  assert.equal(overviewData.isRecovering, false);

  // Older pull from t = 625_000 resolves afterwards and is ignored.
  trafficPullResult = { ...trafficPullResult, connectionCount: 46, sampledAtUnixMs: 625_000 };
  releasePull();
  await pullPromise;
  assert.equal(trafficPullCalls, 1);
  assert.equal(overviewData.activeConnections, 50);
  assert.equal(overviewData.lastSampleAtUnixMs, 626_000);

  // Older digest pull must also never overwrite a newer push digest.
  overviewDigest.apply({
    generation: 1,
    sampledAtUnixMs: 626_000,
    activeConnections: 50,
    outboundDistribution: { total: 50, buckets: [] },
    topHosts: { totalBytes: 200, items: [] },
    topProcesses: { totalBytes: 200, items: [] },
    dnsSummary: { total: 20, buckets: [], recent: [] },
  }, { source: 'push' });
  assert.equal(overviewDigest.apply({
    generation: 1,
    sampledAtUnixMs: 624_000,
    activeConnections: 12,
    outboundDistribution: { total: 12, buckets: [] },
    topHosts: { totalBytes: 50, items: [] },
    topProcesses: { totalBytes: 50, items: [] },
    dnsSummary: { total: 5, buckets: [], recent: [] },
  }, { source: 'pull' }), false);
  assert.equal(overviewDigest.digest?.activeConnections, 50);

  // Genuine recovery failure clears isRecovering and records recoveryError honestly.
  overviewData.beginRecovery();
  overviewData.finishRecovery('core IPC unavailable');
  assert.equal(overviewData.isRecovering, false);
  assert.equal(overviewData.recoveryError, 'core IPC unavailable');
});
