<script lang="ts" module>
  import type { Component } from 'svelte';
  const loadedPanels = new Map<string, Component>();
</script>

<script lang="ts">
  import { store, type SettingsSection } from '$lib/services/store.svelte';
  import { Spinner } from '$lib/components/ui/Spinner';
  import SectionWorkspace from '$lib/components/SectionWorkspace.svelte';
  import UiErrorBoundary from './UiErrorBoundary.svelte';

  let activeSection = $state(store.settingsSection);
  let ActivePanel = $state<Component | null>(loadedPanels.get(store.settingsSection) ?? null);
  let panelLoadError = $state<string | null>(null);

  const allSections: Array<{ id: SettingsSection; label: string }> = [
    { id: 'general', label: '应用' },
    { id: 'network', label: '网络' },
    { id: 'logs',    label: '日志' },
    { id: 'core',    label: '版本管理' },
    { id: 'dns',     label: '域名解析' },
    { id: 'tun',     label: '流量接管' },
    { id: 'config',  label: '高级配置' },
    { id: 'about',   label: '关于' },
  ];

  const sectionGroups: Record<SettingsSection, string> = {
    general: '客户端',
    network: '客户端',
    logs: '客户端',
    core: '内核',
    dns: '内核',
    tun: '内核',
    config: '内核',
    about: '其他',
  };

  const sections = $derived.by(() =>
    (store.uiMode === 'lite'
      ? allSections.filter((section) => section.id === activeSection || (section.id !== 'config' && section.id !== 'tun'))
      : allSections
    ).map((section) => ({ ...section, group: sectionGroups[section.id] })),
  );

  const panelLoaders: Record<SettingsSection, () => Promise<{ default: Component }>> = {
    general: () => import('$lib/components/settings/GeneralSettingsPanel.svelte'),
    network: () => import('$lib/components/settings/NetworkSettingsPanel.svelte'),
    core: () => import('$lib/components/settings/CoreConfigPanel.svelte'),
    tun: () => import('$lib/components/settings/TunSettingsPanel.svelte'),
    dns: () => import('$lib/components/settings/DnsSettingsPanel.svelte'),
    config: () => import('$lib/components/settings/ConfigEditorPanel.svelte'),
    logs: () => import('$lib/components/settings/LogsSettingsPanel.svelte'),
    about: () => import('$lib/components/settings/AboutPanel.svelte'),
  };

  $effect(() => {
    if (store.activeTab === 'settings') {
      activeSection = store.settingsSection;
    }
  });

  $effect(() => {
    const section = activeSection;

    panelLoadError = null;
    const cached = loadedPanels.get(section);
    if (cached) {
      ActivePanel = cached;
      return;
    }

    ActivePanel = null;
    void panelLoaders[section]()
      .then((module) => {
        loadedPanels.set(section, module.default);
        if (activeSection === section) ActivePanel = module.default;
      })
      .catch((error) => {
        if (activeSection === section) {
          panelLoadError = error instanceof Error ? error.message : String(error);
        }
      });
  });
</script>

<SectionWorkspace
  title="设置"
  items={sections}
  activeId={activeSection}
  onSelect={(id) => {
    activeSection = id as SettingsSection;
    store.settingsSection = activeSection;
  }}
>
  {#if panelLoadError}
    <div class="panel-loading error">设置页面加载失败：{panelLoadError}</div>
  {:else if ActivePanel}
    {#key activeSection}
      <UiErrorBoundary context={{ tab: 'settings', settingsSection: activeSection, uiMode: store.uiMode }}>
        <ActivePanel />
      </UiErrorBoundary>
    {/key}
  {:else}
    <div class="panel-loading"><Spinner size="sm" color="default" />正在加载…</div>
  {/if}
</SectionWorkspace>

<style>
  .panel-loading {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    color: var(--muted-foreground);
    font-size: 12px;
  }

  .panel-loading.error {
    color: var(--destructive);
    text-align: center;
    overflow-wrap: anywhere;
  }
</style>
