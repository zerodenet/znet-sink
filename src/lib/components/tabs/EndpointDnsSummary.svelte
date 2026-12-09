<script lang="ts">
  import { onMount } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import { getAppConfig, getAppErrorMessage } from '$lib/services/core';
  import { extractEndpointDnsInjections, type EndpointDnsProjectionSummary } from '$lib/services/dns-config';
  import { store } from '$lib/services/store.svelte';

  let rows = $state<EndpointDnsProjectionSummary[]>([]);
  let error = $state<string | null>(null);
  let loading = $state(false);
  let alive = false;
  async function refresh() {
    if (loading) return;
    loading = true;
    error = null;
    try {
      const app = await getAppConfig();
      if (alive) rows = extractEndpointDnsInjections(app.userEndpoints ?? []);
    } catch (cause) {
      if (alive) { rows = []; error = getAppErrorMessage(cause, '端点 DNS 声明读取失败'); }
    } finally { if (alive) loading = false; }
  }
  onMount(() => { alive = true; void refresh(); return () => { alive = false; }; });
</script>

{#if rows.length || error}
  <section aria-label="端点 DNS 声明" class="endpoint-dns">
    <div class="heading">
      <strong>端点 DNS</strong>
      <span>客户端声明</span>
      <Button variant="outline" size="sm" onclick={() => store.openSettings('dns', { dnsScope: 'proxy' })}>DNS 设置与分流</Button>
    </div>
    {#if error}
      <div role="alert">{error} <Button variant="ghost" size="sm" disabled={loading} onclick={() => void refresh()}>重试</Button></div>
    {:else}
      {#each rows as row (row.endpointTag)}
        <div class="dns-row">
          <strong>{row.endpointTag}</strong>
          <code>{row.servers.map(ip => `UDP ${ip}:53`).join('、')}</code>
          <span>{!row.active ? '声明未启用或仅入站' : row.useAsDefault ? '声明为默认 DNS' : '非默认 · 需 DNS 分流规则'}</span>
        </div>
      {/each}
    {/if}
  </section>
{/if}

<style>
  .endpoint-dns { padding: 0 0 12px; font-size: 12px; }
  .heading, .dns-row { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; }
  .heading { margin-bottom: 8px; }
  .heading :global(button) { margin-left: auto; }
  .heading > span, .dns-row > span { color: var(--muted-foreground); }
  .dns-row { padding: 6px 0; }
  code { overflow-wrap: anywhere; }
</style>
