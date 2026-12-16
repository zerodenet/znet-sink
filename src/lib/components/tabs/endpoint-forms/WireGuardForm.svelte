<script lang="ts">
  import { untrack } from 'svelte';
  import { Copy, Eye, EyeOff, FileDown, FileUp, KeyRound, Sparkles } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Textarea } from '$lib/components/ui/textarea';
  import {
    formatWireGuardReserved,
    parseCommaList,
    parseWireGuardReserved,
    type UserEndpoint,
    type WireGuardProtocol,
  } from '$lib/features/endpoints/library';
  import type { NetworkEndpoint } from '$lib/features/endpoints/types';
  import {
    deriveWireGuardPublicKey,
    generateWireGuardKeypair,
    generateWireGuardPresharedKey,
  } from '$lib/features/endpoints/wireguard-keys';
  import { formatWireGuardConf, parseWireGuardConf } from '$lib/features/endpoints/wireguard-conf';
  import { copyTextToClipboard } from '$lib/services/clipboard';
  import { success, warning } from '$lib/services/toast.svelte';

  let {
    endpoint = $bindable(),
    disabled = false,
    onImported,
    prepareForExport,
  }: {
    endpoint: UserEndpoint;
    disabled?: boolean;
    originalTag?: string | null;
    runtimeEndpoint?: NetworkEndpoint | null;
    onImported?: (endpoint: UserEndpoint) => void;
    prepareForExport?: () => UserEndpoint;
  } = $props();

  const protocol = $derived(endpoint.protocol as WireGuardProtocol);

  let addressText = $state(untrack(() => protocol.addresses.join(', ')));
  let listenAddress = $state(untrack(() => endpoint.listen?.address ?? '0.0.0.0'));
  let listenPort = $state(untrack(() => String(endpoint.listen?.port ?? 51820)));
  let mtuText = $state(untrack(() => (protocol.mtu != null ? String(protocol.mtu) : '')));
  let showPrivateKey = $state(false);
  let showPsk = $state<Record<number, boolean>>({});
  let peerAllowedText = $state<string[]>(
    untrack(() => protocol.peers.map((peer) => peer.allowed_ips.join(', '))),
  );
  let peerKeepaliveText = $state<string[]>(
    untrack(() => protocol.peers.map((peer) => (peer.keepalive_secs != null ? String(peer.keepalive_secs) : ''))),
  );
  let peerReservedText = $state<string[]>(
    untrack(() => protocol.peers.map((peer) => formatWireGuardReserved(peer.reserved))),
  );
  let peerReservedError = $state<Record<number, string>>({});
  let importOpen = $state(false);
  let importText = $state('');
  let importError = $state('');
  let importWarnings = $state<string[]>([]);

  const derivedPublicKey = $derived(deriveWireGuardPublicKey(protocol.private_key));

  $effect(() => {
    if (peerAllowedText.length !== protocol.peers.length) {
      peerAllowedText = protocol.peers.map((peer) => peer.allowed_ips.join(', '));
      peerKeepaliveText = protocol.peers.map((peer) =>
        peer.keepalive_secs != null ? String(peer.keepalive_secs) : '',
      );
      peerReservedText = protocol.peers.map((peer) => formatWireGuardReserved(peer.reserved));
      peerReservedError = {};
    }
  });

  $effect(() => {
    if (endpoint.directions.inbound) {
      const parsedPort = Number(listenPort);
      endpoint.listen = {
        address: listenAddress.trim() || '0.0.0.0',
        port: Number.isFinite(parsedPort) && parsedPort >= 0 && parsedPort <= 65535 ? Math.trunc(parsedPort) : 0,
      };
    } else if (!endpoint.directions.inbound) {
      delete endpoint.listen;
    }
  });

  function handleGenerateKeypair() {
    const pair = generateWireGuardKeypair();
    protocol.private_key = pair.privateKey;
    success('已生成 WireGuard 密钥对');
  }

  async function handleCopyPublicKey() {
    if (!derivedPublicKey) return;
    await copyTextToClipboard(derivedPublicKey);
    success('已复制本机公钥');
  }

  async function handleExportConf() {
    try {
      const text = formatWireGuardConf(prepareForExport ? prepareForExport() : endpoint);
      await copyTextToClipboard(text);
      success('已复制 WireGuard .conf 配置');
    } catch (cause) {
      warning(cause instanceof Error ? cause.message : '导出配置失败');
    }
  }

  function handleApplyImport() {
    importError = '';
    importWarnings = [];
    try {
      const result = parseWireGuardConf(importText, endpoint.tag.trim() || 'wg-imported');
      const importedWg = result.endpoint.protocol as WireGuardProtocol;
      endpoint.directions = result.endpoint.directions;
      endpoint.listen = result.endpoint.listen;
      endpoint.protocol = importedWg;
      endpoint.dns = result.endpoint.dns;
      endpoint.policy = result.endpoint.policy;
      addressText = importedWg.addresses.join(', ');
      mtuText = importedWg.mtu != null ? String(importedWg.mtu) : '';
      listenAddress = result.endpoint.listen?.address ?? '0.0.0.0';
      listenPort = String(result.endpoint.listen?.port ?? 51820);
      peerAllowedText = importedWg.peers.map((peer) => peer.allowed_ips.join(', '));
      peerKeepaliveText = importedWg.peers.map((peer) =>
        peer.keepalive_secs != null ? String(peer.keepalive_secs) : '',
      );
      peerReservedText = importedWg.peers.map((peer) => formatWireGuardReserved(peer.reserved));
      peerReservedError = {};
      importWarnings = result.warnings;
      importOpen = false;
      importText = '';
      onImported?.(endpoint);
      success('已导入 WireGuard .conf 配置');
    } catch (cause) {
      importError = cause instanceof Error ? cause.message : '解析 WireGuard 配置失败';
    }
  }

  function addPeer() {
    protocol.peers.push({ public_key: '', allowed_ips: [] });
    peerAllowedText = [...peerAllowedText, ''];
    peerKeepaliveText = [...peerKeepaliveText, ''];
    peerReservedText = [...peerReservedText, ''];
  }

  function removePeer(index: number) {
    protocol.peers = protocol.peers.filter((_, i) => i !== index);
    peerAllowedText = peerAllowedText.filter((_, i) => i !== index);
    peerKeepaliveText = peerKeepaliveText.filter((_, i) => i !== index);
    peerReservedText = peerReservedText.filter((_, i) => i !== index);
    peerReservedError = {};
  }
