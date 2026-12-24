<script lang="ts">
  import { KeyRound, Network, Clock3, ShieldCheck, ChevronRight, Globe, Server, AlertTriangle } from '@lucide/svelte';
  import { wireGuardPeerLabel } from '$lib/features/endpoints/peer-label';
  import type { EndpointDetails } from '$lib/features/endpoints/types';
  let { snapshot }: { snapshot: EndpointDetails } = $props();
  type WireGuardPeer = {
    peer_id: string | null; public_key: string; allowed_ips: string[];
    configured_endpoint: string | null; authenticated_endpoint: string | null;
    source_known: boolean | null; last_authenticated_packet_age_ms?: number | null;
    health?: { state: string; last_handshake_age_ms?: number | null } | null;
  };
  type TailscalePeer = {
    public_key: string;
    home_derp: number | null;
    effective_derp?: number | null;
    active_path?: 'direct' | 'derp' | 'none' | string | null;
    best_addr: string | null;
    best_addr_latency_ms?: number | null;
    trusted_direct: boolean;
    last_handshake_age_ms?: number | null;
  };
  type TailscaleDetails = {
    phase?: string | null;
    self_node_key?: string | null;
    self_addresses?: string[];
    home_derp?: number | null;
    selected_exit_node?: string | null;
    magic_dns_suffix?: string | null;
    connected_derp_regions?: number[];
    derp_latencies_ms?: Record<string, number>;
    mapping_varies_by_dest_ip?: boolean | null;
    working_ipv6?: boolean | null;
    portmap_protocol?: string | null;
    portmap_external_addr?: string | null;
    advertised_endpoints?: string[];
    last_error?: string | null;
    peers?: TailscalePeer[];
  };
  const peers = $derived.by<WireGuardPeer[] | null>(() => {
    if (snapshot.schema_id !== 'zero.endpoint.wireguard.v1' || snapshot.schema_version !== 1) return null;
    const data = snapshot.details as { peers?: WireGuardPeer[] } | null;
    return Array.isArray(data?.peers) ? data.peers : null;
  });
  const tailscale = $derived.by<TailscaleDetails | null>(() => {
    if (snapshot.schema_id !== 'zero.endpoint.tailscale.v1' || snapshot.schema_version !== 1) return null;
    if (!snapshot.details || typeof snapshot.details !== 'object') return null;
    return snapshot.details as TailscaleDetails;
  });
  const derpLatencyRows = $derived.by(() => {
    const raw = tailscale?.derp_latencies_ms;
    if (!raw || typeof raw !== 'object') return [];
    return Object.entries(raw)
      .filter(([, ms]) => typeof ms === 'number' && Number.isFinite(ms))
      .map(([region, ms]) => ({ region: Number(region), ms }))
      .sort((a, b) => a.ms - b.ms || a.region - b.region);
  });
  function age(value: number | null | undefined) { return value == null ? '—' : `${(value / 1000).toFixed(1)} 秒前`; }
  function latencyLabel(ms: number | null | undefined) { return ms == null ? '—' : `${ms} ms`; }
  function natTypeLabel(varies: boolean | null | undefined) {
    if (varies === true) return '对称 NAT（端口随目标变化）';
    if (varies === false) return '锥形 NAT（端口稳定）';
    return '探测中';
  }
  function ipv6Label(working: boolean | null | undefined) {
    if (working === true) return '可用';
    if (working === false) return '不可用';
    return '未探测';
  }
  function portmapLabel(proto: string | null | undefined, addr: string | null | undefined) {
    if (proto && addr) return `${proto.toUpperCase()} · ${addr}`;
    if (proto) return proto.toUpperCase();
    return '未映射';
  }
  function peerPathLabel(peer: TailscalePeer) {
    if (peer.active_path === 'direct' || (!peer.active_path && peer.trusted_direct)) {
      return peer.best_addr_latency_ms != null ? `直连 · ${peer.best_addr_latency_ms} ms` : '直连已验证';
    }
    if (peer.active_path === 'none') return '路径未就绪';
    const derp = peer.effective_derp ?? peer.home_derp;
    return derp != null && derp > 0 ? `DERP #${derp} 中继` : 'DERP 中继';
  }
  function tailscalePhaseLabel(phase: string | null | undefined) {
    if (!phase) return '未知';
    const map: Record<string, string> = {
      running: '运行中',
      starting: '启动中',
      connecting_control: '连接控制面',
      registering: '注册节点',
      authenticating: '认证中',
      connecting: '连接中',
      stopped: '已停止',
      degraded: '降级',
      error: '异常',
      failed: '失败',
    };
    return map[phase.toLowerCase()] ?? phase;
  }
