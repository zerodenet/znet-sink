<script lang="ts">
  import { untrack } from 'svelte';
  import { Input } from '$lib/components/ui/input';
  import { Switch } from '$lib/components/ui/switch';
  import { parseCommaList, type TailscaleProtocol, type UserEndpoint } from '$lib/features/endpoints/library';

  let { endpoint = $bindable(), disabled = false }: { endpoint: UserEndpoint; disabled?: boolean } = $props();
  const protocol = $derived(endpoint.protocol as TailscaleProtocol);

  let routesText = $state(untrack(() => (protocol.advertise_routes ?? []).join(', ')));
  let mtuText = $state(untrack(() => String(protocol.mtu ?? 1280)));
  let udpPortText = $state(untrack(() => String(protocol.udp_port ?? 0)));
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

  <label class="field">
    <span>Auth Key</span>
    <Input
      type="password"
      bind:value={protocol.auth_key}
      {disabled}
      autocomplete="new-password"
      spellcheck={false}
      placeholder="tskey-auth-..."
      class="font-mono"
    />
    <span class="hint">首次加入需填写 Auth Key；客户端自动保存设备身份。暂不支持包含 --TL 的 Tailnet Lock 密钥。</span>
  </label>

  <div class="field-grid">
    <label class="field">
      <span>节点主机名（Hostname）</span>
      <Input bind:value={protocol.hostname} {disabled} spellcheck={false} placeholder="zero-desktop" class="font-mono" />
    </label>
    <label class="field">
      <span>状态文件路径（State Path）</span>
      <Input bind:value={protocol.state_path} {disabled} spellcheck={false} placeholder="自动管理；也可指定已有状态文件" class="font-mono" />
    </label>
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
    </div>
  </details>
</div>

<style>
  .ts-form { display: flex; flex-direction: column; gap: 12px; }
  .field { display: flex; flex-direction: column; gap: 5px; font-size: 12px; color: var(--foreground); }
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
