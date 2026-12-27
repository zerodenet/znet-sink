import test from 'node:test';
import assert from 'node:assert/strict';
import { FixtureGateway, sample, scopes, discovery } from '../tests/fixtures/traffic.ts';
import { TrafficSession, MAX_HISTORY_SCOPES } from '../src/lib/features/traffic/session.ts';
import { TrafficWorkspace } from '../src/lib/features/traffic/workspace.ts';
import { scopeKey } from '../src/lib/features/traffic/types.ts';
import { inventory } from '../src/lib/features/traffic/inventory.ts';
import { observe, metric, rebaseline, formatBytes, formatRate, MAX_POINTS } from '../src/lib/features/traffic/history.ts';
import { displayRate, displaySeries, chartCeiling } from '../src/lib/features/traffic/presentation.ts';
import { page, snapshot, u64 } from '../src/lib/features/traffic/wire.ts';
import { supported, samplingSupported, resetReason } from '../src/lib/features/traffic/policy.ts';
const flush=async()=>{for(let i=0;i<20;i++)await new Promise(r=>setImmediate(r));};
async function started(gateway=new FixtureGateway(),now){const session=new TrafficSession(gateway,()=>{},now);await session.start();await flush();return session;}
test('u64, null, zero and all five opaque identities remain distinct',()=>{
 assert.equal(u64('18446744073709551615'),'18446744073709551615');assert.throws(()=>u64(9007199254740992));assert.throws(()=>u64('18446744073709551616'));
 assert.equal(new Set(scopes.map(scopeKey)).size,5);assert.notEqual(scopeKey({kind:'inbound',tag:'x'}),scopeKey({kind:'outbound',tag:'x'}));
 const s=sample();s.planes[0].counters.bytes_down='0';assert.equal(metric(s.planes[0],'bytes_down'),0n);assert.equal(metric(s.planes[0],'errors'),null);assert.equal(metric(s.planes[2],'rx_bytes'),null);
 assert.equal(formatBytes(null),'—');assert.equal(formatBytes(0n),'0 B');assert.equal(snapshot(s).sampled_at_monotonic_ns,'9007199254740993000');
 assert.throws(()=>page({core_instance_id:'a',registry_revision:'1',sampled_at_unix_ms:'1',scopes:[s],total:1,next_offset:null}));
});
test('rates use scope monotonic time and epoch, never wall time or other planes',()=>{
 const a=sample();a.planes[0].counters.bytes_down='90071992547409930';let first=observe(undefined,a,true);
 const b=structuredClone(a);b.sampled_at_monotonic_ns=String(BigInt(a.sampled_at_monotonic_ns)+2_000_000_000n);b.sampled_at_unix_ms=String(BigInt(a.sampled_at_unix_ms)+1n);b.planes[0].counters.bytes_down='90071992547410930';
 const second=observe(first,b,true);assert.equal(second.rates['flow.bytes_down'],500);assert.equal(second.rates['inner.rx_bytes'],0);assert.equal(second.rates['outer.rx_bytes'],null);
 assert.equal(observe(rebaseline(second),b,true).rates['flow.bytes_down'],null);
 for(const field of ['stats_epoch','core_instance_id','generation']){const next=structuredClone(b);next[field]='other';assert.equal(observe(second,next,true).rates['flow.bytes_down'],null);}
 const drop=structuredClone(b);drop.planes[0].counters.bytes_down='1';drop.sampled_at_monotonic_ns=String(BigInt(b.sampled_at_monotonic_ns)+1n);assert.equal(observe(second,drop,true).rates['flow.bytes_down'],null);
});
test('histories are bounded by time and point count',()=>{
 let row;let s=sample();for(let i=0;i<300;i++){s=structuredClone(s);s.sampled_at_monotonic_ns=String(BigInt(s.sampled_at_monotonic_ns)+100_000_000n);s.sampled_at_unix_ms=String(BigInt(s.sampled_at_unix_ms)+100n);row=observe(row,s,true);}
 assert.equal(row.points.length,MAX_POINTS);s.sampled_at_unix_ms=String(BigInt(s.sampled_at_unix_ms)+121_000n);assert.equal(observe(row,s,true).points.length,1);
});
test('presentation weights short query samples and reaches true idle without changing raw counters',()=>{
 const g=new FixtureGateway();const key='inner.rx_bytes';
 let row=observe(undefined,structuredClone(g.rows[0]),true);
 const next=(ms,bytes)=>{g.advance([0],ms,bytes);row=observe(row,structuredClone(g.rows[0]),true);};
 next(1000,2000);assert.equal(displayRate(row,key),2000);
 next(100,0);assert.equal(row.rates[key],0);assert(Math.abs(displayRate(row,key)-2000/1.1)<0.01);
 assert.equal(row.snapshot.planes[1].counters.rx_bytes,'12000');
 next(900,1800);assert.equal(displayRate(row,key),1900);
 for(let i=0;i<3;i++)next(1000,0);
 assert.equal(displayRate(row,key),0);assert.equal(formatRate(displayRate(row,key)),'0 B/s');
 next(3000,1);assert.equal(formatRate(displayRate(row,key)),'<1 B/s');
 assert.equal(displaySeries(row.points,[key]).at(-1).values[key],displayRate(row,key));
});
test('presentation does not smooth across unavailable metrics or a re-established baseline',()=>{
 const g=new FixtureGateway(),key='inner.rx_bytes';let row=observe(undefined,structuredClone(g.rows[0]),true);
 g.advance([0]);row=observe(row,structuredClone(g.rows[0]),true);assert.equal(displayRate(row,key),1000);
 assert.equal(displayRate(rebaseline(row),key),null);
 g.rows[0].planes[1].counters.rx_bytes=null;g.advance([0]);row=observe(row,structuredClone(g.rows[0]),true);assert.equal(displayRate(row,key),null);
 g.rows[0].planes[1].counters.rx_bytes='1';g.advance([0]);row=observe(row,structuredClone(g.rows[0]),true);assert.equal(displayRate(row,key),null);
 g.advance([0],1000,100);row=observe(row,structuredClone(g.rows[0]),true);assert.equal(displayRate(row,key),100);
 for(const field of ['stats_epoch','core_instance_id','generation']){const changed=structuredClone(g.rows[0]);changed[field]='changed';assert.equal(displayRate(observe(row,changed,true),key),null);}
 assert.equal(formatRate(null),'—');assert.equal(formatRate(0.1),'<1 B/s');assert.equal(formatRate(0),'0 B/s');
});
test('chart scale bands absorb small changes and do not collapse with each sample',()=>{
 const scale=chartCeiling(0,2000);assert.equal(scale,4096);
 for(const peak of [2100,1900,2200,2000])assert.equal(chartCeiling(scale,peak),scale);
 const expanded=chartCeiling(scale,20000);assert.equal(expanded,32768);
 assert.equal(chartCeiling(expanded,100),16384);
});
test('capabilities gate old kernels, query-only transport and Admin/reset metrics',()=>{
 const d=discovery();assert(supported(d));assert(samplingSupported(d));assert.equal(resetReason(d,sample()),null);
 d.capabilities.trafficStatistics.automatic_sampling=false;assert(!samplingSupported(d));d.admin=false;assert.equal(resetReason(d,sample()),'需要管理员权限');
 d.capabilities.features=[];assert(!supported(d));assert(resetReason(d,sample()));
});
test('multi-page inventory echoes exact revision conditions and restarts whole round on conflict',async()=>{
 const g=new FixtureGateway();g.pageLimit=2;g.conflictOnce=true;
 const all=await inventory(g,2,()=>true);assert.equal(all.scopes.length,5);assert.equal(g.queries.filter(q=>q.offset===0).length,2);assert.equal(g.queries[1].expected_registry_revision,'1');assert.equal(g.queries.at(-1).expected_registry_revision,'2');
 const bad=new FixtureGateway();bad.page=async()=>({core_instance_id:'a',registry_revision:'1',sampled_at_unix_ms:'1',scopes:[],total:17000,next_offset:null});await assert.rejects(()=>inventory(bad,64,()=>true));
});
test('sample pages do not delete scopes; only completed inventory does; partial failure preserves inventory',async()=>{
 const g=new FixtureGateway(),s=await started(g);try{
  const key=scopeKey(scopes[0]);s.watch([key]);g.advance([0]);g.push([0]);assert.equal(s.view.order.length,5);assert.equal(s.view.rows[key].rates['flow.bytes_down'],1000);
  const saved=g.page.bind(g);g.page=async()=>{throw{code:'offline'};};await s.refresh();assert.equal(s.view.order.length,5);assert(s.view.stale);
  g.page=saved;g.rows.splice(4,1);g.registry='2';g.advance();await s.refresh();assert.equal(s.view.order.length,4);assert(!s.view.stale);
 }finally{s.dispose();}assert.equal(g.stops,1);
});
test('clear preserves activity, other scopes and real nonzero confirmation; duplicate clicks submit once',async()=>{
 const g=new FixtureGateway(),s=await started(g);try{
  const key=scopeKey(scopes[3]),other=scopeKey(scopes[4]);s.watch([key,other]);g.advance();g.push();const untouched=s.view.rows[other];const plan=s.plan([key]);assert.equal(plan.targets[0].expected_generation,'9007199254740994');
  const first=s.reset(plan);await s.reset(plan);await first;assert.equal(g.commands.length,1);assert.equal(s.view.rows[key].snapshot.planes[1].counters.rx_bytes,'5');assert.equal(s.view.rows[key].snapshot.activity.active_stream_flows,'2');assert.equal(s.view.rows[key].rates['inner.rx_bytes'],null);assert.deepEqual(s.view.rows[other],untouched);
  const noGeneration=s.plan([scopeKey(scopes[0])]);assert.equal('expected_generation' in noGeneration.targets[0],false);
 }finally{s.dispose();}
});
test('lost reset acknowledgement queries recovery, keeps new epoch and never resubmits',async()=>{
 const g=new FixtureGateway(),s=await started(g);try{
  const key=scopeKey(scopes[3]);const old=structuredClone(g.rows[3]);g.mode='lost_ack';await s.reset(s.plan([key]));assert.equal(g.commands.length,1);assert.notEqual(s.view.rows[key].snapshot.stats_epoch,old.stats_epoch);assert.match(s.view.result,/不会自动重试/);
  const epoch=s.view.rows[key].snapshot.stats_epoch;
  g.event({type:'sample',instance:'core-a',payload:{core_instance_id:'core-a',registry_revision:g.registry,sampled_at_unix_ms:old.sampled_at_unix_ms,scopes:[old],total:5,next_offset:null}});
  await flush();assert.equal(s.view.rows[key].snapshot.stats_epoch,epoch);assert.equal(g.commands.length,1);
 }finally{s.dispose();}
});
test('period, generation and instance changes query authority; old events and non-increasing samples cannot roll it back',async()=>{
 const g=new FixtureGateway(),s=await started(g);try{
  const key=scopeKey(scopes[3]),old=structuredClone(g.rows[3]);g.rows[3].generation='9007199254740995';g.rows[3].stats_epoch='z-new';g.advance([3]);g.push([3]);await flush();assert.equal(s.view.rows[key].snapshot.generation,'9007199254740995');assert.equal(s.view.rows[key].rates['inner.rx_bytes'],null);
  g.event({type:'reset',instance:'core-a',payload:{core_instance_id:'core-a',operation_id:'old',snapshots:[old]}});await flush();assert.equal(s.view.rows[key].snapshot.stats_epoch,'z-new');
  for(const row of g.rows){row.core_instance_id='core-b';row.stats_epoch='new-instance';}g.push();await flush();assert.equal(s.view.rows[key].snapshot.core_instance_id,'core-b');
  g.event({type:'reset',instance:'core-a',payload:{core_instance_id:'core-a',operation_id:'old',snapshots:[old]}});assert.equal(s.view.rows[key].snapshot.core_instance_id,'core-b');
 }finally{s.dispose();}
});
test('inventory membership changes preserve unchanged periods and ignore queued old registry pages',async()=>{
 const g=new FixtureGateway(),s=await started(g);try{
  const key=scopeKey(scopes[0]);s.watch([key]);g.advance();g.push();
  const oldPage={core_instance_id:'core-a',registry_revision:g.registry,sampled_at_unix_ms:g.rows[0].sampled_at_unix_ms,scopes:structuredClone(g.rows),total:g.rows.length,next_offset:null};
  g.rows.push(sample({kind:'outbound',tag:'added'},5));g.registry='2';g.advance();g.push();await flush();
  assert.equal(s.view.order.length,6);assert.equal(s.view.rows[key].rates['flow.bytes_down'],1000);
  assert(s.view.rows[key].points.slice(1).every(p=>p.values['flow.bytes_down']!==null));
  const count=g.queries.length,row=s.view.rows[key];g.event({type:'sample',instance:'core-a',payload:oldPage});await flush();
  assert.equal(g.queries.length,count);assert.equal(s.view.rows[key],row);
  g.rows.pop();g.registry='3';g.push();await flush();
  assert.equal(s.view.order.length,5);assert.equal(s.view.rows[key],row);
 }finally{s.dispose();}
});
test('inventory refresh still establishes new periods and genuine delivery gaps discard baselines',async()=>{
 const g=new FixtureGateway(),s=await started(g);try{
  const key=scopeKey(scopes[0]),changed=scopeKey(scopes[3]);s.watch([key,changed]);g.advance();g.push();
  g.registry='2';g.rows[3].generation='9007199254740995';g.rows[3].stats_epoch='new-period';g.advance();g.push();await flush();
  assert.equal(s.view.rows[key].rates['flow.bytes_down'],1000);
  assert.equal(s.view.rows[changed].rates['inner.rx_bytes'],null);
  assert.equal(s.view.rows[changed].points.length,1);
  g.status('gap');g.advance();await flush();assert.equal(s.view.rows[key].rates['flow.bytes_down'],null);
 }finally{s.dispose();}
});
test('failed inventory-only recovery invalidates rates until a successful query',async()=>{
 const g=new FixtureGateway(),s=await started(g);try{
  const key=scopeKey(scopes[0]);g.advance();g.push();const page=g.page.bind(g);g.page=async()=>{throw{code:'offline'};};
  g.registry='2';g.advance();g.push();await flush();assert(s.view.stale);assert.equal(s.view.rows[key].baselineValid,false);
  g.page=page;await s.refresh();assert.equal(s.view.rows[key].rates['flow.bytes_down'],null);
 }finally{s.dispose();}
});
test('event gaps and reconnect establish fresh baselines; query-only operation polls bounded pages',async()=>{
 let now=10000;const g=new FixtureGateway(),s=await started(g,()=>now);try{
  const key=scopeKey(scopes[0]);g.advance();g.push();assert.equal(s.view.rows[key].rates['flow.bytes_down'],1000);
  g.status('gap');g.advance();await flush();assert.equal(s.view.rows[key].rates['flow.bytes_down'],null);
  g.status('subscribed');await flush();assert(s.view.streaming);
 }finally{s.dispose();}
 const queryOnly=new FixtureGateway();queryOnly.caps.capabilities.trafficStatistics.automatic_sampling=false;const q=await started(queryOnly,()=>now);try{assert(!q.view.streaming);const count=queryOnly.queries.length;now+=3001;q.tick();await flush();assert(queryOnly.queries.length>count);}finally{q.dispose();}
});
test('known kernel refusals recover without reset replay; Admin denial closes button',async()=>{
 for(const mode of ['permission_denied','conflict','not_found','invalid_argument','unsupported']){
  const g=new FixtureGateway(),s=await started(g);try{g.mode=mode;await s.reset(s.plan([scopeKey(scopes[3])]));assert.equal(g.commands.length,1);if(mode==='permission_denied')assert.throws(()=>s.plan([scopeKey(scopes[3])]),/管理员/);}finally{s.dispose();}
 }
});
test('history scope limit and dispose prevent late completion and clean only local listeners',async()=>{
 const g=new FixtureGateway();g.rows=Array.from({length:90},(_,i)=>sample({kind:'outbound',tag:`out-${i}`},i));const s=await started(g);s.watch(g.rows.map(r=>scopeKey(r.scope)));g.advance();g.push();assert.equal(Object.values(s.view.rows).filter(r=>r.points.length).length,MAX_HISTORY_SCOPES);
 const view=s.view;s.dispose();g.advance();g.push();assert.equal(s.view,view);assert.equal(g.stops,1);
 const old=new FixtureGateway();old.caps.supported=false;const fallback=await started(old);assert.equal(old.queries.length,0);fallback.dispose();
});

