<script lang="ts">
  import { ArrowUpRight, Globe, Pencil, Route, Shield } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import type { EndpointPolicySummary } from '$lib/features/endpoints/library';
  import { store } from '$lib/services/store.svelte';

  let {
    endpointTag,
    policySummary = null,
    onEditLocal,
    onClose,
  }: {
    endpointTag: string;
    policySummary?: EndpointPolicySummary | null;
    onEditLocal?: () => void;
    onClose?: () => void;
  } = $props();

  function navigate(action: () => void) {
    onClose?.();
    action();
  }
</script>

<section class="policy-view" aria-label={`端点 ${endpointTag} 策略与 DNS`}>
  {#if policySummary}
    <div class="status-line">
      <span class="state" class:active={policySummary.active}>
        <i></i>{policySummary.active ? '策略已联动生效' : (policySummary.inactiveReason ?? '当前未生效')}
      </span>
      <span class="scope-badge">客户端声明</span>
    </div>

    <div class="policy-blocks">
      <section class="policy-block" aria-label="接管网段与路由">
        <div class="block-head">
          <span class="block-title"><Route size={13} aria-hidden="true" />接管网段（路由与绕过扣除）</span>
          <div class="block-links">
            <Button variant="ghost" size="xs" onclick={() => navigate(() => store.openTab('rules'))}>
              <span>路由</span>
              <ArrowUpRight size={12} aria-hidden="true" />
            </Button>
            <Button variant="ghost" size="xs" onclick={() => navigate(() => store.openSettings('network'))}>
              <span>绕过</span>
              <ArrowUpRight size={12} aria-hidden="true" />
            </Button>
          </div>
        </div>
        {#if policySummary.captureCidrs.length > 0}
          <div class="chip-list">
            {#each policySummary.captureCidrs as cidr (cidr)}
              <code class="policy-chip">{cidr}</code>
            {/each}
          </div>
          <p class="block-note">以上网段自动生成指向此端点的路由，并从全局 TUN/系统代理绕过列表中扣除。</p>
          <p class="block-note">
             {policySummary.captureMode === 'preserve_source'
               ? '转发方式：保留原始源地址（仅双向端点；需对端授权该源地址并配置回程路由）。'
               : '转发方式：自动转换为隧道地址（兼容只授权隧道地址的对端）。'}
          </p>
        {:else}
          <p class="block-empty">未声明接管网段，仅按普通路由规则命中此端点。</p>
        {/if}
      </section>

      <section class="policy-block" aria-label="端点 DNS 与域名分流">
        <div class="block-head">
          <span class="block-title"><Globe size={13} aria-hidden="true" />专属 DNS 与域名分流</span>
          <div class="block-links">
            <Button
              variant="ghost"
              size="xs"
              onclick={() => navigate(() => store.openSettings('dns', { dnsScope: 'proxy' }))}
            >
              <span>DNS 设置与分流</span>
              <ArrowUpRight size={12} aria-hidden="true" />
            </Button>
          </div>
        </div>
        {#if policySummary.dnsServers.length > 0}
          <dl class="detail-list">
            <div>
              <dt>DNS 服务器</dt>
              <dd class="chip-list">
                {#each policySummary.dnsServers as ip (ip)}
                  <code class="policy-chip">UDP {ip}:53</code>
                {/each}
                <span class="inline-note">
                  {policySummary.useAsDefault
                    ? '声明为默认 DNS'
                    : policySummary.dnsDomains.length > 0
                      ? '按下方域名分流'
                      : '非默认 · 需 DNS 分流规则'}
                </span>
              </dd>
            </div>
            {#if policySummary.dnsDomains.length > 0}
              <div>
                <dt>分流域名后缀</dt>
                <dd class="chip-list">
                  {#each policySummary.dnsDomains as domain (domain)}
                    <code class="policy-chip">{domain}</code>
                  {/each}
                </dd>
              </div>
            {/if}
            {#if policySummary.searchDomains.length > 0}
              <div>
                <dt>搜索域</dt>
                <dd class="chip-list">
                  {#each policySummary.searchDomains as domain (domain)}
                    <code class="policy-chip">{domain}</code>
                  {/each}
                </dd>
              </div>
            {/if}
          </dl>
        {:else}
          <p class="block-empty">未声明端点专属 DNS 服务器。</p>
        {/if}
      </section>
    </div>

    {#if onEditLocal}
      <div class="edit-row">
        <Button variant="outline" size="sm" onclick={() => navigate(onEditLocal)}>
          <Pencil size={13} aria-hidden="true" />
          <span>编辑端点策略与 DNS</span>
        </Button>
      </div>
    {/if}
  {:else}
    <div class="empty-state">
      <Shield size={18} aria-hidden="true" />
      <p>此端点尚未声明接管网段、路由联动或专属 DNS。</p>
      <div class="empty-actions">
        {#if onEditLocal}
          <Button variant="outline" size="sm" onclick={() => navigate(onEditLocal)}>
            <Pencil size={13} aria-hidden="true" />
            <span>编辑端点策略</span>
          </Button>
        {/if}
        <Button
          variant="ghost"
          size="sm"
          onclick={() => navigate(() => store.openSettings('dns', { dnsScope: 'proxy' }))}
        >
          <span>前往 DNS 设置</span>
          <ArrowUpRight size={13} aria-hidden="true" />
        </Button>
      </div>
    </div>
  {/if}
</section>

<style>
  .policy-view { display: flex; flex-direction: column; gap: 14px; }
  .status-line { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .state { display: inline-flex; align-items: center; gap: 7px; font-size: 13px; font-weight: 600; color: var(--muted-foreground); }
  .state i { width: 7px; height: 7px; border-radius: 50%; background: var(--muted-foreground); }
  .state.active { color: var(--foreground); }
  .state.active i { background: var(--success, #16a34a); }
  .scope-badge { font-size: 11px; padding: 2px 8px; border-radius: 999px; background: var(--muted); color: var(--muted-foreground); }
  .policy-blocks { display: flex; flex-direction: column; gap: 12px; }
  .policy-block { border: 1px solid var(--border); border-radius: 10px; padding: 12px 14px; display: flex; flex-direction: column; gap: 10px; }
  .block-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; flex-wrap: wrap; }
  .block-title { display: inline-flex; align-items: center; gap: 6px; font-size: 12px; font-weight: 600; color: var(--foreground); }
  .block-links { display: inline-flex; align-items: center; gap: 4px; }
  .chip-list { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
  .policy-chip { font-family: var(--font-mono, ui-monospace, monospace); font-size: 11.5px; padding: 2px 7px; border-radius: 5px; background: var(--muted); color: var(--foreground); overflow-wrap: anywhere; }
  .block-note, .block-empty, .inline-note { margin: 0; font-size: 12px; color: var(--muted-foreground); line-height: 1.5; }
  .detail-list { margin: 0; display: flex; flex-direction: column; gap: 10px; }
  .detail-list dt { font-size: 11px; color: var(--muted-foreground); margin-bottom: 5px; }
  .detail-list dd { margin: 0; }
  .edit-row { display: flex; justify-content: flex-end; }
  .empty-state { border: 1px dashed var(--border); border-radius: 10px; padding: 28px 16px; display: flex; flex-direction: column; align-items: center; gap: 10px; text-align: center; color: var(--muted-foreground); }
  .empty-state p { margin: 0; font-size: 12.5px; }
  .empty-actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; justify-content: center; }
</style>
