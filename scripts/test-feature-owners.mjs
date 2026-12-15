import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import ts from 'typescript';
import path from 'node:path';
const cache = new Map();
import { createLatestRequestGate } from '../src/lib/services/latest-request-gate.js';
function load(file) {
 if (cache.has(file)) return cache.get(file);
 const source = readFileSync(new URL(`../src/lib/${file}`, import.meta.url),'utf8');
 const {outputText} = ts.transpileModule(source,{compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}});
 const exports = {}; cache.set(file, exports);
 new Function('require','exports','$state',outputText)(name => {
   if (name.startsWith('.')) return load(path.posix.normalize(path.posix.join(path.posix.dirname(file), `${name}${name.endsWith('.ts') ? '' : '.ts'}`)));
   if (name === '$lib/services/latest-request-gate.js') return {createLatestRequestGate};
   if (name.startsWith('$lib/')) return load(`${name.slice(5)}${name.endsWith('.js') || name.endsWith('.ts') ? '' : '.ts'}`);
   throw new Error(name);
 }, exports, Object.assign(value=>value, { raw: value=>value }));
 return exports;
}
const {PolicyState}=load('features/policies/state.svelte.ts');
const {NetworkProbeState}=load('features/probes/network.svelte.ts');
const {DnsState}=load('features/dns/state.svelte.ts');
const {RouteTraceState}=load('features/routing/state.svelte.ts');
const {collectModules}=load('features/diagnostics/model.ts');
const deferred=()=>{let resolve,reject;const promise=new Promise((a,b)=>{resolve=a;reject=b;});return {promise,resolve,reject};};
const ports={getGuiProxyModeStatus:async()=>({}),getConfigProxyNodes:async()=>[],getConfigPolicyGroups:async()=>[],getGuiPolicyGroups:async()=>[],errorMessage:e=>e.message};
test('destroyed policy owner rejects late snapshots and profile reconciliation',async()=>{
 const wait=deferred();let reads=0;
 const state=new PolicyState({...ports,getConfigPolicyGroups:()=>wait.promise,getGuiPolicyGroups:async()=>{reads++;return [];}});
 state.policyGroups=[{name:'old',outbounds:[]}];
 const pending=state.refreshNodeStateAfterConfigChange();state.invalidate();wait.resolve([]);await pending;
 assert.equal(reads,0);assert.equal(state.policyGroups[0].name,'old');
});
test('independent policy owners do not share queries or failed observations',async()=>{
 const wait=deferred();const first=new PolicyState({...ports,getGuiPolicyGroups:()=>wait.promise});const second=new PolicyState(ports);
 const pending=first.refreshPolicyGroups();first.invalidate();await second.refreshPolicyGroups();wait.reject(new Error('old failure'));await pending;
 assert.equal(first.policyGroupsError,null);assert.equal(second.policyGroupsError,null);assert.ok(second.policyGroupsUpdatedAt>0);
});
test('network probe coalesces repeated requests and disposal prevents a queued rerun',async()=>{
 const wait=deferred();let calls=0,changed=0;
 const probe=new NetworkProbeState({query:()=>{calls++;return wait.promise;},changed:()=>changed++,error:e=>e.message});
 const pending=probe.run();await probe.run();await probe.run();probe.stop();wait.resolve({});await pending;
 assert.equal(calls,1);assert.equal(changed,0);assert.equal(probe.loading,false);assert.equal(probe.result,null);
});
test('network probe performs one follow-up for a burst',async()=>{
 const first=deferred();let calls=0;
 const probe=new NetworkProbeState({query:()=>++calls===1?first.promise:Promise.resolve({}),changed:()=>{},error:e=>e.message});
 const pending=probe.run();void probe.run();void probe.run();first.resolve({});await pending;await Promise.resolve();
 assert.equal(calls,2);probe.stop();
});
const toolJob=(id,kind,state='queued',result)=>({id,kind,state,scope:{profileId:'test',configRevision:1,coreInstanceId:1},subject:'example.test',params:{},result,createdAtUnixMs:1,updatedAtUnixMs:1,deadlineAtUnixMs:10000});
const toolPorts=(start, subscribe=async()=>()=>{})=>({start,list:async()=>[],cancel:async id=>toolJob(id,'dns_lookup','cancelled'),subscribe,scope:async()=>({revision:1,scopeGeneration:1,sourceStatus:'ready',scope:{profileId:'test',configRevision:1,coreInstanceId:1}}),subscribeScope:async()=>()=>{}});
test('disposed DNS and route tools never publish delayed task starts',async()=>{
 const wait=deferred();const dns=new DnsState({...toolPorts(()=>wait.promise),getAppErrorMessage:e=>String(e),confirm:()=>true});
 const route=new RouteTraceState({...toolPorts(()=>wait.promise),getAppErrorMessage:e=>String(e)});
 await Promise.all([dns.jobs.init(),route.jobs.init()]);
 dns.dnsHost='example.test';route.traceTarget='example.test';
 const tasks=[dns.runDns(),route.runTrace()];dns.dispose();route.dispose();wait.resolve(toolJob(1,'dns_lookup'));await Promise.all(tasks);
 assert.equal(dns.dnsResult,null);assert.equal(route.traceResult,null);assert.equal(dns.dnsLoading,false);
});
test('Fake-IP cleanup and lookup cannot overlap or replay on cache read failure',async()=>{
 let mutations=0,queries=0,handler=()=>{};
 const start=async request=>{if(request.kind==='fake_ip_clear'){mutations++;return toolJob(1,request.kind);}if(request.kind==='dns_cache')throw new Error('cache unavailable');queries++;return toolJob(2,request.kind);};
 const dns=new DnsState({...toolPorts(start,async fn=>{handler=fn;return()=>{};}),getAppErrorMessage:e=>e.message,confirm:()=>true});
 await dns.jobs.init();
 dns.fakeQuery='example.test';const pending=dns.clearFakeIp('selected');await dns.runFakeIp();await dns.clearFakeIp('selected');
 await pending;handler(toolJob(1,'fake_ip_clear','completed',{enabled:true,removedMappings:1,removedAddresses:1,liveMappings:0,retiredAddresses:0}));await new Promise(resolve=>setImmediate(resolve));
 assert.equal(mutations,1);assert.equal(queries,0);assert.equal(dns.fakeError,'cache unavailable');
});
test('module diagnostics keeps other sources when one fails or times out',async()=>{
 const local={id:'local',title:'local',state:'idle',summary:'idle',facts:[]};
 const report=await collectModules([{id:'host',title:'host',read:()=>new Promise(()=>{})},{id:'config',title:'config',read:async()=>local}], [local], 10);
 assert.equal(report.modules[0].state,'unavailable');assert.match(report.modules[0].error,/超时/);assert.equal(report.modules[1],local);assert.equal(report.modules[2],local);
});
test('probe job owner releases registrations that complete after disposal',async()=>{
 const {ProbeJobsState}=load('features/node-probes/jobs.svelte.ts');const query=deferred(),registration=deferred();let stopped=0;
 const owner=new ProbeJobsState(()=>query.promise);const pending=owner.refresh('test');const attaching=owner.attach(registration.promise);
 owner.dispose();registration.resolve(()=>stopped++);query.resolve({revision:1});await Promise.all([pending,attaching]);
 assert.equal(stopped,1);assert.equal(owner.nodeScreen,null);
});