test('switching watched scopes retains recent curves, prioritizes active scopes and evicts oldest histories',async()=>{
 const g=new FixtureGateway();g.rows=Array.from({length:MAX_HISTORY_SCOPES+1},(_,i)=>sample({kind:'outbound',tag:`out-${i}`},i));const s=await started(g);
 try {
  const keys=g.rows.map(row=>scopeKey(row.scope));
  s.watch([keys[0]]);g.advance();g.push();const previous=s.view.rows[keys[0]].points;
  s.watch([keys[1]]);assert.deepEqual(s.view.rows[keys[0]].points,previous);
  g.advance();g.push();assert(s.view.rows[keys[0]].points.length>previous.length);
  s.watch(keys.slice(1));assert.equal(s.view.rows[keys[0]].points.length,0);
  g.advance();g.push();assert.equal(Object.values(s.view.rows).filter(row=>row.points.length).length,MAX_HISTORY_SCOPES);
  s.watch([keys[1]]);g.advance();g.push();assert.equal(Object.values(s.view.rows).filter(row=>row.points.length).length,MAX_HISTORY_SCOPES);
  g.rows.splice(1,1);g.registry='2';await s.refresh();assert.equal(s.view.rows[keys[1]],undefined);
 } finally {s.dispose();}
});

test('workspace retains sampling across page detach, reconnects once and disposes with the app',async()=>{
 const g=new FixtureGateway(),workspace=new TrafficWorkspace(g);let notifications=0;
 let subscriptions=0;const subscribe=g.subscribe.bind(g);g.subscribe=(...args)=>{subscriptions++;return subscribe(...args);};
 try {
 const detach=workspace.connect(()=>notifications++);await flush();
 const key=scopeKey(scopes[0]);workspace.session.watch([key]);g.advance();g.push();
 const previous=workspace.session.view.rows[key].points;detach();const before=notifications;
 g.advance();g.push();assert.equal(notifications,before);assert(workspace.session.view.rows[key].points.length>previous.length);assert.equal(g.stops,0);
 let restored;const detachAgain=workspace.connect(view=>restored=view);
 assert.equal(restored,workspace.session.view);assert.equal(subscriptions,1);
 const unaffected=restored.rows[key].points;await workspace.session.reset(workspace.session.plan([scopeKey(scopes[3])]));
 assert.deepEqual(workspace.session.view.rows[key].points,unaffected);
 await workspace.session.reset(workspace.session.plan([key]));assert.equal(workspace.session.view.rows[key].points.length,1);
 g.advance();g.push();for(const row of g.rows){row.core_instance_id='core-b';row.stats_epoch='next-instance';}g.advance();g.push();await flush();
 assert.equal(workspace.session.view.rows[key].snapshot.core_instance_id,'core-b');assert.equal(workspace.session.view.rows[key].points.length,1);
 detachAgain();workspace.dispose();assert.equal(g.stops,1);assert.throws(()=>workspace.connect(()=>{}),/关闭/);
 } finally {workspace.dispose();}
});

