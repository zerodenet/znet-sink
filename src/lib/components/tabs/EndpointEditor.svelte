<script lang="ts">
  import { onMount } from 'svelte';
  import * as Dialog from '$lib/components/ui/dialog';
  import { Button } from '$lib/components/ui/button';
  import { Choice } from '$lib/components/ui/choice';
  import { Input } from '$lib/components/ui/input';
  import { Switch } from '$lib/components/ui/switch';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { loadUserEndpoints, saveUserEndpoints } from '$lib/features/endpoints/client';
  import {
    cleanUserEndpointForSave,
    parseCommaList,
    type UserEndpoint,
    type UserEndpointLibrary,
    type WireGuardProtocol,
  } from '$lib/features/endpoints/library';
  import { Textarea } from '$lib/components/ui/textarea';
  import { endpointForms } from './endpoint-forms';
  import { inspectEndpointImpact } from '$lib/services/config';
  import { getAppErrorMessage } from '$lib/services/core';
  import type { NetworkEndpoint } from '$lib/features/endpoints/types';
  import type { EndpointImpactReport } from '$lib/types/domain';
  import type { GuiZeroCapabilities } from '$lib/types/gui-api';

  let {
    onSaved,
    onChange,
    disabled = false,
    busy = $bindable(false),
    runtimeEndpoints = [],
    catalogCapabilities = null,
  }: {
    onSaved?: () => void;
    onChange?: (rows: UserEndpoint[]) => void;
    disabled?: boolean;
    busy?: boolean;
    runtimeEndpoints?: NetworkEndpoint[];
    catalogCapabilities?: GuiZeroCapabilities | null;
  } = $props();

  let library = $state<UserEndpointLibrary | null>(null);
  let draft = $state<UserEndpoint | null>(null);
  let captureCidrsText = $state('');
  let preserveSource = $state(false);
  let dnsServersText = $state('');
  let dnsDomainsText = $state('');
  let searchDomainsText = $state('');
  let dnsUseAsDefault = $state(false);
  let originalTag = $state<string | null>(null);
  let editorOpen = $state(false);
  let deleteOpen = $state(false);
  let deletingTag = $state<string | null>(null);
  let deleteImpact = $state<EndpointImpactReport | null>(null);
  let error = $state('');
  let alive = true;

  const protocolOptions = $derived.by(() => {
    const fromHost = library?.protocols ?? [];
    if (fromHost.length > 0) {
      return fromHost.filter((item) => Boolean(endpointForms[item.type]));
    }
    return Object.entries(endpointForms).map(([type, form]) => ({ type, label: form.label }));
  });

  const activeAdapter = $derived(draft ? endpointForms[draft.protocol.type] : undefined);
  const captureBidirectional = $derived(
    Boolean(draft?.directions.inbound && draft?.directions.outbound),
  );
  const activeRuntimeEndpoint = $derived.by(() => {
    const targetTag = originalTag ?? draft?.tag?.trim();
    if (!targetTag) return null;
    return runtimeEndpoints.find((item) => item.tag === targetTag) ?? null;
  });
  const kernelCatalogUnsupported = $derived(
    catalogCapabilities !== null &&
      catalogCapabilities.available &&
      !catalogCapabilities.features.includes('network_endpoint_catalog_v1'),
  );

  export async function refresh() {
    busy = true;
    error = '';
    try {
      const next = await loadUserEndpoints();
      if (alive) {
        library = next;
        onChange?.(next.endpoints);
      }
    } catch (cause) {
      if (alive) {
        error = getAppErrorMessage(cause, '读取本地端点库失败');
      }
    } finally {
      if (alive) busy = false;
    }
  }

  onMount(() => {
    alive = true;
    void refresh();
    return () => {
      alive = false;
    };
  });

  function syncPolicyInputsFromDraft(next: UserEndpoint | null) {
    captureCidrsText = (next?.policy?.capture_cidrs ?? []).join('\n');
    preserveSource = next?.policy?.capture_mode === 'preserve_source';
    dnsServersText = (next?.dns?.servers ?? []).join(', ');
    dnsDomainsText = (next?.policy?.dns_domains ?? []).join('\n');
    searchDomainsText = (next?.dns?.search_domains ?? []).join(', ');
    dnsUseAsDefault = Boolean(next?.dns?.use_as_default);
  }

  function applyPolicyInputsToDraft(target: UserEndpoint) {
    const captureCidrs = parseCommaList(captureCidrsText);
    const dnsDomains = parseCommaList(dnsDomainsText);
    const dnsServers = parseCommaList(dnsServersText);
    const searchDomains = parseCommaList(searchDomainsText);

    if (dnsServers.length > 0) {
      target.dns = {
        servers: dnsServers,
        ...(searchDomains.length > 0 ? { search_domains: searchDomains } : {}),
        use_as_default: dnsUseAsDefault,
      };
    } else {
      delete target.dns;
    }

    if (captureCidrs.length > 0 || dnsDomains.length > 0) {
      target.policy = {
        ...(captureCidrs.length > 0 ? { capture_cidrs: captureCidrs } : {}),
        ...(dnsDomains.length > 0 ? { dns_domains: dnsDomains } : {}),
        ...(captureCidrs.length > 0 && preserveSource && target.directions.inbound && target.directions.outbound
          ? { capture_mode: 'preserve_source' as const }
          : {}),
      };
    } else {
      delete target.policy;
    }
  }

  function switchProtocol(nextType: string) {
    if (!draft || originalTag !== null || !endpointForms[nextType] || draft.protocol.type === nextType) return;
    const next = endpointForms[nextType].create();
    next.tag = draft.tag;
    next.enabled = draft.enabled;
    draft = next;
    error = '';
  }

  export async function edit(tag: string | null = null, preferredProtocol?: string) {
    if (busy || disabled) return;
    originalTag = tag;
    error = '';
    editorOpen = true;
    draft = null;
    syncPolicyInputsFromDraft(null);
    await refresh();
    if (!alive || !library) return;
    if (tag === null) {
      const proto = preferredProtocol && endpointForms[preferredProtocol]
        ? preferredProtocol
        : protocolOptions[0]?.type ?? 'wireguard';
      draft = endpointForms[proto].create();
    } else {
      const existing = library.endpoints.find((item) => item.tag === tag);
      if (!existing) {
        error = '未找到该本地端点，可能已被删除';
        return;
      }
      draft = JSON.parse(JSON.stringify(existing)) as UserEndpoint;
    }
    syncPolicyInputsFromDraft(draft);
  }

  export async function remove(tag: string) {
    if (busy || disabled) return;
    deletingTag = tag;
    deleteImpact = null;
    error = '';
    deleteOpen = true;
    await refresh();
    try {
      deleteImpact = await inspectEndpointImpact(tag);
    } catch {
      deleteImpact = null;
    }
  }

  async function submitSave(event: SubmitEvent) {
    event.preventDefault();
    if (!draft || !library || busy) return;
    applyPolicyInputsToDraft(draft);
    const cleaned = cleanUserEndpointForSave(draft);
    if (!cleaned.tag) {
      error = '请填写端点名称';
      return;
    }
    if (!cleaned.directions.inbound && !cleaned.directions.outbound) {
      error = '请至少启用一个方向（入站或出站）';
      return;
    }
    if (cleaned.protocol.type === 'wireguard') {
      const wgProtocol = cleaned.protocol as WireGuardProtocol;
      const missingIndex = wgProtocol.peers.findIndex((peer) => peer.allowed_ips.length === 0);
      if (missingIndex >= 0) {
        error = `Peer #${missingIndex + 1} 缺少允许网段（AllowedIPs），请明确填写后再保存`;
        return;
      }
    }
    busy = true;
    error = '';
    try {
      const nextList = library.endpoints.filter((item) => item.tag !== (originalTag ?? cleaned.tag));
      if (nextList.some((item) => item.tag === cleaned.tag)) {
        error = `端点「${cleaned.tag}」已存在，请使用其他名称`;
        busy = false;
        return;
      }
      nextList.push(cleaned);
      const saved = await saveUserEndpoints(library.revision, nextList);
      if (!alive) return;
      library = saved;
      onChange?.(saved.endpoints);
      editorOpen = false;
      draft = null;
      onSaved?.();
    } catch (cause) {
      if (alive) {
        error = getAppErrorMessage(cause, '保存本地端点失败');
      }
    } finally {
      if (alive) busy = false;
    }
  }

  async function confirmDelete() {
    if (!deletingTag || !library || busy) return;
    busy = true;
    error = '';
    try {
      const nextList = library.endpoints.filter((item) => item.tag !== deletingTag);
      const saved = await saveUserEndpoints(library.revision, nextList);
      if (!alive) return;
      library = saved;
      onChange?.(saved.endpoints);
      deleteOpen = false;
      deletingTag = null;
      deleteImpact = null;
      onSaved?.();
    } catch (cause) {
      if (alive) {
        error = getAppErrorMessage(cause, '删除本地端点失败');
      }
    } finally {
      if (alive) busy = false;
    }
  }
