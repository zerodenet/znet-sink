<script lang="ts">
  import { onMount } from 'svelte';
  import { Globe, ArrowUpRight } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { inspectEndpointPolicies } from '$lib/features/endpoints/client';
  import type { EndpointPolicySummary } from '$lib/features/endpoints/library';
  import { getAppConfig, getAppErrorMessage } from '$lib/services/core';
  import { extractEndpointDnsInjections } from '$lib/services/dns-config';
  import { store } from '$lib/services/store.svelte';

  let rows = $state<EndpointPolicySummary[]>([]);
  let error = $state<string | null>(null);
  let loading = $state(false);
  let alive = false;
  export async function refresh() {
    if (loading) return;
    loading = true;
    error = null;
    try {
      let summaries: EndpointPolicySummary[] | null = null;
      try {
        const report = await inspectEndpointPolicies();
        summaries = report.endpoints.filter(
          (item) =>
            item.captureCidrs.length > 0 ||
            item.dnsServers.length > 0 ||
            item.dnsDomains.length > 0,
        );
      } catch {
        const app = await getAppConfig();
        summaries = extractEndpointDnsInjections(app.userEndpoints ?? []).map((item) => ({
          tag: item.endpointTag,
          protocol: 'wireguard',
          configuredEnabled: item.active,
          effectiveEnabled: item.active,
          inbound: false,
          outbound: item.active,
          active: item.active,
          inactiveReason: item.active ? null : '声明未启用或仅入站',
          captureCidrs: [],
          dnsServers: item.servers,
          dnsDomains: [],
          searchDomains: item.searchDomains,
          useAsDefault: item.useAsDefault,
          capabilities: { captureCidrs: true, dnsDomains: true },
        }));
      }
      if (alive) rows = summaries ?? [];
    } catch (cause) {
      if (alive) { rows = []; error = getAppErrorMessage(cause, '端点策略声明读取失败'); }
    } finally { if (alive) loading = false; }
  }
  onMount(() => { alive = true; void refresh(); return () => { alive = false; }; });
</script>

{#if rows.length || error}
  <section aria-label="端点 DNS 声明" class="endpoint-dns-bar">
    <div class="bar-label">
      <Globe size={14} aria-hidden="true" />
      <span class="bar-title">端点策略与 DNS</span>
      <span class="bar-scope">客户端声明</span>
    </div>
    <div class="bar-content">
      {#if error}
        <div class="bar-error" role="alert">
          <span>{error}</span>
          <Button variant="ghost" size="xs" disabled={loading} onclick={() => void refresh()}>重试</Button>
        </div>
      {:else}
        <div class="dns-items">
          {#each rows as row (row.tag)}
            <div class="dns-pill" class:inactive={!row.active}>
              <strong class="pill-tag">{row.tag}</strong>
              {#if row.captureCidrs.length > 0}
                <code class="pill-addr">接管 {row.captureCidrs.join('、')}</code>
              {/if}
              {#if row.dnsServers.length > 0}
                <code class="pill-addr">{row.dnsServers.map(ip => `UDP ${ip}:53`).join('、')}</code>
              {/if}
              {#if row.dnsDomains.length > 0}
                <code class="pill-addr">分流 {row.dnsDomains.join('、')}</code>
              {/if}
              <span class="pill-note">
                {#if !row.active}
                  {row.inactiveReason ?? '声明未启用或仅入站'}
                {:else if row.useAsDefault}
                  声明为默认 DNS
                {:else if row.dnsDomains.length > 0}
                  已联动域名分流
                {:else if row.dnsServers.length > 0}
                  非默认 · 需 DNS 分流规则
                {:else}
                  已联动路由与绕过扣除
                {/if}
              </span>
            </div>
          {/each}
        </div>
      {/if}
    </div>
    <div class="bar-action">
      <Button variant="ghost" size="xs" onclick={() => store.openTab('rules')}>路由</Button>
      <Button variant="ghost" size="xs" onclick={() => store.openSettings('network')}>绕过</Button>
      <Button variant="outline" size="xs" onclick={() => store.openSettings('dns', { dnsScope: 'proxy' })}>
        <span>DNS 设置与分流</span>
        <ArrowUpRight size={13} aria-hidden="true" />
      </Button>
    </div>
  </section>
{/if}

<style>
  .endpoint-dns-bar {
    flex: none;
    display: flex;
    align-items: center;
    gap: 10px;
    margin-bottom: 8px;
    padding: 8px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--card);
    font-size: 12px;
    min-width: 0;
  }
  .bar-label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
    color: var(--muted-foreground);
  }
  .bar-title {
    font-weight: 600;
    color: var(--foreground);
    white-space: nowrap;
  }
  .bar-scope {
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 999px;
    background: var(--muted);
    color: var(--muted-foreground);
    white-space: nowrap;
  }
  .bar-content {
    flex: 1;
    min-width: 0;
  }
  .dns-items {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px 12px;
  }
  .dns-pill {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    min-width: 0;
    line-height: 1.4;
  }
  .dns-pill.inactive {
    opacity: 0.72;
  }
  .pill-tag {
    font-weight: 600;
    color: var(--foreground);
  }
  .pill-addr {
    font-family: var(--font-mono);
    font-size: 11.5px;
    padding: 1px 6px;
    border-radius: 5px;
    background: var(--muted);
    color: var(--foreground);
    overflow-wrap: anywhere;
  }
  .pill-note {
    font-size: 11.5px;
    color: var(--muted-foreground);
  }
  .bar-error {
    display: flex;
    align-items: center;
    gap: 8px;
    color: var(--destructive);
  }
  .bar-action {
    flex-shrink: 0;
    margin-left: auto;
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }
  @media (max-width: 720px) {
    .endpoint-dns-bar {
      flex-wrap: wrap;
      align-items: flex-start;
    }
    .bar-content {
      flex-basis: 100%;
      order: 3;
    }
  }
</style>