test('GUI delivery envelope decodes exact stats payload and detects gaps across all event types',async()=>{
 const { TrafficStream }=await import('../src/lib/features/traffic/stream.ts');
 const stream=new TrafficStream(),received=[],statuses=[];
 const g=new FixtureGateway(),body=await g.page({offset:0,limit:64});
 function event(sequence,type='traffic.scopesSampled',generation=1){return {generation,event:{eventType:type,sourceEventType:'stats.scopes_sampled',sequenceExact:String(sequence),coreInstanceId:'core-a',payload:{kind:'trafficObservation',data:body}}};}
 stream.receive(event(90071992547409930n),e=>received.push(e),s=>statuses.push(s));
 stream.receive(event(90071992547409931n,'connection.updated'),e=>received.push(e),s=>statuses.push(s));
 stream.receive(event(90071992547409932n),e=>received.push(e),s=>statuses.push(s));
 assert.equal(received.length,2);assert.equal(statuses.length,0);
 stream.receive(event(90071992547409934n),e=>received.push(e),s=>statuses.push(s));assert.deepEqual(statuses,['gap']);
 stream.receive(event(90071992547409934n),e=>received.push(e),s=>statuses.push(s));assert.equal(received.length,3);
 stream.receive(event(1,'traffic.scopesSampled',2),e=>received.push(e),s=>statuses.push(s));
 stream.receive(event(90071992547409935n,'traffic.scopesSampled',1),e=>received.push(e),s=>statuses.push(s));assert.equal(received.length,4);
 const bad=event(2,'traffic.scopesSampled',2);bad.event.payload.kind='wrong';stream.receive(bad,e=>received.push(e),s=>statuses.push(s));assert.equal(statuses.length,3);
});

