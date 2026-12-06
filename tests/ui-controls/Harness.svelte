<script lang="ts">
  import TitleBar from '$lib/components/TitleBar.svelte';
  import AppHeader from '$lib/components/AppHeader.svelte';
  import TabContent from '$lib/components/TabContent.svelte';
  import { store } from './tun-state.svelte';
  import DesktopGuideFixture from './DesktopGuideFixture.svelte';
  import LocalDataFixture from './LocalDataFixture.svelte';
  import FlowCloseFixture from './FlowCloseFixture.svelte';
  import PacketPaginationFixture from './PacketPaginationFixture.svelte';
  import DesktopDiagnosticExportFixture from './DesktopDiagnosticExportFixture.svelte';
  import WorkspaceFixture from './WorkspaceFixture.svelte';
  import PluginPageFixture from './PluginPageFixture.svelte';
  import NativeDocumentsFixture from './NativeDocumentsFixture.svelte';
  import ProfileRemovalFixture from './ProfileRemovalFixture.svelte';
  import ConnectionExportFixture from './ConnectionExportFixture.svelte';
  import MobileConfigurationFixture from "./MobileConfigurationFixture.svelte";
  import MobileNodesFixture from "./MobileNodesFixture.svelte";
  import EndpointsWorkspaceFixture from "./EndpointsWorkspaceFixture.svelte";
  import PluginsWorkspaceFixture from "./PluginsWorkspaceFixture.svelte";
  import CapabilitiesTab from '$lib/components/tabs/CapabilitiesTab.svelte';
  import PluginsTab from '$lib/components/tabs/PluginsTab.svelte';
  import ConnectionInspectorWorkspace from '$lib/components/tabs/ConnectionInspectorWorkspace.svelte';
  import NodesTab from '$lib/components/tabs/NodesTab.svelte';
  import DnsSettingsPanel from '$lib/components/settings/DnsSettingsPanel.svelte';
  import UrlTestSettingsPanel from '$lib/components/settings/UrlTestSettingsPanel.svelte';
  import RuntimeNetworkSettingsPanel from '$lib/components/settings/RuntimeNetworkSettingsPanel.svelte';
  import DiagnosticsPanel from '$lib/components/tabs/DiagnosticsPanel.svelte';
  import ModuleDiagnosticsFixture from './ModuleDiagnosticsFixture.svelte';
  import Toast from '$lib/components/Toast.svelte';
  import SettingsLogsFixture from './SettingsLogsFixture.svelte';
  import OverviewFixture from './OverviewFixture.svelte';
  import ModeOverviewFixture from './ModeOverviewFixture.svelte';
  import LocalProxyEndpointPanel from '$lib/components/settings/LocalProxyEndpointPanel.svelte';
  import CoreConfigPanel from '$lib/components/settings/CoreConfigPanel.svelte';
  import KernelVersionCard from '$lib/components/core/KernelVersionCard.svelte';
  import RulesTab from '$lib/components/tabs/RulesTab.svelte';
  import TunSettingsPanel from '$lib/components/settings/TunSettingsPanel.svelte';
  import ProfileMaterials from '$lib/components/configuration/ProfileMaterials.svelte';
  import SubscriptionSources from '$lib/components/configuration/SubscriptionSources.svelte';
  import ProfilesTab from '$lib/components/tabs/ProfilesTab.svelte';
  import SubscriptionsTab from '$lib/components/tabs/SubscriptionsTab.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Textarea } from '$lib/components/ui/textarea';
  import { Choice } from '$lib/components/ui/choice';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  import * as Dialog from '$lib/components/ui/dialog';
  import { sampleConnections } from './sample-connections';
  import { connectionObservations } from '$lib/features/observations/connections.svelte';
  import { Switch } from '$lib/components/ui/switch';
  import { onMount } from 'svelte';
  import { listenConfigurationSources } from '$lib/services/configuration-catalog-events';
  let dark = $state(new URLSearchParams(window.location.search).get('theme') === 'dark');
  let showDialog = $state(false);
  let saved = $state('');
  let choice = $state('0');
  let radio = $state('keep');
  let checked = $state(false);
  const selectedPanel = new URLSearchParams(window.location.search).get('panel');
  if (selectedPanel === 'connections-shell') {
    store.activeTab = 'connections';
    const empty = new URLSearchParams(window.location.search).has('empty');
    connectionObservations.apply({ type: 'snapshot', connections: empty ? [] : sampleConnections });
  }
  if (selectedPanel === 'diagnostics-shell') store.activeTab = 'debug';
  if (selectedPanel === 'profiles-shell') store.activeTab = 'profiles';
  const tunPanel = new URLSearchParams(window.location.search).get('panel') === 'tun';
  const options = Array.from({ length: 80 }, (_, index) => ({ value: String(index), label: `选项 ${index}` }));
  $effect(() => { document.documentElement.classList.toggle('dark', dark); });
  onMount(() => {
    let disposed = false; let stopSources: (() => void) | undefined;
    void listenConfigurationSources().then(stop => { if(disposed) stop(); else stopSources=stop; });
    const save = (event: Event) => { saved = JSON.stringify((event as CustomEvent).detail); };
    window.addEventListener('fixture-save', save);
    return () => { disposed=true; stopSources?.(); window.removeEventListener('fixture-save', save); };
  });
</script>

