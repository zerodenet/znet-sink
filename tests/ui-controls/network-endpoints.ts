import type { EndpointCatalog, EndpointGateway, NetworkEndpoint } from '../../src/lib/features/endpoints/types';
import { getAppConfig } from './config';
import { capabilityFixture } from './kernel-capabilities';
let configuredPeer = 'example.test:51820';
window.addEventListener('fixture-change-peer', () => { configuredPeer = 'changed.test:51820'; });
const params = () => new URLSearchParams(location.search);
const base = (tag: string, protocol: string): NetworkEndpoint => ({
  endpoint_id:`resource:${tag}`,tag,protocol,inbound_tags:[`endpoint/${tag}`],outbound_tags:[tag],
  supported:{directions:{inbound:true,outbound:true},operations:['list','get','details','set_state','set_directions','restart','clear_overrides'],packet:true,stream:false,datagram:false,derived_stream:true,derived_datagram:true},
  enabled:true,allowed:{inbound:true,outbound:true},effective:{inbound:true,outbound:true},state:'running',health:'unknown',state_source:'config',
  core_instance_id:'core-1',generation:1,observed_at_unix_ms:Date.now(),started_at_unix_ms:Date.now()-180000,
  counters:{inner_rx_bytes:null,inner_tx_bytes:null,outer_rx_bytes:null,outer_tx_bytes:null,active_packet_routes:null,active_stream_flows:0,active_datagram_flows:2},last_error:null,
});
let endpoints=[base('wg-a','wireguard'),base('mesh-b','future_mesh')];
if (params().has('tailscale')) {
  endpoints = [base('wg-a', 'wireguard'), base('ts-office', 'tailscale')];
}
window.addEventListener('fixture-endpoint-remove', () => { endpoints = endpoints.filter(row => row.tag !== 'wg-a'); });
if (params().has('legacy-role-stats')) endpoints=endpoints.map(row=>({...row,configuration:{origin:'legacy'},endpoint_id:`opaque-role/${row.tag}`,inbound_tags:[],allowed:{inbound:false,outbound:true},effective:{inbound:false,outbound:true},counters:{...row.counters,active_stream_flows:0,active_datagram_flows:0,active_packet_routes:null}}));
if (params().has('long-details')) {
  endpoints[0].inbound_tags = ['endpoint/' + 'long-resource-name-'.repeat(8)];
  endpoints[0].outbound_tags = ['outbound/' + 'long-resource-name-'.repeat(8)];
}
let lastSample = Date.now();
let sample = 0;
let frozen = false;
window.addEventListener('fixture-freeze-traffic', () => { frozen = true; });
window.addEventListener('fixture-resume-traffic', () => { frozen = false; });
function observeTraffic() {
  if (params().has('frozen-samples') && frozen) return;
  const now = Date.now();
  const elapsed = Math.max(0, now - lastSample) / 1000;
  sample++;
  endpoints.forEach((row, index) => {
    row.observed_at_unix_ms = now;
    if (params().has('missing-counters')) {
      row.counters.inner_rx_bytes = null;
      row.counters.inner_tx_bytes = null;
      return;
    }
    const activity = row.enabled ? .55 + .45 * Math.sin(sample * 1.3 + index) : 0;
    row.counters.inner_rx_bytes = (row.counters.inner_rx_bytes ?? 2500000) + Math.round(elapsed * activity * (index ? 16000 : 84000));
    row.counters.inner_tx_bytes = (row.counters.inner_tx_bytes ?? 1400000) + Math.round(elapsed * activity * (index ? 42000 : 24000));
    if (params().has('zero-counters')) { row.counters.inner_rx_bytes = 0; row.counters.inner_tx_bytes = 0; }
  });
  lastSample = now;
}
// This fixture models the client overlay, never a kernel source-file save.
const localOverrides: Record<string, {enabled?:boolean;directions?:NetworkEndpoint['allowed']}> = {};
let readState={delay:0,catalogError:false,detailsError:false};
let peerReads = 0;
let holdCatalog = false;
let releaseCatalog: (()=>void) | undefined;
window.addEventListener('fixture-endpoint-hold-read',()=>{holdCatalog=true;});
window.addEventListener('fixture-endpoint-release-read',()=>{holdCatalog=false;releaseCatalog?.();releaseCatalog=undefined;});
let showAddresses=true;
window.addEventListener('fixture-endpoint-read-state',event=>{
  readState={...readState,...(event as CustomEvent<typeof readState>).detail};
});
window.addEventListener('fixture-endpoint-facts',event=>{
  const facts=(event as CustomEvent<{tag?:string;error?:boolean|string;addresses?:boolean;health?:NetworkEndpoint['health'];recovery?:NetworkEndpoint['recovery']}>).detail;
  const target = (facts.tag ? endpoints.find((row) => row.tag === facts.tag) : endpoints[0]) ?? endpoints[0];
  if(facts.addresses!==undefined)showAddresses=facts.addresses;
  if(facts.error!==undefined)target.last_error=typeof facts.error==='string'?{code:'operation',message:facts.error}:facts.error?{code:'transport',message:'端点握手暂时失败。'.repeat(20)}:null;
  if(facts.health!==undefined)target.health=facts.health;
  if(facts.recovery!==undefined)target.recovery=facts.recovery;
});