test('subscribed resync status after native broadcast lag resets differential baseline even while live',async()=>{
 const g=new FixtureGateway(),s=await started(g);try{const key=scopeKey(scopes[0]);g.advance();g.push();assert.equal(s.view.rows[key].rates['flow.bytes_down'],1000);g.advance();g.status('subscribed');await flush();assert.equal(s.view.rows[key].rates['flow.bytes_down'],null);}finally{s.dispose();}
});

test('stale instance, epoch and generation plans are CAS refusals, never silently refreshed reset plans',async()=>{
 for(const changed of ['core_instance_id','stats_epoch','generation']){
  const g=new FixtureGateway(),s=await started(g);try{
   const key=scopeKey(scopes[3]),plan=s.plan([key]);
   if(changed==='core_instance_id')for(const row of g.rows)row.core_instance_id='core-b';else g.rows[3][changed]='new';
   await s.reset(plan);assert.equal(g.commands.length,1);assert.deepEqual(g.commands[0],plan);assert.match(s.view.result,/不会自动重试/);
  }finally{s.dispose();}
 }
});
test('sampling timeout scales with full round-robin cycle, not a fixed one-second cadence',async()=>{
 let now=10000;const g=new FixtureGateway();g.rows=Array.from({length:200},(_,i)=>sample({kind:'outbound',tag:`out-${i}`},i));const s=await started(g,()=>now);try{
  now+=11000;const count=g.queries.length;s.tick();await flush();assert.equal(g.queries.length,count);assert(!s.view.stale);
  now+=1500;s.tick();await flush();assert(g.queries.length>count);
 }finally{s.dispose();}
});

