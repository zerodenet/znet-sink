<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';
  import { X } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { listProxyConfigs } from '$lib/services/config';
  import { getAppConfig } from '$lib/services/core';
  import { detectKernelVersion } from '$lib/services/kernel-version';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { store } from '$lib/services/store.svelte';
  import { desktopGuideStep } from '$lib/services/onboarding';
  import type { ProxyConfig } from '$lib/types/domain';

  let entries = $state<ProxyConfig[] | null>(null);
  let activeId = $state<string | null>(null);
  let kernel = $state<boolean | null>(null);
  let checking = $state(false);
  let readError = $state(false);
  let nearTop = $state(false);
  let target = $state<HTMLElement | null>(null);
  let covered = $state(false);
  let request = 0;

  const active = $derived(entries?.some(entry => entry.id === activeId && entry.content != null) ?? false);
  // Confirm both Lite capture paths and their health; this does not prove internet access.
  const connected = $derived(!guiState.isConnecting && !guiState.connectionError && !guiState.tunStatusError
    && guiState.connection?.coreAvailable === true && guiState.isConnected
    && guiState.tunStatus?.healthy === true && guiState.tunStatus?.hostDns?.state !== 'error');
  const step = $derived(desktopGuideStep({ entryCount: readError ? null : entries?.length ?? null, active, kernel: guiState.connection?.coreAvailable === true ? true : kernel, connected }));
  const inOverview = $derived(store.activeTab === 'overview');
  const inProfiles = $derived(store.activeTab === 'profiles');
  const inKernel = $derived(store.activeTab === 'settings' && store.settingsSection === 'core');
  const anchor = $derived(
    step === 'add' || step === 'activate'
      ? inOverview ? 'source' : inProfiles ? step : null
      : step === 'kernel' && inKernel ? 'kernel'
      : step === 'connect' && inOverview ? 'connect' : null
  );
  const number = $derived(step === 'kernel' ? 2 : step === 'connect' || step === 'done' ? 3 : 1);

  async function read(refreshRuntime = false) {
    const token = ++request;
    checking = true;
    readError = false;
    kernel = null;
    if (refreshRuntime) void guiState.refreshAll();
    try {
      const [list, appConfig] = await Promise.all([listProxyConfigs(), getAppConfig()]);
      if (token !== request) return;
      entries = list;
      activeId = appConfig.activeProxyConfigId;
      if (list.some(entry => entry.id === appConfig.activeProxyConfigId && entry.content != null)) {
        const detected = await detectKernelVersion();
        if (token === request) kernel = detected.executableExists && Boolean(detected.version);
      } else kernel = null;
    } catch {
      if (token !== request) return;
      // Do not advance the guide using an unavailable observation.
      kernel = null;
      readError = true;
    } finally {
      if (token === request) checking = false;
    }
  }

  $effect(() => {
    void proxyConfigSignal.revision;
    void store.activeTab;
    void store.settingsSection;
    untrack(() => { void read(); });
  });

  onMount(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && !covered) {
        event.stopPropagation();
        void closeGuide();
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => {
      request++;
      window.removeEventListener('keydown', onKeyDown);
    };
  });

  $effect(() => {
    const id = anchor;
    function locate() {
      const modal = document.querySelector('dialog[open], [role="dialog"][data-state="open"], [role="alertdialog"][data-state="open"], [role="dialog"][aria-modal="true"]');
      covered = !!modal;
      target = !modal && id
        ? Array.from(document.querySelectorAll<HTMLElement>(`[data-desktop-guide-target="${id}"]`))
          .find(node => !node.matches(':disabled') && node.getClientRects().length > 0) ?? null
        : null;
      nearTop = !!target && target.getBoundingClientRect().bottom > window.innerHeight / 2;
    }
    locate();
    const observer = new MutationObserver(locate);
    observer.observe(document.body, { childList: true, subtree: true, attributes: true,
      attributeFilter: ['disabled', 'open', 'data-state'] });
    window.addEventListener('resize', locate);
    window.addEventListener('scroll', locate, true);
    return () => {
      observer.disconnect();
      window.removeEventListener('resize', locate);
      window.removeEventListener('scroll', locate, true);
    };
  });

  $effect(() => {
    const node = target;
    if (!node) return;
    node.setAttribute('data-desktop-guide-highlight', '');
    return () => node.removeAttribute('data-desktop-guide-highlight');
  });

  async function closeGuide() {
    const next = target ?? document.querySelector<HTMLElement>('nav [role="tab"][aria-selected="true"]');
    store.closeDesktopGuide();
    await tick();
    next?.focus({ preventScroll: true });
  }

  function backToOverview() {
    store.openTab('overview');
    void guiState.refreshAll();
  }

  const title = $derived(
    step === 'add' ? '添加配置'
    : step === 'activate' ? '启用一份配置'
    : step === 'kernel' ? '准备内核'
    : step === 'connect' ? '开启代理'
    : step === 'done' ? '系统代理与 TUN 已开启'
    : readError ? '暂时无法确认准备状态' : '正在检查准备状态'
  );
