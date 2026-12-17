<script lang="ts">
  import { Textarea } from '$lib/components/ui/textarea';
  import { onMount, onDestroy } from 'svelte';
  import MobileSettingsDraftGuard from '$lib/components/mobile/MobileSettingsDraftGuard.svelte';
  import { settingsDraftKey, captureSettingsDraftRead, canAcceptSettingsDraftRead } from '$lib/features/mobile/settings-draft';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Switch } from '$lib/components/ui/switch';
  import ErrorRecoveryActions from '$lib/components/core/ErrorRecoveryActions.svelte';
  import { getAppConfig, getAppErrorInfo, getAppErrorMessage, updateAppConfigWithOutcome } from '$lib/services/core';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { store } from '$lib/services/store.svelte';
  import type { AppConfig } from '$lib/types/app-config';
  import { inspectTunDnsHijackReadiness, type TunDnsHijackReadiness } from '$lib/services/tun';

  let loading = $state(true);
  let saving = $state(false);
  let saved = $state(false);
  let appliedLive = $state<boolean | null>(null);
  let error = $state<string | null>(null);
  let errorCode = $state<string | undefined>(undefined);

  let name = $state('');
  let tag = $state('proxy');
  let addr = $state('10.66.0.1/30');
  let secondaryAddr = $state('');
  let mtu = $state('1500');
  let includeCidrs = $state('');
  let dualStack = $state(true);
  let dnsHijack = $state(false);
  let dnsReadiness = $state<TunDnsHijackReadiness | null>(null);

  function formValue() { return { name, tag, addr, secondaryAddr, mtu: String(mtu), includeCidrs, dualStack, dnsHijack }; }
  const initialForm = formValue();
  let acceptedForm = $state.raw<ReturnType<typeof formValue> | null>(null);
  let readNotice = $state<string | null>(null);
  let alive = true, readGeneration = 0;
  const dirty = $derived(settingsDraftKey(formValue()) !== settingsDraftKey(acceptedForm ?? initialForm));

  function setForm(value: ReturnType<typeof formValue>) { ({ name, tag, addr, secondaryAddr, mtu, includeCidrs, dualStack, dnsHijack } = value); }
  function accept(config: AppConfig) {
    const tun = config.systemProxy.tun;
    setForm({
      name: tun.name ?? '',
      tag: tun.tag,
      addr: tun.addr,
      secondaryAddr: tun.secondaryAddr ?? '',
      mtu: String(tun.mtu),
      includeCidrs: (tun.includeCidrs ?? []).join('\n'),
      dualStack: tun.dualStack,
      dnsHijack: tun.dnsHijack,
    });
    acceptedForm = formValue();
    readNotice = null;
  }

  function discardDraft() {
    setForm(acceptedForm ?? initialForm);
    error = null;
    errorCode = undefined;
    saved = false;
    readNotice = null;
  }

  onDestroy(() => { alive = false; readGeneration++; });

  const locked = $derived(saving || guiState.isSwitchingTun || guiState.isCoreBusy || guiState.isConnecting || guiState.isDisconnecting);
  const tunConfirmed = $derived(guiState.connection?.coreAvailable === true && !!guiState.tunStatus && !guiState.tunStatusError && !guiState.connectionError);
  const tunStoppedWithIntent = $derived(tunConfirmed && guiState.isTunDesiredEnabled && !guiState.isTunEnabled);
  const tunRunningUnhealthy = $derived(tunConfirmed && guiState.isTunEnabled && (!guiState.tunStatus?.healthy || guiState.tunStatus?.hostDns?.state === 'error'));
  const tunRuntimeSummary = $derived.by(() => {
    if (guiState.connectionError || guiState.tunStatusError) return '运行状态待确认，请重新检查';
    if (!guiState.connection?.coreAvailable) return '内核未就绪';
    if (!guiState.tunStatus) return '尚未读取 TUN 运行状态';
    if (!guiState.tunStatus.supported) return '当前内核不支持 TUN';
    if (tunStoppedWithIntent) return '已保存开启设置，但 TUN 当前已停止';
    if (tunRunningUnhealthy) return guiState.tunStatus.lastError || guiState.tunStatus.hostDns?.error || 'TUN 运行异常';
    if (guiState.isTunEnabled) return `TUN 运行中${guiState.tunStatus.name ? `（${guiState.tunStatus.name}）` : ''}`;
    return 'TUN 未开启';
  });
  const dualStackUnsupported = $derived(dnsReadiness?.features?.tunDualStack.state === 'unsupported');
  const dnsHijackUnsupported = $derived(dnsReadiness?.features?.tunDnsHijack.state === 'unsupported');

  function markDirty() {
    saved = false;
    error = null;
    errorCode = undefined;
  }

  async function load() {
    const generation = ++readGeneration;
    const read = captureSettingsDraftRead(acceptedForm ?? initialForm, formValue());
    loading = true;
    error = null;
    try {
      const next = await getAppConfig();
      const readiness = await inspectTunDnsHijackReadiness(next.dns);
      if (!alive || generation !== readGeneration) return;
      dnsReadiness = readiness;
      if (canAcceptSettingsDraftRead(read, acceptedForm ?? initialForm, formValue())) accept(next);
      else readNotice = '来源已刷新，未覆盖未保存草稿；请继续编辑或明确放弃。';
    } catch (cause) {
      if (alive && generation === readGeneration) {
        const info = getAppErrorInfo(cause, '加载 TUN 配置失败');
        errorCode = info.code;
        error = getAppErrorMessage(cause, info.message);
      }
    } finally {
      if (alive && generation === readGeneration) loading = false;
    }
  }

  async function save() {
    if (saving || loading) return;
    const normalizedAddr = addr.trim();
    const normalizedTag = tag.trim();
    const normalizedMtu = Number.parseInt(mtu, 10);
    const normalizedSecondary = secondaryAddr.trim();

    saved = false;
    error = null;
    errorCode = undefined;

    if (!normalizedAddr || !normalizedAddr.includes('/')) {
      error = 'TUN 地址必须使用 CIDR 格式，例如 10.66.0.1/30';
      return;
    }
    if (!normalizedTag) {
      error = '入站标签不能为空';
      return;
    }
    if (!Number.isInteger(normalizedMtu) || normalizedMtu < 576 || normalizedMtu > 65535) {
      error = 'MTU 必须在 576 到 65535 之间';
      return;
    }
    if (normalizedSecondary && !normalizedSecondary.includes('/')) {
      error = '第二地址必须使用 CIDR 格式';
      return;
    }
    if (dualStack && dualStackUnsupported) {
      errorCode = 'feature_disabled';
      error = '当前内核未声明 TUN 双栈接管能力，请关闭双栈或升级内核';
      return;
    }
    if (dnsHijack && dnsReadiness?.state === 'blocked') {
      errorCode = dnsReadiness.code;
      error = dnsReadiness.message;
      return;
    }

    saving = true;
    try {
      const [next, outcome] = await updateAppConfigWithOutcome({
        systemProxy: {
          tun: {
            name: name.trim() || null,
            tag: normalizedTag,
            addr: normalizedAddr,
            secondaryAddr: normalizedSecondary || null,
            mtu: normalizedMtu,
            includeCidrs: includeCidrs.split('\n').map((value) => value.trim()).filter(Boolean),
            dualStack,
            dnsHijack,
          },
        },
      });
      if (!alive) return;
      accept(next);
      appliedLive = outcome?.status === 'succeeded';
      saved = true;
    } catch (cause) {
      const info = getAppErrorInfo(cause, '保存 TUN 配置失败');
      errorCode = info.code;
      error = getAppErrorMessage(cause, info.message);
    } finally {
      await guiState.refreshTunStatus().catch(() => {
        if (alive) error = '设置回执已返回，但接管状态读取未确认；请重新核对。';
      });
      saving = false;
    }
  }

  onMount(() => {
    void Promise.allSettled([load(), guiState.refreshTunStatus()]);
  });