test('failed polling is rate-limited and cannot erase the last complete inventory',async()=>{
 let now=10000;const g=new FixtureGateway();g.caps.capabilities.trafficStatistics.automatic_sampling=false;const s=await started(g,()=>now);try{
  let attempts=0;g.page=async()=>{attempts++;throw{code:'offline'};};now+=3000;s.tick();await flush();assert.equal(attempts,1);assert.equal(s.view.order.length,5);now+=1000;s.tick();await flush();assert.equal(attempts,1);now+=2000;s.tick();await flush();assert.equal(attempts,2);
 }finally{s.dispose();}
});

test('events arriving after failed resync remain buffered until a fresh query establishes the baseline',async()=>{
 const g=new FixtureGateway(),s=await started(g);try{
  const key=scopeKey(scopes[0]),saved=g.page.bind(g);g.page=async()=>{throw{code:'offline'};};await s.refresh();const previous=s.view.rows[key].snapshot;g.advance([0]);g.push([0]);assert.equal(s.view.rows[key].snapshot,previous);assert(s.view.stale);g.page=saved;await s.refresh();assert.equal(s.view.rows[key].snapshot.planes[0].counters.bytes_down,'12000');assert.equal(s.view.rows[key].rates['flow.bytes_down'],null);assert(!s.view.stale);
 }finally{s.dispose();}
});

