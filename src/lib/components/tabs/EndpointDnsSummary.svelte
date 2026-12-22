<script lang="ts">
  import { onMount } from 'svelte';
  import { Globe, ArrowUpRight, AlertTriangle } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Dialog from '$lib/components/ui/dialog';
  import { inspectEndpointPolicies } from '$lib/features/endpoints/client';
  import type { EndpointPolicySummary } from '$lib/features/endpoints/library';
  import { getAppConfig, getAppErrorMessage } from '$lib/services/core';
  import { extractEndpointDnsInjections } from '$lib/services/dns-config';
  import { store } from '$lib/services/store.svelte';

  let {
    onSummaries,
  }: {
    onSummaries?: (summaries: EndpointPolicySummary[]) => void;
  } = $props();

  let rows = $state<EndpointPolicySummary[]>([]);
  let error = $state<string | null>(null);
  let loading = $state(false);
  let open = $state(false);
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
          captureMode: 'translate' as const,
          dnsServers: item.servers,
          dnsDomains: [],
          searchDomains: item.searchDomains,
          useAsDefault: item.useAsDefault,
          capabilities: { captureCidrs: true, dnsDomains: true },
        }));
      }
      if (alive) {
        rows = summaries ?? [];
        onSummaries?.(rows);
      }
    } catch (cause) {
      if (alive) {
        rows = [];
        onSummaries?.([]);
        error = getAppErrorMessage(cause, '端点策略声明读取失败');
      }
    } finally {
      if (alive) loading = false;
    }
  }

  function jump(action: () => void) {
    open = false;
    action();
  }

  onMount(() => {
    alive = true;
    void refresh();
    return () => {
      alive = false;
    };
  });
</script>

{#if rows.length > 0 || error}
  <Button
    variant="ghost"
    size="sm"
    class="policy-trigger"
    aria-label="端点策略与 DNS"
    title={error ? `端点策略声明读取失败：${error}` : `查看 ${rows.length} 个端点的路由接管与 DNS 声明`}
    onclick={() => (open = true)}
  >
    {#if error}
      <AlertTriangle size={14} class="text-destructive" aria-hidden="true" />
    {:else}
      <Globe size={14} aria-hidden="true" />
    {/if}
    <span>策略与 DNS</span>
    {#if rows.length > 0}
      <span class="trigger-count">{rows.length}</span>
    {/if}
  </Button>
{/if}

<Dialog.Root bind:open>
  <Dialog.Content class="sm:max-w-[600px]">
    <Dialog.Header>
      <Dialog.Title>端点策略与 DNS 声明</Dialog.Title>
      <Dialog.Description>客户端本地声明的接管网段与专属 DNS 映射；单项策略也可直接在对应端点详情中查看。</Dialog.Description>
    </Dialog.Header>
    <Dialog.Body>
      <section aria-label="端点 DNS 声明" class="policy-dialog-body">
        {#if error}
          <div class="bar-error" role="alert">
            <span>{error}</span>
            <Button variant="outline" size="xs" disabled={loading} onclick={() => void refresh()}>重试</Button>
          </div>
        {:else if rows.length > 0}
          <div class="policy-rows">
            {#each rows as row (row.tag)}
              <article class="policy-row" class:inactive={!row.active}>
                <div class="row-head">
                  <strong class="row-tag">{row.tag}</strong>
                  <span class="row-note">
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
                <div class="row-chips">
                  {#if row.captureCidrs.length > 0}
                    <code class="pill-addr">接管 {row.captureCidrs.join('、')}</code>
                  {/if}
                  {#if row.dnsServers.length > 0}
                    <code class="pill-addr">{row.dnsServers.map((ip) => `UDP ${ip}:53`).join('、')}</code>
                  {/if}
                  {#if row.dnsDomains.length > 0}
                    <code class="pill-addr">分流 {row.dnsDomains.join('、')}</code>
                  {/if}
                </div>
              </article>
            {/each}
          </div>
        {:else}
          <p class="empty-note">当前没有声明接管策略或专属 DNS 的端点。</p>
        {/if}
      </section>
    </Dialog.Body>
    <Dialog.Footer>
      <div class="dialog-actions">
        <Button variant="ghost" size="sm" onclick={() => jump(() => store.openTab('rules'))}>路由</Button>
        <Button variant="ghost" size="sm" onclick={() => jump(() => store.openSettings('network'))}>绕过</Button>
        <Button variant="outline" size="sm" onclick={() => jump(() => store.openSettings('dns', { dnsScope: 'proxy' }))}>
          <span>DNS 设置与分流</span>
          <ArrowUpRight size={13} aria-hidden="true" />
        </Button>
      </div>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  :global(.policy-trigger) {
    gap: 5px;
    color: var(--muted-foreground);
  }
  .trigger-count {
    font-size: 11px;
    line-height: 1;
    padding: 2px 5px;
    border-radius: 999px;
    background: var(--muted);
    color: var(--foreground);
    font-variant-numeric: tabular-nums;
  }
  .policy-dialog-body {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .policy-rows {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .policy-row {
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 10px 12px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .policy-row.inactive {
    opacity: 0.72;
  }
  .row-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
  }
  .row-tag {
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
  }
  .row-note {
    font-size: 11.5px;
    color: var(--muted-foreground);
  }
  .row-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .pill-addr {
    font-family: var(--font-mono, ui-monospace, monospace);
    font-size: 11.5px;
    padding: 2px 7px;
    border-radius: 5px;
    background: var(--muted);
    color: var(--foreground);
    overflow-wrap: anywhere;
  }
  .bar-error {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    color: var(--destructive);
    font-size: 12.5px;
  }
  .empty-note {
    margin: 0;
    font-size: 12.5px;
    color: var(--muted-foreground);
  }
  .dialog-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    width: 100%;
    justify-content: flex-end;
  }
</style>
