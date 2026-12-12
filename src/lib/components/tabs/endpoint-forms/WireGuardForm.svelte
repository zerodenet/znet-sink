<script lang="ts">
  import { untrack } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { parseCommaList, type UserEndpoint, type WireGuardProtocol } from '$lib/features/endpoints/library';

  let { endpoint = $bindable(), disabled = false }: { endpoint: UserEndpoint; disabled?: boolean } = $props();
  const protocol = $derived(endpoint.protocol as WireGuardProtocol);

  let addressText = $state(untrack(() => protocol.addresses.join(', ')));
  let listenAddress = $state(untrack(() => endpoint.listen?.address ?? '0.0.0.0'));
  let listenPort = $state(untrack(() => String(endpoint.listen?.port ?? 51820)));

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
</script>

<div class="wg-form">
  <label class="field">
    <span>私钥 <span class="req" aria-hidden="true">*</span></span>
    <Input
      required
      type="password"
      bind:value={protocol.private_key}
      {disabled}
      autocomplete="new-password"
      spellcheck={false}
      placeholder="Base64 编码的 32 字节私钥"
      class="font-mono"
    />
  </label>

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
    <Button
      type="button"
      variant="outline"
      size="sm"
      {disabled}
      onclick={() => protocol.peers.push({ public_key: '', allowed_ips: ['0.0.0.0/0', '::/0'] })}
    >
      添加 Peer
    </Button>
  </div>

  {#each protocol.peers as peer, index (peer)}
    <div class="peer-box">
      <div class="peer-box-head">
        <span>Peer #{index + 1}</span>
        {#if protocol.peers.length > 1}
          <Button
            type="button"
            variant="ghost"
            size="sm"
            {disabled}
            onclick={() => (protocol.peers = protocol.peers.filter((_, i) => i !== index))}
          >
            移除
          </Button>
        {/if}
      </div>
      <label class="field">
        <span>公钥 <span class="req" aria-hidden="true">*</span></span>
        <Input required bind:value={peer.public_key} {disabled} spellcheck={false} class="font-mono" placeholder="Base64 32 字节公钥" />
      </label>
      <label class="field">
        <span>远端地址（Endpoint）</span>
        <Input bind:value={peer.endpoint} {disabled} spellcheck={false} class="font-mono" placeholder="vpn.example.com:51820" />
      </label>
      <label class="field">
        <span>允许网段（AllowedIPs） <span class="req" aria-hidden="true">*</span></span>
        <Input
          required
          value={peer.allowed_ips.join(', ')}
          oninput={(e) => (peer.allowed_ips = parseCommaList(e.currentTarget.value))}
          {disabled}
          spellcheck={false}
          class="font-mono"
          placeholder="0.0.0.0/0, ::/0"
        />
      </label>
    </div>
  {/each}
</div>

<style>
  .wg-form { display: flex; flex-direction: column; gap: 12px; }
  .field { display: flex; flex-direction: column; gap: 5px; font-size: 12px; color: var(--foreground); }
  .field-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 10px; }
  .req { color: var(--destructive); }
  .peers-head { display: flex; align-items: center; justify-content: space-between; margin-top: 4px; font-size: 12px; }
  .peer-box { display: flex; flex-direction: column; gap: 10px; padding: 10px 12px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); }
  .peer-box-head { display: flex; align-items: center; justify-content: space-between; font-size: 12px; font-weight: 500; color: var(--muted-foreground); }
</style>