test('old diagnostic owner cannot unregister its replacement',()=>{
 const {registerModule,readRegisteredModules}=load('features/diagnostics/registry.ts');
 const status=(summary)=>({id:'test-owner',title:'test',state:'ready',summary,facts:[]});
 const releaseOld=registerModule('test-owner',()=>status('old'));
 const releaseNew=registerModule('test-owner',()=>status('new'));
 releaseOld();assert.equal(readRegisteredModules().find(s=>s.id==='test-owner').summary,'new');
 releaseNew();assert.equal(readRegisteredModules().find(s=>s.id==='test-owner').state,'idle');
});

test('closing probe page leaves backend execution alone and explicit cancellation updates projection',async()=>{
 const {ProbeJobsState}=load('features/node-probes/jobs.svelte.ts');let cancels=0;
 const running={id:1,state:'running',scope:{profileId:'test',configRevision:1,coreInstanceId:1},targetTags:['a'],results:[],completed:0};
 const owner=new ProbeJobsState(async()=>({activeProbeJobs:[running]}),async()=>running,async id=>{cancels++;return {...running,id,state:'cancelled'};});
 await owner.start({targetTags:['a']});assert.equal(owner.directProbeJobs.size,1);
 await owner.cancel(1);assert.equal(cancels,1);assert.equal(owner.directProbeJobs.size,0);
 owner.dispose();assert.equal(cancels,1);
 const reopened=new ProbeJobsState(async()=>({activeProbeJobs:[running]}));
 await reopened.refresh('reopen');assert.equal(reopened.nodeScreen.activeProbeJobs[0].id,1);reopened.dispose();
});