<div style="position:fixed;top:8px;left:0;right:0;z-index:9999"><Toast /></div>
{#if selectedPanel === 'diagnostics-shell' || selectedPanel === 'profiles-shell' || selectedPanel === 'connections-shell'}
  <div class="flex h-dvh flex-col overflow-hidden bg-background">
    <TitleBar />
    <div class="shrink-0 px-5 pt-2.5"><AppHeader /></div>
    <div class="mx-5 h-px shrink-0 bg-border opacity-50"></div>
    <div class="flex min-h-0 flex-1 flex-col overflow-hidden px-3 py-2 sm:px-5 sm:py-3.5"><TabContent tab={store.activeTab} /></div>
  </div>
{:else if selectedPanel === 'desktop-guide'}
  <DesktopGuideFixture />
{:else if selectedPanel === 'flow-close'}
  <FlowCloseFixture/>
{:else if selectedPanel === 'packet-pagination'}
  <PacketPaginationFixture />
{:else if selectedPanel === 'workspace'}
  <WorkspaceFixture />
{:else if selectedPanel === 'desktop-diagnostic-export'}
  <DesktopDiagnosticExportFixture />
{:else if selectedPanel === 'plugin-page'}
  <PluginPageFixture />
{:else if selectedPanel === 'native-documents'}
  <NativeDocumentsFixture />
{:else if selectedPanel === 'profile-removal'}
  <ProfileRemovalFixture />
{:else if selectedPanel === 'connection-export'}
  <ConnectionExportFixture />
{:else if selectedPanel === 'mobile-configuration'}
  <MobileConfigurationFixture />
{:else if selectedPanel === 'mobile-nodes'}
  <MobileNodesFixture />
{:else if selectedPanel === 'plugins-shell'}
  <div class="h-dvh overflow-hidden"><PluginsWorkspaceFixture /></div>
{:else if selectedPanel === 'endpoints-shell'}
  <div class="h-dvh overflow-hidden"><EndpointsWorkspaceFixture /></div>
  <output class="sr-only" aria-label="保存结果">{saved}</output>
{:else}
<main class="flex min-h-screen flex-col gap-4 p-4">
  <section class="flex flex-wrap items-center gap-3" aria-label="基础控件">
    <Button onclick={() => dark = !dark}>切换主题</Button>
    <Button variant="outline" onclick={() => showDialog = true}>更多选项</Button>
    <Button disabled>禁用操作</Button>
    <Input class="w-36" aria-label="测试数字" type="number" min={0} value={10} />
    <Input class="w-36" aria-label="禁用输入" disabled value="不可编辑" />
    <Textarea class="max-w-48" aria-label="多行文本" />
    <label class="flex items-center gap-2"><Choice bind:checked />保留来源</label>
    <label class="flex items-center gap-2"><Choice type="radio" name="delete-mode" checked={radio === 'keep'} onchange={() => radio = 'keep'} />保留配置</label>
    <label class="flex items-center gap-2"><Choice type="radio" name="delete-mode" checked={radio === 'remove'} onchange={() => radio = 'remove'} />删除配置</label>
    <Switch aria-label="测试开关" />
  </section>
  <div class="flex h-[650px] min-h-0 flex-col">
    {#if selectedPanel === 'local-data'}<LocalDataFixture />{:else if selectedPanel === 'capabilities'}<CapabilitiesTab />{:else if selectedPanel === 'plugins'}<PluginsTab />{:else if selectedPanel === 'connections'}<ConnectionInspectorWorkspace />{:else if selectedPanel === 'nodes'}<NodesTab />{:else if selectedPanel === 'dns'}<DnsSettingsPanel />{:else if selectedPanel === 'url-test'}<UrlTestSettingsPanel />{:else if selectedPanel === 'runtime-network'}<RuntimeNetworkSettingsPanel />{:else if selectedPanel === 'tools'}<DiagnosticsPanel />{:else if selectedPanel === 'modules'}<ModuleDiagnosticsFixture />{:else if selectedPanel === 'settings' || selectedPanel === 'logs'}<SettingsLogsFixture />{:else if selectedPanel === 'mode-overview'}<ModeOverviewFixture />{:else if selectedPanel === 'overview'}<OverviewFixture />{:else if selectedPanel === 'profiles'}{#if new URLSearchParams(window.location.search).get('fixture') === 'profile-editor' && !new URLSearchParams(window.location.search).get('mode')?.startsWith('unified')}<ProfileMaterials />{:else}<ProfilesTab />{/if}{:else if selectedPanel === 'subscriptions'}<SubscriptionSources />{:else if selectedPanel === 'endpoint'}<LocalProxyEndpointPanel />{:else if selectedPanel === 'kernel'}<CoreConfigPanel />{:else if selectedPanel === 'kernel-card'}<KernelVersionCard />{:else if tunPanel}<TunSettingsPanel />{:else}<RulesTab />{/if}
  </div>
  <output aria-label="保存结果">{saved}</output>
</main>
{/if}

<Dialog.Root bind:open={showDialog}>
  <Dialog.Content>
    <Dialog.Header><Dialog.Title>长菜单测试</Dialog.Title><Dialog.Description>只验证本地控件</Dialog.Description></Dialog.Header>
    <Dialog.Body><FieldSelect bind:value={choice} {options} aria-label="长菜单" /></Dialog.Body>
  </Dialog.Content>
</Dialog.Root>