window.addEventListener('fixture-reload-config', () => {
  endpoints.forEach(row => {
    const preference=localOverrides[row.endpoint_id];
    row.enabled=preference?.enabled ?? true;
    row.allowed={...(preference?.directions ?? {inbound:true,outbound:true})};
    row.state=row.enabled?'running':'stopped';
    row.effective=row.enabled?{...row.allowed}:{inbound:false,outbound:false};
    row.generation=(row.generation??0)+1;
    row.state_source='config';
  });
});
export const endpointGateway: EndpointGateway = {
  async catalog(): Promise<EndpointCatalog> {
    window.dispatchEvent(new Event('fixture-endpoint-catalog-read'));
    if (params().has('invalid-local-directions') && userEndpointsStore.some(row => !row.directions.inbound && !row.directions.outbound)) {
      throw { code: 'invalid_argument', message: '端点必须启用至少一个方向' };
    }
    if(holdCatalog)await new Promise<void>(resolve=>{releaseCatalog=resolve;window.dispatchEvent(new Event('fixture-endpoint-held'));});
    if(readState.delay)await new Promise(resolve=>setTimeout(resolve,readState.delay));
    if(readState.catalogError)throw {code:'connection_closed',message:'端点目录连接中断。'.repeat(20)};
    if (params().has('slow-observation')) await new Promise(resolve => setTimeout(resolve, 250));
    observeTraffic();
    const capabilities=capabilityFixture();
    if (params().get('version')==='v002') return {capabilities,endpoints:[],profileId:'profile-a',editableEndpointIds:[],localOverrideIds:[]};
    capabilities.features=['network_endpoint_catalog_v1','network_endpoint_control_v1',...(params().has('old-preconditions')?[]:['network_endpoint_control_preconditions_v1'])];
    capabilities.globalLimitations=[params().has('old-control') ? 'endpoint_live_direction_contraction_requires_stop' : 'endpoint_live_outbound_direction_contraction_requires_stop'];
    if (params().has('observe-only')) endpoints.forEach(row => { row.supported.operations=['list','get','details']; });
    window.dispatchEvent(new Event('fixture-endpoint-catalog-complete'));
    return {capabilities,endpoints:structuredClone(endpoints),profileId:'profile-a',editableEndpointIds:params().has('unowned')?[]:endpoints.map(row=>row.endpoint_id),localOverrideIds:Object.keys(localOverrides),configuredAddresses:Object.fromEntries(endpoints.flatMap(row=>{
      if (row.tag === 'wg-a') return [[row.endpoint_id, showAddresses ? ['10.66.0.2/32', 'fd66:1234:5678:90ab::2/128'] : []]];
      if (row.protocol === 'tailscale') return [[row.endpoint_id, showAddresses ? ['100.64.0.12', 'fd7a:115c:a1e0::12'] : []]];
      return [];
    }))};
  },
  async control(input) {
    window.dispatchEvent(new CustomEvent('fixture-save',{detail:input}));
    if (params().has('conflict')) throw {code:'conflict',message:'端点意图已变化，请刷新后重试'};
    if (params().has('delayed')) await new Promise(resolve=>setTimeout(resolve,700));
    const row=endpoints.find(row=>row.endpoint_id===input.endpointId)!;
    if (input.profileId!=='profile-a') throw {message:'配置已变化'};
    const action=input.action;
    const restartRequired=action.operation==='set_directions' && row.state==='running' &&
      ((row.allowed.outbound && !action.directions.outbound) || (params().has('old-control') && row.allowed.inbound && !action.directions.inbound));
    if(restartRequired && action.operation==='set_directions') {
      const original=structuredClone(row);
      row.enabled=false;row.state='stopped';
      row.allowed={...action.directions};
      if(params().has('restart-failure')) {
        row.allowed={...original.allowed};row.enabled=original.enabled;row.state=original.state;
        throw {code:'internal',message:'方向切换失败，已恢复原状态：端点启用失败'};
      }
      row.enabled=original.enabled;row.state=original.state;
    } else {
      if(action.operation==='set_state') row.enabled=action.enabled;
      if(action.operation==='set_directions') row.allowed={...action.directions};
    }
    if(action.operation==='set_state') (localOverrides[row.endpoint_id] ??= {}).enabled=action.enabled;
    if(action.operation==='set_directions') (localOverrides[row.endpoint_id] ??= {}).directions={...action.directions};
    row.state=row.enabled?'running':'stopped';
    row.effective=row.enabled?{...row.allowed}:{inbound:false,outbound:false};
    row.generation=(row.generation ?? 0)+1;
    if(action.operation!=='restart') row.state_source='runtime_override';
    return structuredClone(row);
  },
  async details(endpointId) {
    if (params().get('mode') === 'peer-refresh') {
      const request = ++peerReads;
      window.dispatchEvent(new Event('fixture-peer-read'));
      if (request === 2) {
        await new Promise<void>(resolve => window.addEventListener('fixture-release-peer', () => resolve(), { once: true }));
      }
      return {
        endpoint_id: endpointId, generation: 1, schema_id: 'zero.endpoint.wireguard.v1', schema_version: 1,
        details: { peers: [{ peer_id: `name${request}`, allowed_ips: [`10.0.0.${request}/32`] }] },
      };
    }
    if(readState.delay)await new Promise(resolve=>setTimeout(resolve,readState.delay));
    if(readState.detailsError)throw {code:'connection_closed',message:'协议详情读取中断'};
    if (params().has('slow-observation')) await new Promise(resolve => setTimeout(resolve, 250));
    const row=endpoints.find(row=>row.endpoint_id===endpointId)!;
    if (row.protocol === 'tailscale') {
      return {
        endpoint_id: endpointId,
        generation: row.generation,
        schema_id: 'zero.endpoint.tailscale.v1',
        schema_version: 1,
        details: {
          phase: 'running',
          self_node_key: 'nodekey:7f2e91b8a4c01234567890abcdef',
          self_addresses: ['100.64.0.12', 'fd7a:115c:a1e0::12'],
          home_derp: 4,
          selected_exit_node: null,
          magic_dns_suffix: 'tailnet-demo.ts.net',
          connected_derp_regions: [4, 12],
          last_error: null,
          peers: [
            {
              public_key: 'nodekey:peer-alpha-99887766',
              home_derp: 4,
              best_addr: '203.0.113.42:41641',
              trusted_direct: true,
              last_handshake_age_ms: 4200,
            },
          ],
        },
      };
    }
    return {endpoint_id:endpointId,generation:row.generation,schema_id:row.protocol==='wireguard'?'zero.endpoint.wireguard.v1':'zero.endpoint.future.v1',schema_version:1,
      details:row.protocol==='wireguard'?{peers:[{peer_id:params().has('long-details') ? 'wireguard:q3b2T3yN7WvK5sR8dM1xP4cL6jH9aF0uE2nG5zB7kVQ=' : 'peer-1',public_key:params().has('long-details') ? 'q3b2T3yN7WvK5sR8dM1xP4cL6jH9aF0uE2nG5zB7kVQ=' : 'public-only',allowed_ips:params().has('long-details') ? ['10.0.0.0/24','fd00:1234:5678:9abc::/64'] : ['10.0.0.0/24'],configured_endpoint:params().has('long-details') ? 'wireguard.' + 'long-hostname.'.repeat(6) + 'example.test:51820' : configuredPeer,authenticated_endpoint:null,source_known:null,health:null}]}:{connected:null}};
  },
};