</script>

<div class="wg-form">
  <div class="wg-toolbar">
    <Button type="button" variant="outline" size="xs" {disabled} onclick={() => (importOpen = !importOpen)}>
      <FileUp class="size-3.5" />
      <span>{importOpen ? '收起导入' : '导入 .conf'}</span>
    </Button>
    <Button type="button" variant="outline" size="xs" {disabled} onclick={handleExportConf}>
      <FileDown class="size-3.5" />
      <span>复制 .conf</span>
    </Button>
  </div>

  {#if importOpen}
    <div class="import-box">
      <Textarea
        bind:value={importText}
        rows={6}
        {disabled}
        spellcheck={false}
        class="font-mono text-xs"
        placeholder="[Interface]&#10;PrivateKey = ...&#10;Address = 10.66.0.2/32&#10;&#10;[Peer]&#10;PublicKey = ...&#10;Endpoint = vpn.example.com:51820&#10;AllowedIPs = 10.66.0.0/24"
      />
      {#if importError}
        <p class="import-error" role="alert">{importError}</p>
      {/if}
      <div class="import-actions">
        <Button type="button" variant="outline" size="xs" onclick={() => (importOpen = false)}>取消</Button>
        <Button type="button" size="xs" disabled={disabled || !importText.trim()} onclick={handleApplyImport}>
          解析并填入表单
        </Button>
      </div>
    </div>
  {/if}

  {#if importWarnings.length > 0}
    <div class="import-warnings" role="status">
      {#each importWarnings as item}
        <div>{item}</div>
      {/each}
    </div>
  {/if}

  <div class="field">
    <div class="field-head">
      <label for="wg-private-key">私钥 <span class="req" aria-hidden="true">*</span></label>
      <Button type="button" variant="ghost" size="xs" {disabled} onclick={handleGenerateKeypair}>
        <Sparkles class="size-3" />
        <span>生成密钥对</span>
      </Button>
    </div>
    <div class="input-action-row">
      <Input
        id="wg-private-key"
        required
        type={showPrivateKey ? 'text' : 'password'}
        bind:value={protocol.private_key}
        {disabled}
        autocomplete="new-password"
        spellcheck={false}
        placeholder="Base64 编码的 32 字节私钥"
        class="font-mono"
      />
      <Button
        type="button"
        variant="outline"
        size="icon-sm"
        {disabled}
        aria-label={showPrivateKey ? '切换隐藏密钥' : '切换显示密钥'}
        onclick={() => (showPrivateKey = !showPrivateKey)}
      >
        {#if showPrivateKey}<EyeOff class="size-3.5" />{:else}<Eye class="size-3.5" />{/if}
      </Button>
    </div>
    {#if derivedPublicKey}
      <div class="derived-pub">
        <KeyRound class="size-3 shrink-0" />
        <span class="derived-pub-label">本机公钥</span>
        <code class="derived-pub-value" title={derivedPublicKey}>{derivedPublicKey}</code>
        <Button type="button" variant="ghost" size="icon-xs" aria-label="复制本机公钥" onclick={handleCopyPublicKey}>
          <Copy class="size-3" />
        </Button>
      </div>
    {/if}
  </div>

  <div class="field-grid">
    <label class="field">
      <span>本机隧道地址（CIDR） <span class="req" aria-hidden="true">*</span></span>
      <Input
        required
        bind:value={addressText}
        oninput={(e) => (protocol.addresses = parseCommaList(e.currentTarget.value))}
        {disabled}
        placeholder="10.66.0.2/32, fd66::2/128"
        class="font-mono"
      />
    </label>
    <label class="field">
      <span>MTU（可选，68～65488）</span>
      <Input
        type="number"
        min="68"
        max="65488"
        bind:value={mtuText}
        oninput={(e) => {
          const raw = e.currentTarget.value.trim();
          if (!raw) {
            delete protocol.mtu;
            return;
          }
          const parsed = Number(raw);
          if (Number.isFinite(parsed)) protocol.mtu = Math.trunc(parsed);
        }}
        {disabled}
        placeholder="默认 1420"
      />
    </label>
  </div>

  {#if endpoint.directions.inbound}
    <div class="field-grid">
      <label class="field">
        <span>本机监听地址</span>
        <Input bind:value={listenAddress} {disabled} placeholder="0.0.0.0" class="font-mono" />
      </label>
      <label class="field">
        <span>本机 UDP 端口</span>
        <Input type="number" min="0" max="65535" bind:value={listenPort} {disabled} placeholder="51820" />
      </label>
    </div>
  {/if}

  <div class="peers-head">
    <strong>Peers</strong>
    <Button type="button" variant="outline" size="sm" {disabled} onclick={addPeer}>
      添加 Peer
    </Button>
  </div>

  {#each protocol.peers as peer, index (peer)}
    <div class="peer-box">
      <div class="peer-box-head">
        <span>Peer #{index + 1}</span>
        {#if protocol.peers.length > 1}
          <Button type="button" variant="ghost" size="sm" {disabled} onclick={() => removePeer(index)}>
            移除
          </Button>
        {/if}
      </div>
      <label class="field">
        <span>公钥 <span class="req" aria-hidden="true">*</span></span>
        <Input required bind:value={peer.public_key} {disabled} spellcheck={false} class="font-mono" placeholder="Base64 32 字节公钥" />
      </label>
      <div class="field-grid">
        <label class="field">
          <span>远端地址（Endpoint）</span>
          <Input bind:value={peer.endpoint} {disabled} spellcheck={false} class="font-mono" placeholder="vpn.example.com:51820" />
        </label>
        <label class="field">
          <span>保活间隔（Keepalive 秒）</span>
          <Input
            type="number"
            min="0"
            max="65535"
            value={peerKeepaliveText[index] ?? ''}
            oninput={(e) => {
              const raw = e.currentTarget.value;
              peerKeepaliveText[index] = raw;
              const trimmed = raw.trim();
              if (!trimmed) {
                delete peer.keepalive_secs;
                return;
              }
              const parsed = Number(trimmed);
              if (Number.isFinite(parsed) && parsed > 0) peer.keepalive_secs = Math.trunc(parsed);
              else delete peer.keepalive_secs;
            }}
            {disabled}
            placeholder="NAT 建议 25"
          />
        </label>
      </div>
      <label class="field">
        <span>允许网段（AllowedIPs） <span class="req" aria-hidden="true">*</span></span>
        <Input
          required
          value={peerAllowedText[index] ?? ''}
          oninput={(e) => {
            const raw = e.currentTarget.value;
            peerAllowedText[index] = raw;
            peer.allowed_ips = parseCommaList(raw);
          }}
          {disabled}
          spellcheck={false}
          class="font-mono"
          placeholder="0.0.0.0/0, ::/0"
        />
      </label>
      <div class="field">
        <div class="field-head">
          <label for={`wg-psk-${index}`}>预共享密钥（PresharedKey，可选）</label>
          <Button
            type="button"
            variant="ghost"
            size="xs"
            {disabled}
            onclick={() => {
              peer.pre_shared_key = generateWireGuardPresharedKey();
              success('已生成预共享密钥');
            }}
          >
            生成 PSK
          </Button>
        </div>
        <div class="input-action-row">
          <Input
            id={`wg-psk-${index}`}
            type={showPsk[index] ? 'text' : 'password'}
            bind:value={peer.pre_shared_key}
            {disabled}
            autocomplete="new-password"
            spellcheck={false}
            class="font-mono"
            placeholder="可选，Base64 32 字节预共享密钥"
          />
          <Button
            type="button"
            variant="outline"
            size="icon-sm"
            {disabled}
            aria-label={showPsk[index] ? '隐藏 PSK' : '显示 PSK'}
            onclick={() => (showPsk = { ...showPsk, [index]: !showPsk[index] })}
          >
            {#if showPsk[index]}<EyeOff class="size-3.5" />{:else}<Eye class="size-3.5" />{/if}
          </Button>
        </div>
      </div>
      <label class="field">
        <span>保留字节（Reserved，可选，如 1, 2, 3 或 3 字节 Base64）</span>
        <Input
          value={peerReservedText[index] ?? ''}
          oninput={(e) => {
            const raw = e.currentTarget.value;
            peerReservedText[index] = raw;
            const parsed = parseWireGuardReserved(raw);
            if (parsed === undefined) {
              delete peer.reserved;
              const nextErrors = { ...peerReservedError };
              delete nextErrors[index];
              peerReservedError = nextErrors;
            } else if (parsed === null) {
              peerReservedError = { ...peerReservedError, [index]: '须填写 3 个 0～255 字节或 4 位 Base64' };
            } else {
              peer.reserved = parsed;
              const nextErrors = { ...peerReservedError };
              delete nextErrors[index];
              peerReservedError = nextErrors;
            }
          }}
          {disabled}
          spellcheck={false}
          class="font-mono"
          placeholder="留空默认 [0, 0, 0]"
        />
        {#if peerReservedError[index]}
          <span class="import-error" role="alert">{peerReservedError[index]}</span>
        {/if}
      </label>
    </div>
  {/each}
</div>

<style>
  .wg-form { display: flex; flex-direction: column; gap: 12px; }
  .wg-toolbar { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .import-box { display: flex; flex-direction: column; gap: 8px; padding: 10px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); }
  .import-actions { display: flex; justify-content: flex-end; gap: 8px; }
  .import-error { font-size: 11.5px; color: var(--destructive); }
  .import-warnings { padding: 8px 10px; border-radius: 7px; border: 1px solid color-mix(in srgb, #d97706 35%, var(--border)); background: color-mix(in srgb, #f59e0b 10%, transparent); font-size: 11px; color: var(--foreground); display: flex; flex-direction: column; gap: 2px; }
  .field { display: flex; flex-direction: column; gap: 5px; font-size: 12px; color: var(--foreground); }
  .field-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
  .input-action-row { display: flex; align-items: center; gap: 6px; }
  .derived-pub { display: flex; align-items: center; gap: 6px; padding: 5px 8px; border-radius: 6px; background: var(--muted); color: var(--muted-foreground); font-size: 11px; min-width: 0; }
  .derived-pub-label { flex-shrink: 0; font-weight: 500; }
  .derived-pub-value { font-family: var(--font-mono); color: var(--foreground); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; min-width: 0; }
  .field-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 10px; }
  .req { color: var(--destructive); }
  .peers-head { display: flex; align-items: center; justify-content: space-between; margin-top: 4px; font-size: 12px; }
  .peer-box { display: flex; flex-direction: column; gap: 10px; padding: 10px 12px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); }
  .peer-box-head { display: flex; align-items: center; justify-content: space-between; font-size: 12px; font-weight: 500; color: var(--muted-foreground); }
  @media (max-width: 520px) {
    .field-grid { grid-template-columns: minmax(0, 1fr); }
  }
</style>