</script>

<Dialog.Root bind:open={editorOpen}>
  <Dialog.Content class="sm:max-w-[560px]">
    <Dialog.Header>
      <Dialog.Title>{originalTag ? `编辑本地端点 · ${originalTag}` : '创建本地端点'}</Dialog.Title>
      <Dialog.Description>
        本地端点保存在应用配置中，自动合并到当前及后续切换的代理配置，不修改原订阅内容。
      </Dialog.Description>
    </Dialog.Header>
    {#if draft}
      <form class="endpoint-form" onsubmit={submitSave}>
        <Dialog.Body class="endpoint-editor-body">
          {#if error}
            <div class="editor-error" role="alert">{error}</div>
          {/if}
          {#if kernelCatalogUnsupported}
            <div class="editor-notice" role="status">
              当前运行内核未声明端点目录能力，本地端点可保存但需升级兼容内核后才会接入运行态。
            </div>
          {/if}

          {#if originalTag === null && protocolOptions.length > 1}
            <div class="field">
              <span>端点协议</span>
              <SegmentedControl.Root
                value={draft.protocol.type}
                onValueChange={switchProtocol}
                aria-label="选择端点协议"
              >
                {#each protocolOptions as option (option.type)}
                  <SegmentedControl.Item value={option.type}>{option.label}</SegmentedControl.Item>
                {/each}
              </SegmentedControl.Root>
            </div>
          {/if}

          <div class="base-grid">
            <label class="field">
              <span>端点名称（Tag） <span class="req" aria-hidden="true">*</span></span>
              <Input
                required
                bind:value={draft.tag}
                disabled={busy}
                spellcheck={false}
                placeholder={draft.protocol.type === 'tailscale' ? '例如 ts-office' : '例如 wg-home'}
                class="font-mono"
              />
            </label>
            <div class="enabled-box">
              <span>启用端点</span>
              <Switch
                checked={draft.enabled}
                onCheckedChange={(checked) => {
                  if (draft) draft.enabled = checked;
                }}
                disabled={busy}
                aria-label="启用此本地端点"
              />
            </div>
          </div>

          <div class="direction-row">
            <span class="dir-caption">允许方向</span>
            <label class="dir-check">
              <Choice bind:checked={draft.directions.inbound} disabled={busy || (draft.directions.inbound && !draft.directions.outbound)} />
              <span>允许入站</span>
            </label>
            <label class="dir-check">
              <Choice bind:checked={draft.directions.outbound} disabled={busy || (draft.directions.outbound && !draft.directions.inbound)} />
              <span>允许出站</span>
            </label>
          </div>

          {#if !draft.directions.inbound && !draft.directions.outbound}
            <p class="direction-note" role="status">此端点尚未选择方向，请勾选入站或出站后保存。</p>
          {/if}

          {#if activeAdapter}
            {@const FormComponent = activeAdapter.component}
            <FormComponent
              bind:endpoint={draft}
              disabled={busy}
              {originalTag}
              runtimeEndpoint={activeRuntimeEndpoint}
              onImported={(imported) => syncPolicyInputsFromDraft(imported)}
              prepareForExport={() => {
                const clone = JSON.parse(JSON.stringify(draft)) as UserEndpoint;
                applyPolicyInputsToDraft(clone);
                return clone;
              }}
            />
          {:else}
            <p class="unsupported">当前客户端暂不支持编辑协议「{draft.protocol.type}」。</p>
          {/if}

          <section class="policy-section" aria-label="路由、DNS 与接管策略">
            <div class="policy-head">
              <strong>路由、DNS 与接管策略</strong>
              <span>随端点启停与出站状态自动联动；停用或仅入站时自动撤销派生规则，不修改原订阅。</span>
            </div>

            <div class="field">
              <div class="flex items-center justify-between gap-2">
                <label for="endpoint-capture-cidrs">接管网段（IP / CIDR，每行或逗号分隔）</label>
                {#if draft.protocol.type === 'tailscale'}
                  <Button
                    type="button"
                    variant="ghost"
                    size="xs"
                    disabled={busy}
                    onclick={() => {
                      const existing = parseCommaList(captureCidrsText);
                      for (const cidr of ['100.64.0.0/10', 'fd7a:115c:a1e0::/48']) {
                        if (!existing.includes(cidr)) existing.push(cidr);
                      }
                      captureCidrsText = existing.join('\n');
                    }}
                  >
                    填入 Tailnet 网段
                  </Button>
                {/if}
              </div>
              <Textarea
                id="endpoint-capture-cidrs"
                bind:value={captureCidrsText}
                disabled={busy}
                rows={2}
                spellcheck={false}
                placeholder="例如 192.168.1.0/24"
                class="font-mono"
              />
              <small class="field-hint">
                启用出站时自动生成指向此端点的优先路由，并从全局局域网绕过范围中精确扣除。
              </small>
            </div>

            <div class="field">
              <div class="enabled-box">
                <span>保留原始源地址（高级，仅双向端点）</span>
                <Switch
                  checked={preserveSource && captureBidirectional}
                  onCheckedChange={(checked) => { preserveSource = checked; }}
                  disabled={busy || !captureBidirectional}
                  aria-label="保留 TUN 原始源地址"
                />
              </div>
              <small class="field-hint">
                默认关闭：自动把 TUN 源地址转换为隧道地址，兼容只允许隧道地址访问的对端。开启后保留原地址，需要同时启用入站与出站，且对端允许该源地址并配置回程路由，否则访问可能超时。
              </small>
            </div>

            <div class="policy-dns-grid">
              <label class="field">
                <span>端点 DNS 服务器 IP（逗号或换行分隔）</span>
                <Input
                  bind:value={dnsServersText}
                  disabled={busy}
                  spellcheck={false}
                  placeholder="例如 192.168.1.180"
                  class="font-mono"
                />
              </label>
              <div class="enabled-box">
                <span>设为默认 DNS</span>
                <Switch
                  checked={dnsUseAsDefault}
                  onCheckedChange={(checked) => { dnsUseAsDefault = checked; }}
                  disabled={busy || parseCommaList(dnsServersText).length === 0}
                  aria-label="将该端点 DNS 设为默认服务器"
                />
              </div>
            </div>

            <label class="field">
              <span>DNS 分流域名（后缀，每行或逗号分隔）</span>
              <Textarea
                bind:value={dnsDomainsText}
                disabled={busy}
                rows={2}
                spellcheck={false}
                placeholder="例如 corp.example.com"
                class="font-mono"
              />
              <small class="field-hint">
                命中域名及其子域名将优先经该端点 DNS 服务器解析（需同时填写上方 DNS 服务器 IP）。
              </small>
            </label>

            <label class="field">
              <span>DNS 搜索域（可选，仅搜索后缀，不等同于分流）</span>
              <Input
                bind:value={searchDomainsText}
                disabled={busy}
                spellcheck={false}
                placeholder="例如 corp.local"
                class="font-mono"
              />
            </label>
          </section>
        </Dialog.Body>
        <Dialog.Footer>
          <Button type="button" variant="outline" disabled={busy} onclick={() => (editorOpen = false)}>取消</Button>
          <Button type="submit" disabled={busy || !activeAdapter}>{busy ? '保存中…' : '保存端点'}</Button>
        </Dialog.Footer>
      </form>
    {:else}
      <Dialog.Body>
        {#if error}
          <div class="editor-error" role="alert">{error}</div>
        {:else}
          <p class="loading-copy">正在读取本地端点配置…</p>
        {/if}
      </Dialog.Body>
      <Dialog.Footer>
        <Button type="button" variant="outline" onclick={() => (editorOpen = false)}>关闭</Button>
      </Dialog.Footer>
    {/if}
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={deleteOpen}>
  <Dialog.Content class="sm:max-w-[460px]">
    <Dialog.Header>
      <Dialog.Title>删除本地端点「{deletingTag}」？</Dialog.Title>
      <Dialog.Description>
        删除后将从应用配置移除，不会自动改写已有路由或 DNS 引用。
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Body>
      {#if error}
        <div class="editor-error" role="alert">{error}</div>
      {/if}
      {#if deleteImpact && deleteImpact.references.length > 0}
        <div class="impact-box" role="status">
          <strong>以下 {deleteImpact.references.length} 处配置引用了该端点：</strong>
          <ul>
            {#each deleteImpact.references.slice(0, 6) as ref}
              <li>{ref.summary}</li>
            {/each}
          </ul>
          {#if deleteImpact.references.length > 6}
            <span>其余 {deleteImpact.references.length - 6} 处引用请前往路由/DNS 页面核对。</span>
          {/if}
        </div>
      {/if}
    </Dialog.Body>
    <Dialog.Footer>
      <Button type="button" variant="outline" disabled={busy} onclick={() => (deleteOpen = false)}>取消</Button>
      <Button type="button" variant="destructive" disabled={busy} onclick={confirmDelete}>
        {busy ? '删除中…' : '确认删除'}
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  .direction-note { margin:0; font-size:12px; color:var(--muted-foreground); }
  .endpoint-form { display: flex; flex-direction: column; min-height: 0; }
  :global(.endpoint-editor-body) { display: flex; flex-direction: column; gap: 12px; max-height: min(62vh, 520px); overflow: auto; }
  .base-grid { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 12px; align-items: end; }
  .field { display: flex; flex-direction: column; gap: 5px; font-size: 12px; color: var(--foreground); }
  .req { color: var(--destructive); }
  .enabled-box { display: flex; align-items: center; gap: 8px; height: 36px; font-size: 12px; color: var(--foreground); }
  .direction-row { display: flex; align-items: center; gap: 14px; font-size: 12px; padding: 8px 10px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); }
  .dir-caption { color: var(--muted-foreground); font-weight: 500; }
  .dir-check { display: inline-flex; align-items: center; gap: 6px; cursor: pointer; }
  .editor-error { padding: 8px 10px; border-radius: 8px; background: color-mix(in srgb, var(--destructive) 10%, transparent); color: var(--destructive); font-size: 12px; }
  .editor-notice { padding: 8px 10px; border-radius: 8px; border: 1px solid color-mix(in srgb, #d97706 35%, var(--border)); background: color-mix(in srgb, #f59e0b 10%, transparent); color: var(--foreground); font-size: 11.5px; line-height: 1.45; }
  .impact-box { display: flex; flex-direction: column; gap: 6px; padding: 10px 12px; border-radius: 8px; border: 1px solid color-mix(in srgb, var(--destructive) 35%, var(--border)); background: color-mix(in srgb, var(--destructive) 7%, transparent); font-size: 12px; }
  .impact-box ul { margin: 0; padding-left: 16px; display: flex; flex-direction: column; gap: 3px; }
  .loading-copy, .unsupported { font-size: 12px; color: var(--muted-foreground); margin: 0; }
  .policy-section { display: flex; flex-direction: column; gap: 10px; padding: 12px; border: 1px solid var(--border); border-radius: 10px; background: var(--surface); }
  .policy-head { display: flex; flex-direction: column; gap: 2px; font-size: 12px; }
  .policy-head strong { color: var(--foreground); font-weight: 600; }
  .policy-head span { color: var(--muted-foreground); font-size: 11.5px; }
  .policy-dns-grid { display: grid; grid-template-columns: minmax(0, 1fr) auto; gap: 10px; align-items: end; }
  .field-hint { font-size: 11px; color: var(--muted-foreground); line-height: 1.4; }
  @media (max-width: 520px) {
    .base-grid, .policy-dns-grid { grid-template-columns: minmax(0, 1fr); }
    .enabled-box { justify-content: space-between; }
    .direction-row { flex-wrap: wrap; gap: 10px; }
  }
</style>