let userEndpointsStore: import('../../src/lib/features/endpoints/library').UserEndpoint[] = [];
if (params().has('invalid-local-directions')) {
  userEndpointsStore = [{tag:'wg-a', enabled:true, directions:{inbound:false,outbound:false},
    protocol:{type:'wireguard', private_key:btoa('a'.repeat(32)), addresses:['10.66.0.2/32'],
      peers:[{public_key:btoa('b'.repeat(32)), endpoint:'example.test:51820', allowed_ips:['10.0.0.0/24']}]}}];
}
let userEndpointsRev = 1;
export const loadUserEndpoints = async (): Promise<import('../../src/lib/features/endpoints/library').UserEndpointLibrary> => ({
  protocols: [
    { type: 'wireguard', label: 'WireGuard' },
    { type: 'tailscale', label: 'Tailscale' },
  ],
  revision: `rev-${userEndpointsRev}`,
  endpoints: structuredClone(userEndpointsStore),
});
export const saveUserEndpoints = async (
  expectedRevision: string,
  nextEndpoints: import('../../src/lib/features/endpoints/library').UserEndpoint[],
): Promise<import('../../src/lib/features/endpoints/library').UserEndpointLibrary> => {
  if (expectedRevision !== `rev-${userEndpointsRev}`) {
    throw { code: 'conflict', message: '本地端点列表已变化，请刷新后重新编辑' };
  }
  if (nextEndpoints.some(row => !row.directions.inbound && !row.directions.outbound)) {
    throw {code:'invalid_argument', message:'端点必须启用至少一个方向'};
  }
  userEndpointsStore = structuredClone(nextEndpoints);
  if (params().has('invalid-local-directions')) {
    for (const saved of nextEndpoints) {
      const row = endpoints.find(row => row.tag === saved.tag);
      if (!row) continue;
      row.allowed = {...saved.directions}; row.enabled = saved.enabled;
      row.state = saved.enabled ? 'running' : 'stopped';
      row.effective = saved.enabled ? {...saved.directions} : {inbound:false,outbound:false};
    }
  }
  userEndpointsRev += 1;
  window.dispatchEvent(new CustomEvent('fixture-save', { detail: { userEndpoints: structuredClone(userEndpointsStore) } }));
  return loadUserEndpoints();
};