test('initial offline capability discovery retries and restores real subscription mode',async()=>{
 let now=10000;const g=new FixtureGateway(),discover=g.discover.bind(g);g.discover=async()=>{throw{code:'offline'};};const s=await started(g,()=>now);try{
  assert.equal(s.view.discovery,null);g.discover=discover;now+=3001;s.tick();await flush();assert.equal(s.view.order.length,5);assert(s.view.streaming);
  g.status('gap');await flush();assert(s.view.streaming);
 }finally{s.dispose();}
});
test('upgrade from old capability and downgrade on unsupported query are rediscovered without undeclared traffic polling',async()=>{
 let now=10000;const g=new FixtureGateway();g.caps.supported=false;const s=await started(g,()=>now);try{
  assert.equal(g.queries.length,0);g.caps.supported=true;now+=30001;s.tick();await flush();assert.equal(s.view.order.length,5);assert(s.view.streaming);
  g.caps.supported=false;g.page=async()=>{throw{code:'unsupported'};};now+=30001;s.tick();await flush();assert.equal(s.view.order.length,0);assert(!supported(s.view.discovery));assert(!s.view.streaming);
 }finally{s.dispose();}
});

test('misadvertised unsupported query cannot create an immediate rediscovery loop',async()=>{
 const g=new FixtureGateway();let queries=0;g.page=async()=>{queries++;throw{code:'unsupported'};};const s=await started(g);try{assert(queries<=2);assert.equal(s.view.discovery,null);assert(s.view.stale);}finally{s.dispose();}
});

test('plane controls derive from actual metrics without inventing Flow Inner Outer or Host',async()=>{
 const {availablePlanes}=await import('../src/lib/features/traffic/presentation.ts');
 assert.deepEqual(availablePlanes([]),[]);
 const snapshot=sample();snapshot.planes=snapshot.planes.filter(plane=>plane.plane==='inner');
 assert.deepEqual(availablePlanes([snapshot]),['inner']);
 snapshot.planes[0].available_metrics=[];assert.deepEqual(availablePlanes([snapshot]),[]);
 snapshot.planes[0].available_metrics=['rx_bytes'];snapshot.planes[0].plane='custom';assert.deepEqual(availablePlanes([snapshot,snapshot]),['custom']);
});

test('background suspends UI polling while shared events remain owned; foreground rechecks and rebaselines',async()=>{
 let now=10000;const g=new FixtureGateway();const s=await started(g,()=>now);try{
  const key=scopeKey(scopes[0]);g.advance([0]);g.push([0]);assert(s.view.rows[key].rates['flow.bytes_down']!==null);
  s.setVisible(false);const queries=g.queries.length;const stops=g.stops;
  now+=60000;s.tick();g.status('gap');g.advance([0]);g.push([0]);await flush();
  assert.equal(g.queries.length,queries);assert.equal(g.stops,stops);assert(s.view.stale);
  assert.equal(s.view.rows[key].rates['flow.bytes_down'],undefined);
  s.setVisible(true);await flush();assert(g.queries.length>queries);assert.equal(g.stops,stops);
  assert(!s.view.stale);assert.equal(s.view.rows[key].rates['flow.bytes_down'],null);
 }finally{s.dispose();}
});

