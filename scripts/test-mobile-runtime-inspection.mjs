import assert from 'node:assert/strict';
import {test} from 'node:test';
import {parseRuntimeInspection} from '../src/lib/features/mobile/runtime-inspection.ts';
function receipt(){return {status:'confirmed',transport:'pinned-ipc',coreInstanceId:'actual-instance',vpnObservation:'unprovided',receipt:{operationId:'original-read',profileId:'profile',coreInstanceId:'actual-instance',state:'confirmed',mutation:false}};}
test('actual runtime identity stays exact and never claims VPN forwarding',()=>{const result=parseRuntimeInspection(receipt());assert.equal(result.coreInstanceId,'actual-instance');assert.equal(result.vpnObservation,'unprovided');});
test('wrong identity, unknown receipt and mutation cannot be displayed as confirmed read',()=>{for(const patch of [{coreInstanceId:'old'},{state:'unknown'},{mutation:true}]){const result=receipt();Object.assign(result.receipt,patch);assert.throws(()=>parseRuntimeInspection(result));}});
test('empty or invalid instance identity is refused',()=>{for(const id of ['',null,123]){const result=receipt();result.coreInstanceId=id;result.receipt.coreInstanceId=id;assert.throws(()=>parseRuntimeInspection(result));}});
