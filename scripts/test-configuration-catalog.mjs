import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import ts from 'typescript';
function load(file, deps = {}) {
  const {outputText} = ts.transpileModule(readFileSync(file, 'utf8'), {compilerOptions:{module:ts.ModuleKind.CommonJS,target:ts.ScriptTarget.ES2022}});
  const exports = {};
  new Function('require','exports', outputText)(name => { assert.ok(name in deps, name); return deps[name]; }, exports);
  return exports;
}
const model = load('src/lib/features/configuration/catalog.ts', {
  '$lib/features/mobile/subscription-usage': load('src/lib/features/mobile/subscription-usage.ts'),
});
const entry = (extra = {}) => ({id:'profile:original',profileId:'original',name:'配置',active:false,hasContent:true,format:'json',path:null,sources:[],...extra});
test('source filtering groups legacy shared sources by configuration and finds their source names', () => {
  const entries = [entry(),entry({id:'profile:shared',name:'来源配置',sources:[{name:'A'},{name:'B'}]})];
  assert.equal(model.filterConfigurations(entries,'subscription','').length,1);
  assert.equal(model.filterConfigurations(entries,'all','B')[0].id,'profile:shared');
  assert.equal(model.filterConfigurations(entries,'local','')[0].profileId,'original');
});
test('used traffic is derived only from both directions and missing usage remains unknown', () => {
  assert.equal(model.subscriptionUsedBytes({uploadBytes:100,downloadBytes:200}),300);
  assert.equal(model.subscriptionUsedBytes({}),null);
  assert.equal(model.subscriptionUsedBytes({uploadBytes:0,downloadBytes:0}),0);
  assert.equal(model.subscriptionUsedBytes({uploadBytes:1}),null);
  assert.equal(model.subscriptionUsedBytes({uploadBytes:Number.MAX_SAFE_INTEGER,downloadBytes:1}),null);
});
test('only usable configurations or enabled manual pending sources can be selected', () => {
  const choices = model.configurationOptions([entry(),entry({id:'subscription:pending',profileId:null,hasContent:false,sources:[{enabled:true}]}),
    entry({id:'subscription:paused',hasContent:false,sources:[{enabled:false}]})]);
  assert.deepEqual(choices.map(option => option.disabled),[false,false,true]);
});
function serviceHarness(failSync = false) {
  const calls=[];
  const service = load('src/lib/services/configuration-catalog.ts', {
    '@tauri-apps/api/core':{invoke:async command=>{calls.push(command);return[];}},
    './proxy-config-signal.svelte':{proxyConfigSignal:{revision:0}},
    './config':{
      getProxyConfig:async id=>{calls.push(['get',id]);return{id};},
      setActiveProxyConfig:async id=>{calls.push(['activate',id]);return{id};},
      syncSubscription:async id=>{calls.push(['sync',id]);if(failSync)throw new Error('rejected');return{targetProxyConfigId:'generated'};},
    },
  }); return{service,calls};
}
test('both modes activate existing identity without updating its source',async()=>{
  const h=serviceHarness();await h.service.activateConfiguration(entry());
  assert.deepEqual(h.calls,[['activate','original']]);
});
test('pending sources sync once before explicit activation; failures never activate',async()=>{
  const pending=entry({hasContent:false,profileId:null,sources:[{id:'s',enabled:true}]});
  const h=serviceHarness();await h.service.activateConfiguration(pending);
  assert.deepEqual(h.calls,[['sync','s'],['activate','generated']]);
  const rejected=serviceHarness(true);await assert.rejects(rejected.service.activateConfiguration(pending),/rejected/);
  assert.deepEqual(rejected.calls,[['sync','s']]);
});
test('pending content without an enabled source is rejected without syncing',async()=>{
  const h=serviceHarness();await assert.rejects(h.service.activateConfiguration(entry({hasContent:false,sources:[{id:'paused',enabled:false}]})),/配置管理/);
  assert.deepEqual(h.calls,[]);
});

test('a confirmed activation survives failed follow-up reads and folds a pending identity once',()=>{
  const source={id:'s',name:'original source',policySelections:{Proxy:'chosen'}};
  const pending=entry({id:'subscription:s',profileId:null,hasContent:false,sources:[source]});
  const committed={id:'new',name:'new profile',content:{},format:'json',active:true,updatedAtUnixMs:10};
  const next=model.acceptActivatedConfiguration([entry({active:true}),pending],pending.id,committed);
  assert.equal(next.filter(item=>item.active).length,1);
  assert.equal(next.find(item=>item.active).profileId,'new');
  assert.equal(next.find(item=>item.active).sources[0].policySelections.Proxy,'chosen');
  assert.equal(source.targetProxyConfigId,undefined,'do not rewrite a caller-owned snapshot');
  const repeated=model.acceptActivatedConfiguration(next,pending.id,committed);
  assert.equal(repeated.filter(item=>item.profileId==='new').length,1);
});
