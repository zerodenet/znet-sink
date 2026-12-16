<script lang="ts">
  import { untrack } from 'svelte';
  import { Eye, EyeOff, RotateCcw, ShieldAlert, ShieldCheck, ShieldX } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Switch } from '$lib/components/ui/switch';
  import {
    inspectTailscaleIdentity,
    resetTailscaleIdentity,
    type TailscaleIdentityState,
    type TailscaleIdentityStatus,
  } from '$lib/features/endpoints/client';
  import { parseCommaList, type TailscaleProtocol, type UserEndpoint } from '$lib/features/endpoints/library';
  import type { NetworkEndpoint } from '$lib/features/endpoints/types';
  import { getAppErrorMessage } from '$lib/services/core';
  import { success, warning } from '$lib/services/toast.svelte';

  let {
    endpoint = $bindable(),
    disabled = false,
    originalTag = null,
    runtimeEndpoint = null,
  }: {
    endpoint: UserEndpoint;
    disabled?: boolean;
    originalTag?: string | null;
    runtimeEndpoint?: NetworkEndpoint | null;
    onImported?: (endpoint: UserEndpoint) => void;
    prepareForExport?: () => UserEndpoint;
  } = $props();

  const protocol = $derived(endpoint.protocol as TailscaleProtocol);

  function defaultAbsentStatus(managed = true, statePath: string | null = null): TailscaleIdentityStatus {
    return {
      status: 'absent',
      fileExists: false,
      localIdentityValid: false,
      exists: false,
      managed,
      statePath,
      formatVersion: null,
      reasonCode: null,
    };
  }

  function normalizeIdentityStatus(raw: Partial<TailscaleIdentityStatus> | null | undefined, fallbackPath: string | null): TailscaleIdentityStatus {
    if (!raw) return defaultAbsentStatus(!fallbackPath, fallbackPath);
    const status: TailscaleIdentityState =
      raw.status ?? (raw.localIdentityValid || raw.exists ? 'valid_local' : 'absent');
    const localIdentityValid = raw.localIdentityValid ?? (status === 'valid_local');
    const fileExists = raw.fileExists ?? (status === 'valid_local' || status === 'corrupt' || status === 'incompatible_version');
    return {
      status,
      fileExists,
      localIdentityValid,
      exists: localIdentityValid,
      managed: raw.managed ?? !fallbackPath,
      statePath: raw.statePath ?? fallbackPath,
      formatVersion: raw.formatVersion ?? null,
      reasonCode: raw.reasonCode ?? null,
    };
  }

  function detectRuntimeAuthIssue(ep: NetworkEndpoint | null): string | null {
    if (!ep) return null;
    const raw = [ep.last_error?.code, ep.last_error?.message, ep.last_error?.cause, ep.recovery?.error]
      .filter((part): part is string => Boolean(part && part.trim()))
      .join(' ');
    if (!raw) return null;
    if (/(unauthori[sz]|revok|needs[_ ]?login|auth[_ ]?key|expired|node[_ ]?key|machine[_ ]?key|invalid[_ ]?key|forbidden|\b401\b|\b403\b)/i.test(raw)) {
      return ep.last_error?.message || ep.recovery?.error || '控制面要求重新认证';
    }
    return null;
  }

  let routesText = $state(untrack(() => (protocol.advertise_routes ?? []).join(', ')));
  let mtuText = $state(untrack(() => String(protocol.mtu ?? 1280)));
  let udpPortText = $state(untrack(() => String(protocol.udp_port ?? 0)));
  let showAuthKey = $state(false);
  let confirmingReset = $state(false);
  let resettingIdentity = $state(false);
  let identityStatus = $state<TailscaleIdentityStatus>(defaultAbsentStatus());
  let identityChecked = $state(false);
  let identitySeq = 0;

  const trimmedStatePath = $derived(protocol.state_path?.trim() || '');
  const runtimeAuthIssue = $derived(detectRuntimeAuthIssue(runtimeEndpoint));
  const hasValidLocalIdentity = $derived(
    identityChecked && identityStatus.status === 'valid_local' && identityStatus.localIdentityValid,
  );
  const canClearAuthKey = $derived(hasValidLocalIdentity && !runtimeAuthIssue);
  const canResetIdentity = $derived(
    identityChecked &&
      Boolean(originalTag) &&
      identityStatus.managed &&
      identityStatus.fileExists &&
      (identityStatus.status === 'valid_local' ||
        identityStatus.status === 'corrupt' ||
        identityStatus.status === 'incompatible_version'),
  );

  const identityTone = $derived.by<'valid' | 'warn' | 'error'>(() => {
    if (!identityChecked) return 'warn';
    if (identityStatus.status === 'corrupt' || identityStatus.status === 'unreadable') return 'error';
    if (identityStatus.status === 'valid_local') {
      return runtimeAuthIssue ? 'error' : 'valid';
    }
    return 'warn';
  });

  const identityLabel = $derived.by(() => {
    if (!identityChecked) return '检查本地身份状态…';
    switch (identityStatus.status) {
      case 'valid_local': {
        if (runtimeAuthIssue) return '本地身份已失效 · 需重新认证';
        const scope = identityStatus.managed ? '本地身份有效' : '自定义身份有效';
        if (runtimeEndpoint?.state === 'running') {
          if (runtimeEndpoint.health === 'healthy') return `${scope} · 当前在线`;
          if (runtimeEndpoint.health === 'degraded') return `${scope} · 运行受限`;
          return `${scope} · 运行中`;
        }
        return `${scope} · 当前离线`;
      }
      case 'corrupt':
        return '身份文件已损坏（不可复用）';
      case 'incompatible_version':
        return identityStatus.formatVersion != null
          ? `身份文件版本不兼容（v${identityStatus.formatVersion}）`
          : '身份文件版本不兼容';
      case 'unreadable':
        if (identityStatus.reasonCode === 'symlink') return '状态路径不能为符号链接';
        if (identityStatus.reasonCode === 'not_a_file') return '状态路径指向目录（无效）';
        if (identityStatus.reasonCode === 'permission_denied') return '身份文件无读取权限';
        return '无法读取身份文件';
      case 'absent':
      default:
        if (trimmedStatePath && !identityStatus.managed) {
          return '自定义路径尚无身份文件（需 Auth Key）';
        }
        return '尚未注册（首次连接需 Auth Key）';
    }
  });

  const identityNotice = $derived.by(() => {
    if (!identityChecked) return null;
    if (identityStatus.status === 'corrupt') {
      return identityStatus.managed
        ? '本地身份文件已损坏或非有效 Zero 格式，内核无法加载。请先点击「清除损坏文件」并填写 Auth Key 重新注册。'
        : '自定义路径下的身份文件已损坏或非有效 Zero 格式，请修复、替换或删除该文件后再保存。';
    }
    if (identityStatus.status === 'incompatible_version') {
      const ver = identityStatus.formatVersion != null ? ` v${identityStatus.formatVersion}` : '';
      return `检测到身份文件格式版本${ver}，当前客户端无法校验其密钥结构。请确认内核版本匹配，或重置身份后使用 Auth Key 重新注册。`;
    }
    if (identityStatus.status === 'unreadable') {
      if (identityStatus.reasonCode === 'symlink') {
        return '出于密钥安全限制，Zero 内核拒绝使用符号链接或重解析点作为状态路径，请改用常规 JSON 文件路径。';
      }
      if (identityStatus.reasonCode === 'not_a_file') {
        return '当前状态路径指向目录或非常规文件，请改为具体的 JSON 文件路径。';
      }
      if (identityStatus.reasonCode === 'permission_denied') {
        return '当前无权读取该状态文件，请检查文件权限或更换路径。';
      }
      return '无法读取该状态文件，请确认路径有效后再保存。';
    }
    if (identityStatus.status === 'valid_local' && runtimeAuthIssue) {
      return `运行态报告认证异常（${runtimeAuthIssue}）。本地密钥可能已被控制面撤销或过期，请填写新的 Auth Key 或重置身份后重新注册。`;
    }
    return null;
  });

  const resetActionLabel = $derived(identityStatus.status === 'corrupt' ? '清除损坏文件' : '重置身份');

  async function refreshIdentityStatus(tag: string | null, statePath: string) {
    const seq = ++identitySeq;
    try {
      const next = await inspectTailscaleIdentity(tag, statePath || null);
      if (seq !== identitySeq) return;
      identityStatus = normalizeIdentityStatus(next, statePath || null);
      identityChecked = true;
    } catch {
      if (seq !== identitySeq) return;
      identityStatus = {
        status: 'unreadable',
        fileExists: false,
        localIdentityValid: false,
        exists: false,
        managed: !statePath,
        statePath: statePath || null,
        formatVersion: null,
        reasonCode: 'inspection_failed',
      };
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
      identityStatus = normalizeIdentityStatus(result, result.statePath ?? identityStatus.statePath ?? null);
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
      {#if canClearAuthKey && protocol.auth_key?.trim()}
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
        placeholder={canClearAuthKey ? '本地身份有效，仅重登或换号时需重新填写' : 'tskey-auth-...'}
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
      <div class="identity-pill" data-identity-status={identityStatus.status}>
        {#if identityTone === 'valid'}
          <ShieldCheck class="size-3.5 shrink-0 text-emerald-600 dark:text-emerald-400" />
        {:else if identityTone === 'error'}
          <ShieldX class="size-3.5 shrink-0 text-destructive" />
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
              {resettingIdentity ? '清理中…' : '确认清除'}
            </Button>
          {:else}
            <Button
              type="button"
              variant="ghost"
              size="xs"
              {disabled}
              title="删除本地持久化的 Tailscale 设备状态文件，以便重新注册"
              onclick={() => (confirmingReset = true)}
            >
              <RotateCcw class="size-3" />
              <span>{resetActionLabel}</span>
            </Button>
          {/if}
        {/if}
      </div>
    </div>
  </div>

  {#if identityNotice}
    <div class="identity-notice" class:is-error={identityTone === 'error'} role={identityTone === 'error' ? 'alert' : 'status'}>
      {identityNotice}
    </div>
  {/if}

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

      <div class="toggle-row">
        <div>
          <span class="toggle-label">NAT 端口映射（UPnP / NAT-PMP / PCP）</span>
          <span class="hint">协助直连打洞（enable_portmap，默认开启）</span>
        </div>
        <Switch
          checked={protocol.enable_portmap !== false}
          onCheckedChange={(checked) => {
            if (checked) delete protocol.enable_portmap;
            else protocol.enable_portmap = false;
          }}
          {disabled}
          aria-label="NAT 端口映射"
        />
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
  .identity-pill { display: flex; align-items: center; gap: 6px; min-height: 36px; padding: 4px 9px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); font-size: 12px; }
  .identity-text { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--foreground); }
  .identity-notice { padding: 8px 10px; border-radius: 8px; border: 1px solid color-mix(in srgb, #d97706 35%, var(--border)); background: color-mix(in srgb, #f59e0b 9%, transparent); color: var(--foreground); font-size: 11.5px; line-height: 1.45; }
  .identity-notice.is-error { border-color: color-mix(in srgb, var(--destructive) 35%, var(--border)); background: color-mix(in srgb, var(--destructive) 8%, transparent); color: var(--destructive); }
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
  @media (max-width: 520px) {
    .field-grid { grid-template-columns: minmax(0, 1fr); }
    .identity-pill { flex-wrap: wrap; }
  }
</style>
