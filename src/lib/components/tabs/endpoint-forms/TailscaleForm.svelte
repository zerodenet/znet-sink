<script lang="ts">
  import { untrack } from 'svelte';
  import { Eye, EyeOff, RotateCcw, ShieldAlert, ShieldCheck } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Switch } from '$lib/components/ui/switch';
  import {
    inspectTailscaleIdentity,
    resetTailscaleIdentity,
    type TailscaleIdentityStatus,
  } from '$lib/features/endpoints/client';
  import { parseCommaList, type TailscaleProtocol, type UserEndpoint } from '$lib/features/endpoints/library';
  import { getAppErrorMessage } from '$lib/services/core';
  import { success, warning } from '$lib/services/toast.svelte';

  let {
    endpoint = $bindable(),
    disabled = false,
    originalTag = null,
  }: {
    endpoint: UserEndpoint;
    disabled?: boolean;
    originalTag?: string | null;
    onImported?: (endpoint: UserEndpoint) => void;
    prepareForExport?: () => UserEndpoint;
  } = $props();

  const protocol = $derived(endpoint.protocol as TailscaleProtocol);

  let routesText = $state(untrack(() => (protocol.advertise_routes ?? []).join(', ')));
  let mtuText = $state(untrack(() => String(protocol.mtu ?? 1280)));
  let udpPortText = $state(untrack(() => String(protocol.udp_port ?? 0)));
  let showAuthKey = $state(false);
  let confirmingReset = $state(false);
  let resettingIdentity = $state(false);
  let identityStatus = $state<TailscaleIdentityStatus>({
    exists: false,
    managed: true,
    statePath: null,
  });
  let identityChecked = $state(false);
  let identitySeq = 0;

  const trimmedStatePath = $derived(protocol.state_path?.trim() || '');
  const hasSavedIdentity = $derived(identityChecked && identityStatus.exists);
  const canResetIdentity = $derived(Boolean(originalTag) && hasSavedIdentity && identityStatus.managed);
  const identityLabel = $derived.by(() => {
    if (!identityChecked) return '检查本地身份状态…';
    if (identityStatus.exists) {
      return identityStatus.managed ? '已持久化（自动管理）' : '已检测到自定义身份文件';
    }
    if (trimmedStatePath && !identityStatus.managed) {
      return '自定义路径尚无身份文件（需 Auth Key）';
    }
    return '尚未注册（首次连接需 Auth Key）';
  });

  async function refreshIdentityStatus(tag: string | null, statePath: string) {
    const seq = ++identitySeq;
    try {
      const next = await inspectTailscaleIdentity(tag, statePath || null);
      if (seq !== identitySeq) return;
      identityStatus = next;
      identityChecked = true;
    } catch {
      if (seq !== identitySeq) return;
      identityStatus = { exists: false, managed: !statePath, statePath: statePath || null };
      identityChecked = true;
    }
  }

  $effect(() => {
    const tag = originalTag;
    const statePath = trimmedStatePath;
    confirmingReset = false;
    identityChecked = false;
    const timer = setTimeout(() => {
      void refreshIdentityStatus(tag, statePath);
    }, 60);
    return () => clearTimeout(timer);
  });

  async function handleResetIdentity() {
    if (!originalTag || resettingIdentity) return;
    resettingIdentity = true;
    try {
      const result = await resetTailscaleIdentity(originalTag);
      confirmingReset = false;
      identityStatus = {
        exists: Boolean(result.exists),
        managed: result.managed ?? true,
        statePath: result.statePath ?? identityStatus.statePath,
      };
      identityChecked = true;
      success(
        result.deleted
          ? '已清除本地 Tailscale 设备身份，请填写新的 Auth Key 后保存以重新注册'
          : '当前无已保存的本地设备身份文件',
      );
    } catch (cause) {
      warning(getAppErrorMessage(cause, '重置 Tailscale 设备身份失败'));
    } finally {
      resettingIdentity = false;
    }
  }
</script>