test('probe diagnostics counts retained kernel work even without a frontend projection',async()=>{
 cache.set('features/node-probes/client.ts',{getProbeRuntimeSnapshot:async()=>({maxConcurrency:8,maxPendingTargets:256,queued:0,inFlight:2,draining:2,jobs:1,kernelCancellation:'unsupported'})});
 const {probeDiagnostics}=load('features/node-probes/diagnostics.ts');
 const status=await probeDiagnostics[0].read();
 assert.equal(status.state,'busy');assert.equal(status.facts.find(f=>f.label==='停止后仍在等待').value,'2');
 assert.match(status.facts.find(f=>f.label==='停止测速').value,/不支持取消已发送请求/);
});

test('probe draining comes from backend observation and failures stay unknown rather than zero',async()=>{
 const {ProbeJobsState}=load('features/node-probes/jobs.svelte.ts');
 let fail=false;
 const runtime={queued:0,inFlight:2,draining:2,kernelCancellation:'unsupported'};
 const state=new ProbeJobsState(async()=>({}),undefined,undefined,async()=>{if(fail)throw new Error('service unavailable');return runtime;});
 await state.refreshRuntime();assert.equal(state.runtime.draining,2);assert.equal(state.runtimeError,null);
 fail=true;await state.refreshRuntime();assert.equal(state.runtime,null);assert.equal(state.runtimeError,'service unavailable');
 state.dispose();
});
test('late runtime observation cannot overwrite a later read or disposed probe owner',async()=>{
 const {ProbeJobsState}=load('features/node-probes/jobs.svelte.ts');
 const older=deferred();let reads=0;
 const state=new ProbeJobsState(async()=>({}),undefined,undefined,()=>++reads===1?older.promise:Promise.resolve({draining:0}));
 const old=state.refreshRuntime();await state.refreshRuntime();older.resolve({draining:4});await old;assert.equal(state.runtime.draining,0);
 const pending=deferred();const disposed=new ProbeJobsState(async()=>({}),undefined,undefined,()=>pending.promise);
 const request=disposed.refreshRuntime();disposed.dispose();pending.resolve({draining:7});await request;assert.equal(disposed.runtime,null);
 state.dispose();
});

test('late policy events retain newer manual recovery; newer failures still apply',async()=>{
 const group={name:'auto',kind:'url_test',selected:'leaf',outbounds:[{tag:'leaf',alive:true,delayMs:638,lastCheckedUnixMs:2000}]};
 let snapshot=[group];
 const state=new PolicyState({...ports,getGuiPolicyGroups:async()=>snapshot});
 await state.refreshPolicyGroups();
 const event={policyTag:'auto',selected:'leaf',completedAtUnixMs:1500,members:[{tag:'leaf',alive:false,lastCheckedUnixMs:1500}]};
 await state.applyPolicyProbeCompleted(event);
 assert.equal(state.policyGroups[0].outbounds[0].alive,true);
 assert.equal(state.policyGroups[0].outbounds[0].delayMs,638);
 const failure={tag:'leaf',alive:false,delayMs:null,lastCheckedUnixMs:3000};
 const newer={...event,completedAtUnixMs:3000,members:[failure]};
 await state.applyPolicyProbeCompleted(newer);
 assert.equal(state.policyGroups[0].outbounds[0].alive,true);
 snapshot=[{...group,outbounds:[failure]}];
 await state.applyPolicyProbeCompleted(newer);
 assert.equal(state.policyGroups[0].outbounds[0].alive,false);
 assert.equal(state.policyGroups[0].outbounds[0].delayMs,null);
});

test('a delayed probe reread cannot overwrite a newer same-instance group',async()=>{
 const pending=deferred();
 const scope={profileId:'profile',configRevision:'11',coreInstanceId:3};
 const old={scope,name:'pool',kind:'url_test',selected:'old',outbounds:[{tag:'old'}]};
 const current={...old,scope:{...scope,configRevision:'12'},kind:'select',selected:'new',outbounds:[{tag:'new'}]};
 let reads=0;
 const state=new PolicyState({...ports,getGuiPolicyGroups:()=>++reads===1?pending.promise:Promise.resolve([current])});
 state.policyGroups=[old];
 const late=state.applyPolicyProbeCompleted({policyTag:'pool',members:old.outbounds,selected:'old'});
 assert.equal(reads,1);
 await state.refreshPolicyGroups();
 pending.resolve([old]);
 await late;
 assert.deepEqual(state.policyGroups,[current]);
});