export const inspectEndpointPolicies = async (
  _profileId?: string | null,
): Promise<import('../../src/lib/features/endpoints/library').EndpointPoliciesInspection> => {
  let source = userEndpointsStore;
  if (source.length === 0) {
    try {
      const app = (await getAppConfig()) as { userEndpoints?: unknown };
      if (Array.isArray(app.userEndpoints) && app.userEndpoints.length > 0) {
        source = app.userEndpoints as import('../../src/lib/features/endpoints/library').UserEndpoint[];
      }
    } catch {
      // ignore fallback errors in test harness
    }
  }
  const summaries = source.map((row) => {
    const active = row.enabled !== false && row.directions?.outbound !== false;
    const inactiveReason = row.enabled === false ? '端点已停用' : row.directions?.outbound === false ? '端点仅入站（未启用出站）' : null;
    return {
      tag: row.tag,
      protocol: row.protocol?.type ?? 'wireguard',
      configuredEnabled: row.enabled !== false,
      effectiveEnabled: row.enabled !== false,
      inbound: Boolean(row.directions?.inbound),
      outbound: row.directions?.outbound !== false,
      active,
      inactiveReason,
      captureCidrs: row.policy?.capture_cidrs ?? [],
      captureMode: (row.policy?.capture_mode === 'preserve_source' ? 'preserve_source' : 'translate') as 'translate' | 'preserve_source',
      dnsServers: row.dns?.servers ?? [],
      dnsDomains: row.policy?.dns_domains ?? [],
      searchDomains: row.dns?.search_domains ?? [],
      useAsDefault: Boolean(row.dns?.use_as_default),
      capabilities: { captureCidrs: true, dnsDomains: true },
    };
  });
  return {
    profileId: 'profile-a',
    profileName: 'dog-sub',
    endpoints: summaries,
    derivedRoutes: summaries
      .filter((s) => s.captureCidrs.length > 0)
      .map((s) => ({
        id: `endpoint-route:${s.tag}`,
        endpointTag: s.tag,
        protocol: s.protocol,
        cidrs: s.captureCidrs,
        outbound: s.tag,
        routeMode: s.captureMode === 'preserve_source' ? 'packet' : 'translate',
        active: s.active,
        inactiveReason: s.inactiveReason,
      })),
    derivedDnsServers: summaries.flatMap((s) =>
      s.dnsServers.map((address, idx) => ({
        serverTag: `client-endpoint-dns-${s.tag}-${idx}`,
        endpointTag: s.tag,
        address,
        port: 53,
        detour: s.tag,
        useAsDefault: s.useAsDefault && idx === 0,
        active: s.active,
        inactiveReason: s.inactiveReason,
      })),
    ),
    derivedDnsDispatches: summaries
      .filter((s) => s.dnsDomains.length > 0 && s.dnsServers.length > 0)
      .map((s) => ({
        id: `endpoint-dns-dispatch:${s.tag}`,
        endpointTag: s.tag,
        serverTag: `client-endpoint-dns-${s.tag}-0`,
        domains: s.dnsDomains,
        active: s.active,
        inactiveReason: s.inactiveReason,
      })),
    bypassPlan: {
      savedRules: ['127.0.0.0/8', '192.168.0.0/16', 'localhost', '<local>'],
      subtractedCidrs: summaries
        .filter((s) => s.active)
        .flatMap((s) => s.captureCidrs.map((cidr) => ({ cidr, endpointTag: s.tag }))),
      effectiveTunExcludeCidrs: ['127.0.0.0/8', '192.168.0.0/16'],
      tunExcludeCount: 2,
      tunExcludeLimit: 128,
      tunExcludeError: null,
      platform: 'windows',
      effectiveSystemProxyBypass: ['127.*', '192.168.*', 'localhost', '<local>'],
      unsupportedSystemProxyCidrs: [],
      windowsProxyOverrideLength: 35,
      windowsProxyOverrideLimit: 2064,
    },
    conflicts: [],
  };
};