</script>

<MobileSettingsDraftGuard {dirty} busy={saving} label="VPN 与接管设置" onDiscard={discardDraft} />
{#if readNotice}<p role="status">{readNotice}</p>{/if}

<div class="tun-runtime-bar" class:warning={tunStoppedWithIntent || tunRunningUnhealthy || !!guiState.tunStatusError} role="status">
  <div class="tun-runtime-copy">
    <span class="tun-runtime-title">运行状态</span>
    <span class="tun-runtime-value">{tunRuntimeSummary}</span>
  </div>
  <div class="tun-runtime-actions">
    {#if tunStoppedWithIntent}
      <Button variant="outline" size="sm" disabled={locked || !guiState.canEnableTun} onclick={() => void guiState.enableTun()}>重新开启 TUN</Button>
      <Button variant="ghost" size="sm" disabled={locked || !guiState.canDisableTun} onclick={() => void guiState.disableTun()}>取消自动恢复</Button>
    {:else if tunRunningUnhealthy}
      <Button variant="outline" size="sm" disabled={locked || !guiState.canRecoverTun} onclick={() => void guiState.recoverTun()}>立即重试</Button>
      <Button variant="ghost" size="sm" disabled={locked || !guiState.canDisableTun} onclick={() => void guiState.disableTun()}>关闭 TUN</Button>
    {:else if guiState.tunStatusError || guiState.connectionError}
      <Button variant="outline" size="sm" disabled={locked} onclick={() => void guiState.refreshTunStatus()}>重新检查</Button>
    {/if}
  </div>
</div>

{#if guiState.isTunEnabled}
  <div class="settings-notice" role="status">
    保存后会自动重建 TUN 并应用新参数，期间连接可能短暂中断，客户端和内核保持运行。
  </div>
{/if}

<div class="config-section">
  <div class="config-section-title">接口</div>
  {#if loading}
    <div class="config-loading">加载配置中...</div>
  {:else}
    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">网卡名称</span>
        <span class="label-desc">留空由系统自动分配。</span>
      </div>
      <div class="field-control">
        <Input bind:value={name} oninput={markDirty} disabled={locked} placeholder="由内核决定" spellcheck="false" aria-label="TUN 网卡名称" />
      </div>
    </div>

    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">入站标签</span>
        <span class="label-desc">供路由规则引用的 TUN 入站标识。</span>
      </div>
      <div class="field-control">
        <Input bind:value={tag} oninput={markDirty} disabled={locked} class="font-mono" spellcheck="false" aria-label="TUN 入站标签" />
      </div>
    </div>
  {/if}
</div>

<div class="config-separator"></div>

<div class="config-section">
  <div class="config-section-title">地址</div>
  {#if loading}
    <div class="config-loading">加载配置中...</div>
  {:else}
    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">主地址</span>
        <span class="label-desc">虚拟网卡 CIDR 地址（全局生效）。</span>
      </div>
      <div class="field-control">
        <Input bind:value={addr} oninput={markDirty} disabled={locked} class="font-mono" placeholder="10.66.0.1/30" spellcheck="false" aria-label="TUN 主地址" />
      </div>
    </div>

    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">第二地址</span>
        <span class="label-desc">开启双栈时的另一地址族 CIDR，留空自动分配。</span>
      </div>
      <div class="field-control">
        <Input bind:value={secondaryAddr} oninput={markDirty} disabled={locked || !dualStack} class="font-mono" placeholder="自动" spellcheck="false" aria-label="TUN 第二地址" />
      </div>
    </div>

    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">MTU</span>
        <span class="label-desc">最大传输单元，范围 576–65535。</span>
      </div>
      <div class="field-control narrow">
        <Input type="number" min="576" max="65535" step="1" bind:value={mtu} oninput={markDirty} disabled={locked} class="font-mono" aria-label="TUN MTU" />
      </div>
    </div>
  {/if}
</div>

<div class="config-separator"></div>

<div class="config-section">
  <div class="config-section-title">接管</div>
  {#if loading}
    <div class="config-loading">加载配置中...</div>
  {:else}
    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">双栈接管</span>
        <span class="label-desc">同时接管 IPv4 与 IPv6 流量。</span>
      </div>
      <Switch checked={dualStack} onCheckedChange={(checked) => { dualStack = checked; markDirty(); }} disabled={locked || dualStackUnsupported} aria-label="TUN 双栈接管" />
    </div>

    <div class="config-row config-row-editor">
      <div class="config-row-label">
        <span class="label-text">TUN 接管网段</span>
        <span class="label-desc">每行一个 CIDR，留空表示接管全部流量。</span>
      </div>
      <Textarea class="font-mono" bind:value={includeCidrs} oninput={markDirty} disabled={locked} rows={4} placeholder="留空表示全部" spellcheck="false" aria-label="TUN 接管网段"></Textarea>
    </div>

    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">绕过规则</span>
        <span class="label-desc">与系统代理共用同一份规则，在网络设置中统一管理。</span>
      </div>
      <Button variant="outline" size="sm" onclick={() => store.openSettings('network')}>管理绕过规则</Button>
    </div>

    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">DNS 劫持</span>
        <span class="label-desc">接管系统 53 端口 DNS 查询交由内核解析（需先在「域名解析」配置独立上游）。</span>
      </div>
      <Switch checked={dnsHijack} onCheckedChange={(checked) => { dnsHijack = checked; markDirty(); }} disabled={locked || dnsHijackUnsupported} aria-label="TUN DNS 劫持" />
    </div>
    {#if dnsHijack && dnsReadiness}
      <div class:readiness-error={dnsReadiness.state === 'blocked'} class="readiness-note" role="status">
        <span>{dnsReadiness.message}</span>
        {#if dnsReadiness.state === 'blocked'}
          <Button variant="outline" size="sm" onclick={() => store.openSettings('dns')}>前往 DNS 设置</Button>
          <Button variant="ghost" size="sm" onclick={() => store.openSettings('core')}>检查内核版本</Button>
        {/if}
      </div>
    {/if}
  {/if}
</div>

{#if !loading}
  <div class="settings-actions">
    <Button size="sm" onclick={save} disabled={locked}>
      {saving ? '应用中...' : saved ? (appliedLive === false ? '已保存，启动后生效' : '已应用') : guiState.isTunEnabled ? '保存并应用' : '保存'}
    </Button>
  </div>
{/if}

{#if error}
  <div class="settings-error" role="alert">
    <span>{error}</span>
    <ErrorRecoveryActions code={errorCode} context="tun" onretry={load} />
  </div>
{/if}

<style>
  .config-section { display: flex; flex-direction: column; gap: 2px; }
  .config-section-title { padding: 0 0 8px; color: var(--muted-foreground); font-size: 11px; font-weight: 700; letter-spacing: 0.07em; text-transform: uppercase; opacity: 0.7; }
  .config-separator { height: 1px; margin: 16px 0; background: var(--border); }
  .config-loading { padding: 14px 0; color: var(--muted-foreground); font-size: 12px; text-align: center; opacity: 0.6; }
  .config-row { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 10px 0; border-bottom: 1px solid var(--border); }
  .config-row:last-child { border-bottom: none; }
  .config-row-editor { align-items: stretch; flex-direction: column; }
  .config-row-label { display: flex; min-width: 0; flex: 1; flex-direction: column; gap: 2px; }
  .label-text { color: var(--foreground); font-size: 13px; font-weight: 500; }
  .label-desc { max-width: 620px; color: var(--muted-foreground); font-size: 11.5px; line-height: 1.5; opacity: 0.8; }
  .field-control { width: 220px; min-width: 0; flex-shrink: 0; }
  .field-control.narrow { width: 104px; }
  .tun-runtime-bar { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 10px; margin-bottom: 12px; padding: 10px 12px; border: 1px solid var(--border); border-radius: 8px; background: var(--card); }
  .tun-runtime-bar.warning { border-color: color-mix(in srgb, var(--warning) 35%, var(--border)); background: color-mix(in srgb, var(--warning) 6%, var(--card)); }
  .tun-runtime-copy { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .tun-runtime-title { font-size: 11px; font-weight: 600; color: var(--muted-foreground); }
  .tun-runtime-value { font-size: 12px; color: var(--foreground); overflow-wrap: anywhere; }
  .tun-runtime-actions { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
  .settings-notice { margin-bottom: 16px; padding: 8px 10px; border: 1px solid var(--border); border-radius: 8px; background: var(--muted); color: var(--muted-foreground); font-size: 11.5px; line-height: 1.45; }
  .readiness-note { display: flex; align-items: center; gap: 8px; margin-top: 8px; padding: 9px 10px; border: 1px solid var(--border); border-radius: 7px; color: var(--muted-foreground); font-size: 11px; }
  .readiness-note span { flex: 1; }
  .readiness-note.readiness-error { border-color: rgba(239, 68, 68, .3); color: var(--destructive); }
  .settings-actions { display: flex; justify-content: flex-end; margin-top: 16px; }
  .settings-error { margin: 10px 0 0; padding: 8px 10px; border: 1px solid rgba(239, 68, 68, 0.22); border-radius: 8px; background: rgba(239, 68, 68, 0.07); color: var(--destructive); font-size: 11.5px; }
  .settings-error span { display: block; margin-bottom: 8px; }
  @media (max-width: 900px) {
    .config-row { align-items: stretch; flex-direction: column; }
    .field-control, .field-control.narrow { width: 100%; }
  }
</style>