function hostSample() {
 const host=sample({kind:'host_interface',name:'test-only-interface'});
 host.planes=[{...host.planes[1],plane:'host',accounting_basis:'os_interface_counters'}];
 host.source_sampled_at_monotonic_ns='9007199254740993000';
 host.source_sampled_at_unix_ms=host.sampled_at_unix_ms;
 return host;
}
test('Host public identity and separate plane are lossless, never an endpoint or Flow alias',()=>{
 const host=hostSample();host.planes[0].counters.rx_bytes='18446744073709551615';
 const decoded=snapshot(host);assert.equal(decoded.scope.kind,'host_interface');assert.equal(decoded.scope.name,'test-only-interface');
 assert.equal(metric(decoded.planes[0],'rx_bytes'),18446744073709551615n);
 assert.notEqual(scopeKey(host.scope),scopeKey({kind:'endpoint',endpoint_id:host.scope.name}));
 assert.throws(()=>snapshot({...host,scope:{kind:'endpoint',endpoint_id:'test-only-interface'}}),/Host/);
 assert.throws(()=>snapshot({...host,planes:[{...host.planes[0],plane:'inner'}]}),/Host/);
 assert.throws(()=>snapshot({...host,scope:{kind:'host_interface',name:''}}),/身份/);
});
test('Host rates use OS source reads, never query timestamps, and unavailable fields remain unknown',()=>{
 const first=hostSample(),previous=observe(undefined,first,true),next=structuredClone(first);
 next.sampled_at_monotonic_ns=String(BigInt(first.sampled_at_monotonic_ns)+1_000_000_000n);
 next.planes[0].counters.rx_bytes=String(BigInt(first.planes[0].counters.rx_bytes)+1000n);
 assert.equal(observe(previous,next,true).rates['host.rx_bytes'],null);
 next.source_sampled_at_monotonic_ns=String(BigInt(first.source_sampled_at_monotonic_ns)+2_000_000_000n);
 assert.equal(observe(previous,next,true).rates['host.rx_bytes'],500);
 next.source_sampled_at_monotonic_ns=null;assert.equal(observe(previous,next,true).rates['host.rx_bytes'],null);
 next.planes[0].available_metrics=[];assert.equal(observe(previous,next,true).rates['host.rx_bytes'],null);
});
test('Host discovery opts every page in only after exact capability and never creates a reset plan',async()=>{
 const {hostSupported}=await import('../src/lib/features/traffic/policy.ts');
 const g=new FixtureGateway();g.caps.capabilities.features.push('traffic_host_interface_statistics_v1');
 assert(!hostSupported(g.caps));g.caps.capabilities.trafficStatistics.host_interface_sampling=true;assert(hostSupported(g.caps));
 g.caps.capabilities.trafficStatistics.resettable_scopes.push('host_interface');g.rows.push(hostSample());g.pageLimit=2;
 const s=await started(g);try{
  assert(g.queries.length>1);assert(g.queries.every(q=>q.include_host_interfaces===true));
  const key=scopeKey(g.rows.at(-1).scope);assert.equal(s.view.rows[key].snapshot.planes[0].plane,'host');
  assert.match(resetReason(g.caps,g.rows.at(-1)),/只读/);assert.throws(()=>s.plan([key]),/只读/);assert.equal(g.commands.length,0);
  g.caps.capabilities.trafficStatistics.host_interface_sampling=false;g.rows.pop();g.registry='2';await s.refresh(true);
  assert.equal(s.view.rows[key],undefined);assert.equal(g.queries.at(-1).include_host_interfaces,undefined);
 }finally{s.dispose();}
 const rogue=new FixtureGateway();rogue.rows.push(hostSample());const rejected=await started(rogue);try{assert(rejected.view.stale);assert.equal(rejected.view.order.length,0);assert.match(String(rejected.view.error),/未协商/);}finally{rejected.dispose();}
});
test('Host event has its own normalized channel and remains an exact Host sample',async()=>{
  const {TrafficStream}=await import('../src/lib/features/traffic/stream.ts');const stream=new TrafficStream(),received=[],statuses=[];
  const host=hostSample();stream.receive({generation:1,event:{eventType:'traffic.hostInterfacesSampled',sourceEventType:'stats.host_interfaces_sampled',sequenceExact:'1',coreInstanceId:'core-a',payload:{kind:'trafficObservation',data:{core_instance_id:'core-a',registry_revision:'1',sampled_at_unix_ms:host.sampled_at_unix_ms,scopes:[host],total:1,next_offset:null}}}},e=>received.push(e),s=>statuses.push(s));
  assert.equal(received.length,1);assert.equal(received[0].payload.scopes[0].scope.kind,'host_interface');assert.deepEqual(statuses,[]);
});