type FixtureTailscaleIdentity = {
  status: 'absent' | 'valid_local' | 'corrupt' | 'incompatible_version' | 'unreadable';
  fileExists: boolean;
  localIdentityValid: boolean;
  exists: boolean;
  managed: boolean;
  statePath: string | null;
  formatVersion?: number | null;
  reasonCode?: string | null;
};

const tailscaleIdentities = new Map<string, FixtureTailscaleIdentity>();
window.addEventListener('fixture-tailscale-identity', (event) => {
  const detail = (
    event as CustomEvent<
      Partial<FixtureTailscaleIdentity> & { key: string; managed?: boolean; statePath?: string | null }
    >
  ).detail;
  const status = detail.status ?? (detail.localIdentityValid || detail.exists ? 'valid_local' : 'absent');
  const localIdentityValid = detail.localIdentityValid ?? status === 'valid_local';
  const fileExists =
    detail.fileExists ??
    (status === 'valid_local' || status === 'corrupt' || status === 'incompatible_version');
  tailscaleIdentities.set(detail.key, {
    status,
    fileExists,
    localIdentityValid,
    exists: localIdentityValid,
    managed: detail.managed ?? true,
    statePath: detail.statePath ?? null,
    formatVersion: detail.formatVersion ?? (status === 'valid_local' ? 1 : null),
    reasonCode: detail.reasonCode ?? null,
  });
});

export const inspectTailscaleIdentity = async (tag?: string | null, statePath?: string | null) => {
  const explicit = statePath?.trim() || '';
  if (explicit) {
    const known = tailscaleIdentities.get(explicit) ?? (tag ? tailscaleIdentities.get(tag) : undefined);
    if (known && (known.statePath === explicit || !known.statePath)) {
      return { ...known, statePath: explicit };
    }
    return {
      status: 'absent' as const,
      fileExists: false,
      localIdentityValid: false,
      exists: false,
      managed: explicit.includes('endpoint-state/tailscale/'),
      statePath: explicit,
      formatVersion: null,
      reasonCode: null,
    };
  }
  if (tag && tailscaleIdentities.has(tag)) {
    return { ...tailscaleIdentities.get(tag)! };
  }
  return {
    status: 'absent' as const,
    fileExists: false,
    localIdentityValid: false,
    exists: false,
    managed: true,
    statePath: null,
    formatVersion: null,
    reasonCode: null,
  };
};

export const resetTailscaleIdentity = async (tag: string) => {
  const existing = tailscaleIdentities.get(tag);
  const deleted = Boolean(existing?.fileExists && existing?.managed);
  const cleared: FixtureTailscaleIdentity = {
    status: 'absent',
    fileExists: false,
    localIdentityValid: false,
    exists: false,
    managed: existing?.managed ?? true,
    statePath: existing?.statePath ?? null,
    formatVersion: null,
    reasonCode: null,
  };
  if (existing && existing.managed) {
    tailscaleIdentities.set(tag, cleared);
    if (existing.statePath && tailscaleIdentities.has(existing.statePath)) {
      tailscaleIdentities.set(existing.statePath, { ...cleared });
    }
  }
  return {
    deleted,
    ...cleared,
  };
};