</script>

{#if !covered}
  <aside class="desktop-guide" class:near-top={nearTop} aria-label="新手操作引导">
    <header>
      <span>新手引导 · {number}/3</span>
      <Button variant="ghost" size="icon-sm" data-desktop-guide-close aria-label="关闭新手引导" onclick={closeGuide}>
        <X class="size-4" />
      </Button>
    </header>
    <div aria-live="polite">
      <h2>{title}</h2>
      {#if step === 'add'}
        <p>{inOverview ? '点击高亮的「添加」，前往配置管理。' : '选择订阅地址或导入本地配置。配置保存并可用后再继续。'}</p>
      {:else if step === 'activate'}
        <p>{inOverview ? '打开配置管理，启用一份已更新的配置。' : '选择「启用配置」。如果订阅还没有内容，先更新。'}</p>
      {:else if step === 'kernel'}
        <p>{inKernel ? '在「版本管理」安装适用的稳定版，或选择已有内核文件。安装完成后返回概览。' : '尚未确认可用的内核版本。请检查所选文件，或安装稳定版。'}</p>
      {:else if step === 'connect'}
        <p>{guiState.isConnecting ? '正在开启代理，等待两项接管状态确认。'
          : inOverview && !target ? '等待可连接状态。若仍不可用，可检查状态或查看内核设置。'
          : '点击概览上的开启按钮。此操作会开启系统代理和 TUN。'}</p>
      {:else if step === 'done'}
        <p>已确认两项接管均开启。网站能否访问，仍取决于当前网络和节点。</p>
      {:else if readError}
        <p>设置未改动。可重试读取，或关闭引导继续使用。</p>
      {/if}
    </div>
    {#if (step === 'add' || step === 'activate') && !inOverview && !inProfiles}
      <Button size="sm" onclick={() => store.openTab('profiles')}>前往配置管理</Button>
    {:else if step === 'kernel'}
      <Button size="sm" onclick={() => inKernel ? backToOverview() : store.openSettings('core')}>
        {inKernel ? '返回概览检查' : '前往内核设置'}
      </Button>
    {:else if step === 'connect' && !inOverview}
      <Button size="sm" onclick={backToOverview}>返回概览</Button>
    {:else if (step === 'connect' && !target && !guiState.isConnecting) || (readError && step === 'read')}
      <Button size="sm" variant="outline" disabled={checking} onclick={() => read(true)}>重新检查</Button>
    {:else if step === 'done'}
      <Button size="sm" onclick={closeGuide}>完成</Button>
    {/if}
  </aside>
{/if}

<style>
  .desktop-guide {
    position: fixed;
    z-index: 35;
    right: 16px;
    bottom: 16px;
    width: min(300px, calc(100vw - 32px));
    display: grid;
    gap: 8px;
    justify-items: start;
    padding: 12px 16px 16px;
    border: 1px solid var(--border);
    border-radius: 12px;
    background: var(--popover);
    color: var(--popover-foreground);
    box-shadow: var(--dialog-shadow);
  }
  .near-top { bottom: auto; top: 96px; }
  header { display: flex; width: 100%; align-items: center; justify-content: space-between; }
  header span, p { font-size: 12px; line-height: 18px; color: var(--muted-foreground); }
  h2 { font-size: 16px; line-height: 24px; font-weight: 600; }
  p { margin-top: 4px; }
  :global([data-desktop-guide-highlight]) { outline: 2px solid var(--ring) !important; outline-offset: 3px; }
</style>