test('Host workspace keeps sampling active and preserves endpoint peak history across page switches', async () => {
  const { HostTrafficWorkspace } = await import('../src/lib/features/traffic/host-workspace.ts');
  const endpointKey = scopeKey({ kind: 'endpoint', endpoint_id: 'wg-a' });
  const otherKey = scopeKey({ kind: 'global' });
  const snapshot = sample({ kind: 'endpoint', endpoint_id: 'wg-a' });
  snapshot.core_instance_id = 'core-a';
  snapshot.generation = '1';
  const view = {
    discovery: discovery(),
    rows: {
      [endpointKey]: {
        snapshot,
        rates: { 'inner.rx_bytes': 2000 },
        points: [{
          at: 1000,
          values: { 'inner.rx_bytes': 2000, 'inner.tx_bytes': 0 },
          intervalMs: 1000,
        }],
        seenAt: 1000,
        baselineValid: true,
      },
    },
    order: [endpointKey],
    loading: false,
    stale: false,
    streaming: true,
    resetting: false,
    error: null,
    result: null,
  };
  const calls = [];
  let listens = 0;
  const client = {
    subscribeView: async (active, keys) => { calls.push({ active, keys: [...keys] }); return view; },
    refreshView: async () => view,
    resetView: async () => view,
    listenView: async () => { listens += 1; return () => {}; },
  };
  const workspace = new HostTrafficWorkspace(client);
  let returned;
  const off = workspace.connect(() => {});
  await flush();
  workspace.session.watch([endpointKey]);
  await flush();
  assert.equal(calls.at(-1).active, true);
  assert.ok(calls.at(-1).keys.includes(endpointKey));
  const beforeSwitch = calls.length;

  // Leaving the endpoint tab unsubscribes the page listener but must not
  // deactivate the host aggregator or forget watched endpoint scopes.
  workspace.session.setVisible(false);
  off();
  await flush();
  workspace.session.setVisible(true);
  const offAgain = workspace.connect(next => { returned = next; });
  await flush();
  assert.equal(listens, 1, 'host event listener is registered once');
  assert.ok(calls.slice(beforeSwitch).every(call => call.active === true));
  assert.equal(returned.rows[endpointKey].points[0].values['inner.rx_bytes'], 2000);

  // Switching to traffic statistics watches other scopes; returning to the
  // endpoint page promotes endpoint keys again without dropping their history.
  workspace.session.watch([otherKey]);
  workspace.session.watch([endpointKey]);
  await flush();
  assert.ok(calls.at(-1).keys.includes(endpointKey));
  assert.ok(calls.at(-1).keys.includes(otherKey));
  offAgain();
  workspace.dispose();
});

test('hidden host views retain history but publish only the latest snapshot on resume', async () => {
  const { HostTrafficSession } = await import('../src/lib/features/traffic/host-workspace.ts');
  let push;
  const subscriptions = [];
  const published = [];
  const session = new HostTrafficSession({
    listenView: async handler => { push = handler; return () => {}; },
    subscribeView: async active => { subscriptions.push(active); return session.view; },
  }, view => published.push(view));
  await session.start();
  await flush();
  published.length = 0;
  for (let cycle = 0; cycle < 3; cycle++) {
    session.setVisible(false);
    for (let i = 0; i < 60; i++) push({ ...session.view, result: String(i) });
    assert.equal(published.length, cycle);
    session.setVisible(true);
    session.setVisible(true);
    assert.equal(published.length, cycle + 1);
    assert.equal(published.at(-1).result, '59');
  }
  assert.deepEqual(subscriptions, [true]);
  session.dispose();
  assert.deepEqual(subscriptions, [true, false]);
});

test('workspace started in background retains endpoint history before first connect without duplicate subscription', async () => {
  const g = new FixtureGateway();
  const workspace = new TrafficWorkspace(g);
  let subscriptions = 0;
  const subscribe = g.subscribe.bind(g);
  g.subscribe = (...args) => { subscriptions++; return subscribe(...args); };
  try {
    workspace.ensureStarted();
    await flush();
    const endpointKey = scopeKey(scopes[3]);
    const globalKey = scopeKey(scopes[0]);
    g.advance(undefined, 1000, 2000);
    g.push();
    g.advance(undefined, 1000, 500);
    g.push();

    let firstView;
    const detach = workspace.connect(view => { firstView = view; });
    assert.equal(subscriptions, 1);
    assert(firstView.rows[endpointKey].points.length >= 3);
    assert.equal(firstView.rows[endpointKey].points.at(-2).values['inner.rx_bytes'], 2000);
    assert.equal(firstView.rows[endpointKey].points.at(-1).values['inner.rx_bytes'], 500);
    assert.equal(firstView.rows[globalKey].points.length, 0);
    detach();
  } finally {
    workspace.dispose();
  }
});