<div class="ts-form">
  <label class="field">
    <span>控制面地址（Control URL）</span>
    <Input
      bind:value={protocol.control_url}
      {disabled}
      spellcheck={false}
      placeholder="https://controlplane.tailscale.com"
      class="font-mono"
    />
    <span class="hint">默认使用 Tailscale 官方控制面，也可填写自建 Headscale 地址。</span>
  </label>

  <div class="field">
    <div class="field-head">
      <label for="ts-auth-key">Auth Key</label>
      {#if hasSavedIdentity && protocol.auth_key?.trim()}
        <Button
          type="button"
          variant="ghost"
          size="xs"
          {disabled}
          onclick={() => {
            protocol.auth_key = '';
          }}
        >
          清除已保存密钥
        </Button>
      {/if}
    </div>
    <div class="input-action-row">
      <Input
        id="ts-auth-key"
        type={showAuthKey ? 'text' : 'password'}
        bind:value={protocol.auth_key}
        {disabled}
        autocomplete="new-password"
        spellcheck={false}
        placeholder={hasSavedIdentity ? '本地已有设备身份，仅重登时需重新填写' : 'tskey-auth-...'}
        class="font-mono"
      />
      <Button
        type="button"
        variant="outline"
        size="icon-sm"
        {disabled}
        aria-label={showAuthKey ? '隐藏密钥' : '显示密钥'}
        onclick={() => (showAuthKey = !showAuthKey)}
      >
        {#if showAuthKey}<EyeOff class="size-3.5" />{:else}<Eye class="size-3.5" />{/if}
      </Button>
    </div>
    <span class="hint">首次注册需填写预授权 Auth Key，设备身份自动持久化；暂不支持含 --TL 的 Tailnet Lock 密钥。</span>
  </div>

  <div class="field-grid">
    <label class="field">
      <span>节点主机名（Hostname）</span>
      <Input bind:value={protocol.hostname} {disabled} spellcheck={false} placeholder="zero-desktop" class="font-mono" />
    </label>
    <div class="field">
      <span>设备身份状态</span>
      <div class="identity-pill">
        {#if hasSavedIdentity}
          <ShieldCheck class="size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
        {:else}
          <ShieldAlert class="size-3.5 shrink-0 text-amber-600 dark:text-amber-400" />
        {/if}
        <span class="identity-text" title={identityLabel}>{identityLabel}</span>
        {#if canResetIdentity}
          {#if confirmingReset}
            <Button
              type="button"
              variant="destructive"
              size="xs"
              disabled={disabled || resettingIdentity}
              onclick={handleResetIdentity}
            >
              {resettingIdentity ? '重置中…' : '确认重置'}
            </Button>
          {:else}
            <Button
              type="button"
              variant="ghost"
              size="xs"
              {disabled}
              title="删除本地持久化的 Tailscale 设备密钥文件，以便重新注册"
              onclick={() => (confirmingReset = true)}
            >
              <RotateCcw class="size-3" />
              <span>重置身份</span>
            </Button>
          {/if}
        {/if}
      </div>
    </div>
  </div>

  <div class="toggle-grid">
    <div class="toggle-row">
      <div>
        <span class="toggle-label">接受子网路由</span>
        <span class="hint">允许访问 Tailnet 宣告的子网（accept_routes）</span>
      </div>
      <Switch
        checked={Boolean(protocol.accept_routes)}
        onCheckedChange={(checked) => (protocol.accept_routes = checked)}
        {disabled}
        aria-label="接受子网路由"
      />
    </div>
    <div class="toggle-row">
      <div>
        <span class="toggle-label">接受 MagicDNS</span>
        <span class="hint">同步控制面下发的 MagicDNS 设置（accept_dns）</span>
      </div>
      <Switch
        checked={protocol.accept_dns !== false}
        onCheckedChange={(checked) => (protocol.accept_dns = checked)}
        {disabled}
        aria-label="接受 MagicDNS"
      />
    </div>
    <div class="toggle-row">
      <div>
        <span class="toggle-label">临时节点（Ephemeral）</span>
        <span class="hint">离线后自动从 Tailnet 设备列表清理</span>
      </div>
      <Switch
        checked={Boolean(protocol.ephemeral)}
        onCheckedChange={(checked) => (protocol.ephemeral = checked)}
        {disabled}
        aria-label="临时节点"
      />
    </div>
  </div>

  <details class="advanced">
    <summary>高级路由与网络选项</summary>
    <div class="advanced-body">
      <label class="field">
        <span>出口节点（Exit Node）</span>
        <Input
          bind:value={protocol.exit_node}
          {disabled}
          spellcheck={false}
          placeholder="可选，如 100.64.0.1 或节点名"
          class="font-mono"
        />
      </label>

      <div class="toggle-row">
        <div>
          <span class="toggle-label">使用出口节点时允许局域网访问</span>
          <span class="hint">exit_node_allow_lan_access</span>
        </div>
        <Switch
          checked={Boolean(protocol.exit_node_allow_lan_access)}
          onCheckedChange={(checked) => (protocol.exit_node_allow_lan_access = checked)}
          {disabled}
          aria-label="允许局域网访问"
        />
      </div>

      <label class="field">
        <span>宣告子网路由（Advertise Routes）</span>
        <Input
          bind:value={routesText}
          oninput={(e) => (protocol.advertise_routes = parseCommaList(e.currentTarget.value))}
          {disabled}
          spellcheck={false}
          placeholder="192.168.1.0/24, 10.0.0.0/24"
          class="font-mono"
        />
      </label>

      <div class="toggle-row">
        <div>
          <span class="toggle-label">宣告本机为出口节点</span>
          <span class="hint">不能与上方「出口节点」同时启用</span>
        </div>
        <Switch
          checked={Boolean(protocol.advertise_exit_node)}
          onCheckedChange={(checked) => (protocol.advertise_exit_node = checked)}
          {disabled}
          aria-label="宣告本机为出口节点"
        />
      </div>

      <div class="field-grid">
        <label class="field">
          <span>MTU（1280～65488）</span>
          <Input
            type="number"
            min="1280"
            max="65488"
            bind:value={mtuText}
            oninput={(e) => {
              const v = Number(e.currentTarget.value);
              protocol.mtu = Number.isFinite(v) ? Math.trunc(v) : 1280;
            }}
            {disabled}
          />
        </label>
        <label class="field">
          <span>UDP 端口（0 为自动）</span>
          <Input
            type="number"
            min="0"
            max="65535"
            bind:value={udpPortText}
            oninput={(e) => {
              const v = Number(e.currentTarget.value);
              protocol.udp_port = Number.isFinite(v) ? Math.trunc(v) : 0;
            }}
            {disabled}
          />
        </label>
      </div>

      <label class="field">
        <span>状态文件路径（State Path，一般保持默认）</span>
        <Input bind:value={protocol.state_path} {disabled} spellcheck={false} placeholder="自动管理；也可指定已有状态文件" class="font-mono" />
      </label>
    </div>
  </details>
</div>

<style>
  .ts-form { display: flex; flex-direction: column; gap: 12px; }
  .field { display: flex; flex-direction: column; gap: 5px; font-size: 12px; color: var(--foreground); }
  .field-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .input-action-row { display: flex; align-items: center; gap: 6px; }
  .identity-pill { display: flex; align-items: center; gap: 6px; min-height: 36px; padding: 0 9px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); font-size: 12px; }
  .identity-text { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--foreground); }
  .field-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 10px; }
  .hint { font-size: 11px; color: var(--muted-foreground); line-height: 1.4; }
  .toggle-grid { display: flex; flex-direction: column; border: 1px solid var(--border); border-radius: 8px; overflow: hidden; }
  .toggle-row { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 9px 11px; background: var(--card); border-bottom: 1px solid var(--border); }
  .toggle-row:last-child { border-bottom: none; }
  .toggle-row > div { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .toggle-label { font-size: 12.5px; font-weight: 500; color: var(--foreground); }
  .advanced { border: 1px solid var(--border); border-radius: 8px; background: var(--surface); }
  .advanced summary { cursor: pointer; padding: 9px 11px; font-size: 12px; font-weight: 500; color: var(--foreground); }
  .advanced-body { display: flex; flex-direction: column; gap: 12px; padding: 4px 11px 12px; }
</style>