</script>
{#if peers}
  {#each peers as peer, index}
    <section class="peer" aria-label={`Peer ${index + 1}`}>
      <div class="peer-heading">
        <span class="peer-icon"><Network size={17} /></span>
        <h4>{wireGuardPeerLabel(index, peer.peer_id)}</h4>
        <span class="health" title="内核报告的健康事实">{peer.health?.state === 'healthy' ? '健康' : peer.health?.state === 'degraded' ? '降级' : peer.health?.state ?? '健康未知'}</span>
      </div>
      <dl class="peer-fields">
        <div class="key-field"><dt><KeyRound size={13} />公钥</dt><dd class="mono key">{peer.public_key}</dd></div>
        <div><dt>配置远端</dt><dd class="mono">{peer.configured_endpoint ?? '未配置'}</dd></div>
        <div><dt>认证远端</dt><dd class="mono" class:unknown={peer.authenticated_endpoint == null}>{peer.authenticated_endpoint ?? '未提供'}</dd></div>
        <div class="networks"><dt>允许网段</dt><dd>{#each peer.allowed_ips as ip}<span class="network mono">{ip}</span>{:else}<span class="unknown">无</span>{/each}</dd></div>
      </dl>
      <dl class="peer-facts">
        <div><dt><Clock3 size={13} />最近握手</dt><dd title={peer.health?.last_handshake_age_ms == null ? '内核未提供' : undefined}>{age(peer.health?.last_handshake_age_ms)}</dd></div>
        <div><dt><Clock3 size={13} />认证报文</dt><dd title={peer.last_authenticated_packet_age_ms == null ? '内核未提供' : undefined}>{age(peer.last_authenticated_packet_age_ms)}</dd></div>
        <div><dt><ShieldCheck size={13} />来源已知</dt><dd title={peer.source_known == null ? '内核未提供' : undefined}>{peer.source_known == null ? '—' : peer.source_known ? '是' : '否'}</dd></div>
      </dl>
    </section>
  {/each}
{/if}
{#if tailscale}
  <section class="peer" aria-label="Tailscale 节点状态">
    <div class="peer-heading">
      <span class="peer-icon"><Globe size={17} /></span>
      <h4>Tailscale 节点状态</h4>
      <span class="health" title="内核报告的运行阶段">{tailscalePhaseLabel(tailscale.phase)}</span>
    </div>
    {#if tailscale.last_error}
      <div class="ts-error" role="alert">
        <AlertTriangle size={14} />
        <span>{tailscale.last_error}</span>
      </div>
    {/if}
    <dl class="peer-fields">
      {#if tailscale.self_node_key}
        <div class="key-field"><dt><KeyRound size={13} />本机节点公钥</dt><dd class="mono key">{tailscale.self_node_key}</dd></div>
      {/if}
      <div class="networks">
        <dt>Tailnet 地址</dt>
        <dd>
          {#each tailscale.self_addresses ?? [] as ip}
            <span class="network mono">{ip}</span>
          {:else}
            <span class="unknown">尚未分配</span>
          {/each}
        </dd>
      </div>
      <div><dt><Server size={13} />主 DERP 区域</dt><dd class="mono">{tailscale.home_derp != null && tailscale.home_derp > 0 ? `DERP #${tailscale.home_derp}` : '未连接'}</dd></div>
      <div><dt>已连 DERP</dt><dd class="mono">{tailscale.connected_derp_regions?.length ? tailscale.connected_derp_regions.map((id) => `#${id}`).join(', ') : '—'}</dd></div>
      <div><dt>NAT 类型</dt><dd class:unknown={tailscale.mapping_varies_by_dest_ip == null}>{natTypeLabel(tailscale.mapping_varies_by_dest_ip)}</dd></div>
      <div><dt>端口映射</dt><dd class="mono" class:unknown={!tailscale.portmap_protocol}>{portmapLabel(tailscale.portmap_protocol, tailscale.portmap_external_addr)}</dd></div>
      <div><dt>IPv6 连通</dt><dd class:unknown={tailscale.working_ipv6 == null}>{ipv6Label(tailscale.working_ipv6)}</dd></div>
      <div><dt>MagicDNS 后缀</dt><dd class="mono" class:unknown={!tailscale.magic_dns_suffix}>{tailscale.magic_dns_suffix ?? '未启用'}</dd></div>
      <div><dt>出口节点</dt><dd class="mono" class:unknown={!tailscale.selected_exit_node}>{tailscale.selected_exit_node ?? '未使用'}</dd></div>
      {#if derpLatencyRows.length}
        <div class="networks">
          <dt>DERP Netcheck 延迟</dt>
          <dd>
            {#each derpLatencyRows as row}
              <span class="network mono">#{row.region} · {row.ms} ms</span>
            {/each}
          </dd>
        </div>
      {/if}
      {#if tailscale.advertised_endpoints?.length}
        <div class="networks">
          <dt>已通告端点</dt>
          <dd>
            {#each tailscale.advertised_endpoints as ep}
              <span class="network mono">{ep}</span>
            {/each}
          </dd>
        </div>
      {/if}
    </dl>
  </section>

  {#if tailscale.peers?.length}
    {#each tailscale.peers as peer, index}
      <section class="peer" aria-label={`Tailscale Peer ${index + 1}`}>
        <div class="peer-heading">
          <span class="peer-icon"><Network size={17} /></span>
          <h4>Peer {index + 1}</h4>
          <span class="health">{peerPathLabel(peer)}</span>
        </div>
        <dl class="peer-fields">
          <div class="key-field"><dt><KeyRound size={13} />公钥</dt><dd class="mono key">{peer.public_key}</dd></div>
          <div><dt>最优直连地址</dt><dd class="mono" class:unknown={!peer.best_addr}>{peer.best_addr ?? '经 DERP 中继'}</dd></div>
          <div><dt>有效 DERP</dt><dd class="mono">{(peer.effective_derp ?? peer.home_derp) ? `DERP #${peer.effective_derp ?? peer.home_derp}` : '—'}</dd></div>
        </dl>
        <dl class="peer-facts">
          <div><dt><Clock3 size={13} />最近握手</dt><dd>{age(peer.last_handshake_age_ms)}</dd></div>
          <div><dt><Clock3 size={13} />直连延迟</dt><dd>{latencyLabel(peer.best_addr_latency_ms)}</dd></div>
          <div><dt><ShieldCheck size={13} />直连认证</dt><dd>{peer.trusted_direct ? '是' : '否'}</dd></div>
        </dl>
      </section>
    {/each}
  {/if}
{/if}
<details class="raw-data"><summary><ChevronRight size={14} />公开协议数据</summary><div class="schema">{snapshot.schema_id} · v{snapshot.schema_version}</div><pre>{JSON.stringify(snapshot.details, null, 2)}</pre></details>
<style>
  .peer { border:1px solid var(--border); border-radius:10px; padding:18px; margin-bottom:14px; min-width:0; }
  .peer-heading { display:flex; align-items:center; gap:9px; margin-bottom:18px; min-width:0; }
  .peer-icon { display:flex; color:var(--muted-foreground); padding:7px; background:var(--muted); border-radius:8px; }
  h4 { font-size:14px; font-weight:600; overflow-wrap:anywhere; min-width:0; }
  .health { margin-left:auto; font-size:11px; color:var(--muted-foreground); white-space:nowrap; }
  dl { margin:0; } dt { display:flex; align-items:center; gap:5px; font-size:11px; color:var(--muted-foreground); margin-bottom:7px; }
  dd { margin:0; font-size:13px; overflow-wrap:anywhere; min-width:0; }
  .peer-fields { display:grid; grid-template-columns:repeat(2,minmax(0,1fr)); gap:18px 24px; }
  .key-field,.networks { grid-column:1/-1; }
  .mono { font-family:var(--font-mono,ui-monospace,monospace); font-size:12px; }
  .key { padding:10px 12px; background:var(--muted); border-radius:6px; line-height:1.6; user-select:all; }
  .unknown { color:var(--muted-foreground); }
  .networks dd { display:flex; flex-wrap:wrap; gap:6px; }
  .network { padding:4px 8px; border:1px solid var(--border); border-radius:5px; max-width:100%; overflow-wrap:anywhere; }
  .peer-facts { display:grid; grid-template-columns:repeat(3,minmax(0,1fr)); gap:12px; border-top:1px solid var(--border); padding-top:16px; margin-top:18px; }
  .peer-facts dd { font-variant-numeric:tabular-nums; }
  summary { display:flex; align-items:center; gap:6px; list-style:none; cursor:pointer; font-size:12px; color:var(--muted-foreground); padding:4px 0; }
  summary::-webkit-details-marker { display:none; } .raw-data[open] :global(summary svg) { transform:rotate(90deg); }
  .schema { color:var(--muted-foreground); font-size:11px; overflow-wrap:anywhere; margin-top:10px; }
  .ts-error { display:flex; align-items:flex-start; gap:7px; padding:8px 10px; margin-bottom:14px; border-radius:8px; background:color-mix(in srgb,var(--destructive) 10%,transparent); color:var(--destructive); font-size:12px; line-height:1.5; }
  pre { max-height:280px; overflow:auto; font-size:11px; background:var(--muted); border-radius:8px; padding:12px; margin-top:8px; }
  @media(max-width:480px) { .peer { padding:14px; } .peer-fields { grid-template-columns:minmax(0,1fr); gap:14px; } .peer-facts { gap:8px; } .peer-facts dt { font-size:10px; } .peer-facts dt :global(svg) { display:none; } }
</style>
