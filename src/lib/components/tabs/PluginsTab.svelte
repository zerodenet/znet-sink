<script lang="ts">
  import PluginIcon from './PluginIcon.svelte';
  import PluginJobStatus from './PluginJobStatus.svelte';
  import PluginUninstall from './PluginUninstall.svelte';
  import PluginCatalog from './PluginCatalog.svelte';
  import PluginPageFrame from './PluginPageFrame.svelte';
  import DraggableModal from '$lib/components/DraggableModal.svelte';
  import './plugins.css';
  import { Package, Store, History, Upload, Ellipsis, ArrowLeft, ArrowUpCircle, ExternalLink, LayoutGrid, List, Play, Plus, Puzzle, RefreshCw, Search, ShieldCheck, Square, Trash2 } from '@lucide/svelte';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { Input } from '$lib/components/ui/input';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  import { Switch } from '$lib/components/ui/switch';
  import { onMount } from 'svelte';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { open } from '@tauri-apps/plugin-dialog';
  import { openExternalUrl as openUrl } from '$lib/services/platform';
  import { Choice } from '$lib/components/ui/choice';
  import { Button } from '$lib/components/ui/button';
  import { getAppErrorInfo } from '$lib/services/core';
  import { pluginApi, readPluginUninstallObservations, type PluginComponent, type PluginInstallReview, type PluginPage, type PluginSnapshot, type PluginReview } from '$lib/services/plugins';
  import { canApprove, initialPermissionSelection, requiredPermissionSelection, selectedGrants, supportedPermissionSelection, permissionKey, permissionLabel } from '$lib/services/plugin-permissions';
  import * as toast from '$lib/services/toast.svelte';
  import { pluginNavigation, type PluginNavigationRequest } from '$lib/services/plugin-navigation.svelte';
  import { availablePluginUpdate, pluginChannelLabel, type PluginChannel } from '$lib/services/plugin-update-policy';
  import type { PluginListing, PluginRelease } from '$lib/services/plugins';

  type InstalledPlugin = {
    id: string;
    name: string;
    description: string;
    version: string;
    publisher: string;
    repository?: string;
    homepage?: string | null;
    documentation?: string | null;
    license?: string;
    surfaces: string[];
    pages: PluginPage[];
    components: PluginComponent[];
  };

  const INSTALLED_VIEW_MODE_KEY = 'znet-installed-plugins-view-mode';
  const RELEASE_CHANNEL_KEY = 'znet-plugin-release-channel';
  type ViewMode = 'card' | 'list';

  let installedQuery = $state('');
  let installedViewMode = $state<ViewMode>('list');
  let releaseChannel = $state<PluginChannel>('stable');
  let updateCandidates = $state<Record<string, PluginRelease>>({});
  let updateCheckError = $state('');
  let checkingUpdates = $state(false);
  let requestedUpdate = $state<{ pluginId: string; tag: string } | null>(null);
  let selectedPluginId = $state<string | null>(null);
  let initialRoute = $state<PluginNavigationRequest | null>(null);
  let detailSection = $state<'manage' | 'permissions' | 'about'>('manage');
  let supported = $state<boolean | null>(null);
  let panel = $state<HTMLDivElement | null>(null);
  let snapshot = $state<PluginSnapshot>({ checked: false, components: [], notices: [] });
  const installationAllowed = $derived(!snapshot.platform || snapshot.platform.externalInstallationAllowed);
  let busy = $state(false);
  let runningKey = $state<string | null>(null);
  let message = $state('');
  let error = $state('');
  let result = $state('');
  let resultTitle = $state('');
  let resultDescription = $state('');
  let permissionSelections = $state<Record<string, string[]>>({});
  let configurationDrafts = $state<Record<string, Record<string, string>>>({});
  let configurationReviews = $state<Record<string, PluginReview | undefined>>({});
  let configurationErrors = $state<Record<string, string>>({});
  let removeOpen = $state(false);
  let removePlugin = $state<InstalledPlugin | null>(null);
  let browsing = $state(false);
  let catalogBusy = $state(false);
  let installOpen = $state(false);
  let localInstallPath = $state('');
  let localInstallPlan = $state('');
  let localInstallSubmittedPlan = $state('');
  let localInstallReview = $state<PluginInstallReview | null>(null);
  let localInstallError = $state('');
  let localInstallInspection = $state('');
  let localInstallChecking = $state(false);
  let runGeneration = 0;
  let updateGeneration = 0;
  let alive = true;

  const allPlugins = $derived.by(() => {
    const groups = new Map<string, InstalledPlugin>();
    for (const component of snapshot.components) {
      const plugin = groups.get(component.plugin_id);
      if (plugin) {
        plugin.components.push(component);
        for (const surface of component.surfaces ?? []) if (!plugin.surfaces.includes(surface)) plugin.surfaces.push(surface);
        continue;
      }
      groups.set(component.plugin_id, {
        id: component.plugin_id,
        name: component.name,
        description: component.description?.trim() || '此插件尚未提供说明。',
        version: component.version,
        publisher: component.publisher,
        repository: component.repository,
        homepage: component.homepage,
        documentation: component.documentation,
        license: component.license,
        surfaces: [...(component.surfaces ?? [])],
        pages: (snapshot.pages ?? []).filter(page => page.plugin_id === component.plugin_id),
        components: [component],
      });
    }
    return [...groups.values()];
  });
  const installedPlugins = $derived(allPlugins.filter(plugin =>
    `${plugin.name} ${plugin.id} ${plugin.publisher} ${plugin.description}`.toLowerCase().includes(installedQuery.trim().toLowerCase())));
  const selectedPlugin = $derived(allPlugins.find(plugin => plugin.id === selectedPluginId) ?? null);
  const selectedManagementPage = $derived(selectedPlugin?.pages.find(page => page.kind === 'management') ?? null);
  let reloadGeneration = 0;

  async function reload(force = false) {
    const generation = ++reloadGeneration;
    const next = await pluginApi.snapshot();
    if (alive && generation === reloadGeneration && (force || selectedPluginId === null)) snapshot = next;
  }
  onMount(() => {
    alive = true;
    try { installedViewMode = localStorage.getItem(INSTALLED_VIEW_MODE_KEY) === 'card' ? 'card' : 'list'; }
    catch { installedViewMode = 'list'; }
    try {
      const savedChannel = localStorage.getItem(RELEASE_CHANNEL_KEY);
      releaseChannel = savedChannel === 'rc' || savedChannel === 'dev' ? savedChannel : 'stable';
    } catch { releaseChannel = 'stable'; }
    void pluginApi.supported().then(async value => { if (!alive) return; supported = value; if (value) { await reload(); void checkUpdates(); } })
      .catch(reason => { error = getAppErrorInfo(reason, '无法读取插件状态').message; });
    let unlisten: UnlistenFn | undefined;
    void listen('plugins:changed', () => {
      if (alive && document.visibilityState === 'visible') void reload(true).catch(() => {});
    }).then(stop => { if (alive) unlisten = stop; else stop(); }).catch(() => {});
    const timer = setInterval(() => {
      if (supported && selectedPluginId === null && document.visibilityState === 'visible' && panel?.getClientRects().length) void reload().catch(() => {});
    }, 3000);
    return () => {
      alive = false; runGeneration++; reloadGeneration++; updateGeneration++; clearInterval(timer); unlisten?.();
      const pending = localInstallPlan || localInstallSubmittedPlan;
      if (pending) void pluginApi.cancelNativePackage(pending).catch(() => {});
    };
  });
  function clearResult() {
    result = ''; resultTitle = ''; resultDescription = '';
  }

  function setInstalledViewMode(mode: ViewMode) {
    installedViewMode = mode;
    try { localStorage.setItem(INSTALLED_VIEW_MODE_KEY, mode); }
    catch { /* View preference persistence is best effort. */ }
  }
  function openInstallModal() {
    cancelLocalInstallReview();
    requestedUpdate = null;
    localInstallPath = '';
    localInstallReview = null;
    localInstallError = ''; localInstallInspection = '';
    installOpen = true;
  }
  async function checkUpdates(catalog?: PluginListing[], components = snapshot.components, notify = false) {
    const generation = ++updateGeneration;
    checkingUpdates = true;
    updateCheckError = '';
    updateCandidates = {};
    try {
      const listings = catalog ?? await pluginApi.catalog();
      const registered = new Set(listings.map(listing => listing.id));
      const versions = new Map(components.map(component => [component.plugin_id, component.version]));
      const ids = [...versions.keys()].filter(id => registered.has(id));
      const checked = await Promise.allSettled(ids.map(id => pluginApi.releases(id)));
      const found: Record<string, PluginRelease> = {};
      let unavailable = 0;
      for (const [index, outcome] of checked.entries()) {
        if (outcome.status === 'rejected') { unavailable++; continue; }
        const candidate = availablePluginUpdate(versions.get(ids[index])!, outcome.value, releaseChannel);
        if (candidate) found[ids[index]] = candidate;
      }
      if (!alive || generation !== updateGeneration) return;
      updateCandidates = found;
      if (notify) {
        const unpublished = versions.size - ids.length;
        const result = Object.keys(found).length ? `${Object.keys(found).length} 个有更新` : '没有发现适用更新';
        const summary = unavailable
          ? `已按${pluginChannelLabel[releaseChannel]}检查 ${ids.length - unavailable} 个插件：${result}；${unavailable} 个发行信息暂不可用${unpublished ? `；${unpublished} 个未在市场登记` : ''}。`
          : `已按${pluginChannelLabel[releaseChannel]}检查 ${versions.size} 个已安装插件：${result}${unpublished ? `；${unpublished} 个未在市场登记` : ''}。`;
        toast.info(summary);
      }
    } catch (reason) {
      if (alive && generation === updateGeneration) updateCheckError = `市场不可用，暂时无法判断插件更新：${getAppErrorInfo(reason, '检查失败').message}`;
    } finally { if (alive && generation === updateGeneration) checkingUpdates = false; }
  }
  async function refreshInstalled() {
    busy = true; error = ''; message = '';
    try {
      const next = await pluginApi.refresh();
      snapshot = next;
      await checkUpdates(undefined, next.components, true);
    } catch (reason) {
      updateCandidates = {};
      updateCheckError = `检查已安装插件失败：${getAppErrorInfo(reason, '检查失败').message}`;
    } finally { busy = false; }
  }
  function selectReleaseChannel(value: string) {
    if (value !== 'stable' && value !== 'rc' && value !== 'dev') return;
    releaseChannel = value;
    try { localStorage.setItem(RELEASE_CHANNEL_KEY, value); } catch { /* Preference is best effort. */ }
    void checkUpdates();
  }
  function openUpdate(pluginId: string, tag: string) {
    requestedUpdate = { pluginId, tag };
    localInstallReview = null;
    installOpen = true;
  }
  function manageInstalled(id: string) {
    const plugin = allPlugins.find(item => item.id === id);
    if (!plugin) return;
    installOpen = false;
    openDetails(plugin);
  }
  function installationFinished(next: PluginSnapshot, review: PluginInstallReview) {
    snapshot = next;
    browsing = false;
    installOpen = false;
    requestedUpdate = null;
    localInstallError = ''; localInstallInspection = '';
    const requiresAuthorization = review.first_install || !review.current_version || review.added_permissions.length > 0
      || next.components.some(component => component.plugin_id === review.plugin_id && !component.enabled
        && component.permissions.some(permission => permission.required && !permission.granted));
    const notice = requiresAuthorization
      ? `${review.first_install || !review.current_version ? '插件包已安装' : '安装包已更新'}，运行权限尚未确认。请检查权限后启用插件。`
      : next.components.some(component => component.plugin_id === review.plugin_id && component.enabled)
        ? '插件已更新，原有启用状态和权限已保留。'
        : '插件已更新，仍保持原来的停用状态。';
    message = '';
    error = '';
    toast.success(notice);
    void checkUpdates(undefined, next.components);
  }
  async function action(work: () => Promise<PluginSnapshot>, success: string): Promise<boolean> {
    busy = true; error = ''; message = ''; clearResult();
    try { snapshot = await work(); message = success; return true; }
    catch (reason) { error = getAppErrorInfo(reason, '插件操作失败').message; await reload(true).catch(() => {}); return false; }
    finally { busy = false; }
  }
  async function installLocal() {
    if (busy || catalogBusy || !installationAllowed || runningKey !== null) return;
    busy = true;
    try {
      if (snapshot.platform) {
        busy = true; error = ''; message = ''; localInstallError = ''; localInstallInspection = '';
        const selection = await pluginApi.pickNativePackage();
        if (!alive) {
          if (selection) void pluginApi.cancelNativePackage(selection.plan_id).catch(() => {});
          return;
        }
        if (selection) {
          localInstallPlan = selection.plan_id;
          localInstallReview = selection.review;
        }
        return;
      }
      const path = await open({ title: '选择插件包', multiple: false, directory: false, filters: [{ name: 'ZNet Sink 插件', extensions: ['zspkg'] }] });
      if (typeof path !== 'string') return;
      busy = true; error = ''; message = ''; localInstallError = ''; localInstallInspection = '';
      const review = await pluginApi.previewInstall(path);
      if (!alive) return;
      if (review.requires_approval) {
        localInstallPath = path;
        localInstallReview = review;
        return;
      }
      const installed = await pluginApi.install(path);
      if (!alive) return;
      installationFinished(installed, review);
    } catch (reason) {
      if (!alive) return;
      localInstallError = getAppErrorInfo(reason, '本地插件预检失败').message;
      toast.error(localInstallError);
    }
    finally { busy = false; }
  }
  function cancelLocalInstallReview() {
    if (busy) return;
    const pending = localInstallPlan || localInstallSubmittedPlan;
    if (pending) void pluginApi.cancelNativePackage(pending).catch(() => {});
    localInstallPlan = ''; localInstallSubmittedPlan = '';
    localInstallPath = '';
    localInstallReview = null;
    localInstallError = ''; localInstallInspection = '';
  }
  async function confirmLocalUpgrade() {
    const review = localInstallReview;
    const selectedPath = localInstallPath;
    if (!review || busy || (!selectedPath && !localInstallPlan)) return;
    busy = true; error = ''; message = ''; localInstallError = ''; localInstallInspection = '';
    const nativePlan = localInstallPlan;
    if (nativePlan) {
      localInstallSubmittedPlan = nativePlan; // Retained for cancellation only if IPC never reached the host.
      localInstallPlan = '';
    }
    try {
      const next = nativePlan
        ? await pluginApi.confirmNativePackage(nativePlan, review.candidate_digest)
        : await pluginApi.install(selectedPath, review.candidate_digest);
      if (!alive) return;
      installationFinished(next, review);
      localInstallSubmittedPlan = '';
      localInstallPath = '';
      localInstallPlan = '';
      localInstallReview = null;
    } catch (reason) {
      if (!alive) return;
      localInstallError = getAppErrorInfo(reason, '本地插件安装失败').message;
      toast.error(localInstallError);
    }
    finally { busy = false; }
  }
  async function inspectLocalInstallation() {
    const review = localInstallReview;
    if (!review || busy || localInstallPlan || localInstallPath) return;
    busy = true; localInstallChecking = true; localInstallInspection = '';
    try {
      const value = await pluginApi.inspectNativePackage(review);
      if (!alive || localInstallReview !== review) return;
      localInstallError = '';
      localInstallInspection = value.state === 'matching'
        ? `已核对安装材料：版本 ${value.installedVersion ?? '—'}、摘要和发布者与原审阅一致。启用和运行权限仍单独确认。`
        : value.state === 'different'
          ? `当前安装版本为 ${value.installedVersion ?? '—'}，与原审阅材料不同；不会替换或重放安装。`
          : '当前未安装此插件。本次确认不会重放；可返回市场重新选择和审阅。';
    } catch (reason) {
      if (alive && localInstallReview === review) localInstallError = getAppErrorInfo(reason, '安装状态仍未确认，不会重放安装').message;
    } finally { busy = false; localInstallChecking = false; }
  }
  function componentKey(component: PluginComponent) {
    return component.review?.key ?? `${component.plugin_id}/${component.component_id}`;
  }
  function loadConfigurationDraft(component: PluginComponent) {
    const key = componentKey(component);
    configurationDrafts = { ...configurationDrafts, [key]: { ...component.configuration?.values } };
    configurationReviews = { ...configurationReviews, [key]: component.review ? $state.snapshot(component.review) : undefined };
    configurationErrors = { ...configurationErrors, [key]: '' };
  }
  function openDetails(plugin: InstalledPlugin, tab: typeof detailSection = 'manage', route: PluginNavigationRequest | null = null) {
    reloadGeneration++;
    browsing = false;
    selectedPluginId = plugin.id;
    initialRoute = route;
    const needsEnable = plugin.pages.some(page => page.kind === 'management')
      && !pluginEnabled(plugin) && !plugin.components.some(component => component.configuration?.configured === false);
    detailSection = tab === 'manage' && needsEnable ? 'permissions' : tab;
    permissionSelections = Object.fromEntries(plugin.components.map(component => [componentKey(component), initialPermissionSelection(component)]));
    configurationDrafts = Object.fromEntries(plugin.components.filter(component => component.configuration).map(component => [componentKey(component), { ...component.configuration!.values }]));
    configurationReviews = Object.fromEntries(plugin.components.map(component => [componentKey(component), component.review ? $state.snapshot(component.review) : undefined]));
    configurationErrors = {};
    message = ''; error = ''; clearResult();
  }
  async function uninstallChanged() {
    const next=await readPluginUninstallObservations();
    if(!alive || !next)return;
    snapshot=next;
    if(selectedPluginId && !next.components.some(component=>component.plugin_id===selectedPluginId))selectedPluginId=null;
  }
  function closeDetails() {
    selectedPluginId = null;
    initialRoute = null;
    message = ''; error = ''; clearResult();
    void reload().catch(() => {});
  }

  $effect(() => {
    const request = pluginNavigation.pending;
    if (!request || !snapshot.checked || busy || catalogBusy || installOpen || localInstallReview) return;
    const plugin = allPlugins.find(value => value.id === request.pluginId);
    if (!plugin || !plugin.pages.some(page => page.id === request.pageId)) return;
    openDetails(plugin, 'manage', request);
    pluginNavigation.clear(request.token);
  });
  function pluginEnabled(plugin: InstalledPlugin) {
    return plugin.components.some(component => component.enabled || component.running || runningKey === component.review?.key);
  }
  function pluginStatus(plugin: InstalledPlugin) {
    if (plugin.components.every(component => !!component.blocked)) return '暂不可用';
    if (plugin.components.some(component => component.configuration?.configured === false)) return '待配置';
    if (plugin.components.some(component => component.permission_review_required)) return '待确认权限';
    const count = plugin.components.filter(component => component.enabled || component.running).length;
    if (!count) return '未启用';
    return count === plugin.components.length ? '已启用' : '部分启用';
  }
  function pluginStatusTone(plugin: InstalledPlugin): 'active' | 'pending' | 'blocked' | 'inactive' {
    if (plugin.components.every(component => !!component.blocked)) return 'blocked';
    if (plugin.components.some(component => component.configuration?.configured === false || component.permission_review_required)) return 'pending';
    return plugin.components.some(component => component.enabled || component.running) ? 'active' : 'inactive';
  }
  async function togglePlugin(plugin: InstalledPlugin, checked: boolean) {
    if (checked) {
      openDetails(plugin, plugin.components.some(component => component.configuration?.configured === false) ? 'manage' : 'permissions');
      message = '请在详情页检查配置和权限后启用插件';
      return;
    }
    busy = true; error = ''; message = ''; clearResult(); ++runGeneration;
    try {
      let next = snapshot;
      for (const component of plugin.components) {
        if (component.review && (component.enabled || component.running)) next = await pluginApi.stop(component.review.key, component.review);
      }
      snapshot = next;
      if (selectedPluginId) message = '插件已停用；已批准权限会在下次启用时继续使用';
      else toast.info('插件已停用；已批准权限会在下次启用时继续使用');
    } catch (reason) { error = getAppErrorInfo(reason, '停用失败').message; await reload(true).catch(() => {}); }
    finally { busy = false; }
  }
  function changePermission(component: PluginComponent, key: string, checked: boolean) {
    const id = componentKey(component);
    const current = permissionSelections[id] ?? [];
    permissionSelections = { ...permissionSelections, [id]: checked ? [...current.filter(value => value !== key), key] : current.filter(value => value !== key) };
  }
  function setPermissionSelection(component: PluginComponent, selection: 'required' | 'all') {
    const id = componentKey(component);
    permissionSelections = {
      ...permissionSelections,
      [id]: selection === 'all' ? supportedPermissionSelection(component) : requiredPermissionSelection(component),
    };
  }
  function openPermissionGuide(pluginId: string) {
    const components = snapshot.components.filter(component => component.plugin_id === pluginId);
    reloadGeneration++;
    selectedPluginId = pluginId;
    initialRoute = null;
    detailSection = 'permissions';
    permissionSelections = Object.fromEntries(components.map(component => [componentKey(component), initialPermissionSelection(component)]));
    configurationDrafts = Object.fromEntries(components.filter(component => component.configuration).map(component => [componentKey(component), { ...component.configuration!.values }]));
    configurationReviews = Object.fromEntries(components.map(component => [componentKey(component), component.review ? $state.snapshot(component.review) : undefined]));
    configurationErrors = {};
    clearResult();
  }
  async function approve(component: PluginComponent) {
    if (!component.review) return;
    const selected = permissionSelections[componentKey(component)] ?? [];
    if (!canApprove(component, selected)) return;
    await action(() => pluginApi.authorize(component.review!, selectedGrants(component, selected)), '组件已启用');
  }
  async function run(component: PluginComponent) {
    if (!component.review) return;
    const generation = ++runGeneration;
    runningKey = component.review.key; error = ''; message = ''; clearResult();
    try {
      const value = await pluginApi.run(component.review);
      if (generation === runGeneration && alive) {
        result = JSON.stringify(value, null, 2) ?? 'null';
        resultTitle = '插件操作完成';
        resultDescription = '可展开查看插件返回的结果。';
        message = resultTitle;
      }
    } catch (reason) {
      if (generation === runGeneration && alive) error = getAppErrorInfo(reason, '运行失败').message;
    } finally { if (alive) { runningKey = null; await reload(true).catch(() => {}); } }
  }
  async function stop(component: PluginComponent) {
    if (busy || !component.review) return;
    ++runGeneration;
    busy = true;
    error = '';
    message = '';
    try {
      snapshot = await pluginApi.stop(component.review.key, component.review);
      if (!alive) return;
      clearResult();
      message = '组件已停用；已批准权限仍然保留';
    } catch (reason) {
      if (!alive) return;
      error = getAppErrorInfo(reason, '停用失败').message;
      await reload(true).catch(() => {});
    } finally {
      if (alive) busy = false;
    }
  }
  async function revokePermissions(component: PluginComponent) {
    if (!component.review) return;
    ++runGeneration;
    await action(() => pluginApi.revokePermissions(component.review!.key, component.review!), '组件权限已撤销');
    const key = componentKey(component);
    permissionSelections = { ...permissionSelections, [key]: [] };
  }
  function configurationValid(component: PluginComponent, values: Record<string, string>) {
    if (!component.configuration) return false;
    return component.configuration.schema.fields.every(field => {
      const value = values[field.id] ?? field.default ?? '';
      if (field.required && !value) return false;
      if (field.kind === 'select') return !value || field.options.some(option => option.value === value);
      if (field.kind === 'https_origin' && value) {
        try {
          const url = new URL(value);
          return url.protocol === 'https:' && !url.username && !url.password && url.pathname === '/' && !url.search && !url.hash;
        } catch { return false; }
      }
      if (field.kind === 'https_origin_list' && value) {
        try {
          const origins = JSON.parse(value);
          return Array.isArray(origins) && origins.length <= 16
            && new Set(origins).size === origins.length
            && origins.every(origin => {
              if (typeof origin !== 'string') return false;
              const url = new URL(origin);
              return url.protocol === 'https:' && !url.username && !url.password && url.pathname === '/' && !url.search && !url.hash;
            });
        } catch { return false; }
      }
      return value.length <= 2048;
    });
  }
  async function saveConfiguration(component: PluginComponent) {
    if (!component.review) return;
    const key = componentKey(component);
    const review = configurationReviews[key];
    if (!review) return;
    const values = configurationDrafts[key] ?? {};
    if (!configurationValid(component, values)) return;
    busy = true; configurationErrors = { ...configurationErrors, [key]: '' }; message = ''; error = ''; clearResult();
    try {
      snapshot = await pluginApi.configure(review.key, $state.snapshot(values), review);
      const confirmed = snapshot.components.find(candidate => componentKey(candidate) === key);
      if (confirmed) loadConfigurationDraft(confirmed);
      message = component.enabled ? '配置已保存，组件已按新配置恢复' : '配置已保存';
    } catch (reason) {
      configurationErrors = { ...configurationErrors, [key]: getAppErrorInfo(reason, '保存插件配置失败').message };
    } finally { busy = false; }
  }
  async function openExternal(url?: string | null) {
    if (!url) return;
    try { await openUrl(url); }
    catch (reason) { error = getAppErrorInfo(reason, '无法打开链接').message; }
  }
</script>

<div class="desk-card plugins-panel animate-fade-in" bind:this={panel}>
  {#if snapshot.platform}
    <div class="plugin-authorization-notice" role="status" aria-label="原生插件宿主">
      <span>{snapshot.platform.reason ?? '受限解释器已就绪；不提供原生崩溃或进程隔离。'}{#if snapshot.platform.target} · {snapshot.platform.target.os} / {snapshot.platform.target.arch} / {snapshot.platform.target.device}{/if}</span>
      {#if snapshot.platform.taskScheduling}<span>{snapshot.platform.taskScheduling.reason}</span>{/if}
      {#if snapshot.platform.state === 'unavailable'}<Button variant="outline" onclick={async () => { try { snapshot = await pluginApi.recheckHost(); } catch (cause) { error = getAppErrorInfo(cause, '宿主重新核对未确认').message; } }}>重新核对宿主</Button>{/if}
    </div>
  {/if}
  {#if snapshot.platform?.taskScheduling?.mode === 'android-job-scheduler'}<PluginJobStatus />{/if}
  <div class="plugin-workspace">
  {#if !selectedPlugin && supported}
    <nav class="plugin-library" aria-label="插件中心">
      <h2><Puzzle size={19} />插件</h2>
      <Button variant={browsing ? 'ghost' : 'secondary'} size="sm" aria-current={browsing ? undefined : 'page'} disabled={catalogBusy || busy} onclick={() => { browsing = false; requestedUpdate = null; }}><Package size={16} />已安装</Button>
      <Button variant={browsing ? 'secondary' : 'ghost'} size="sm" aria-current={browsing ? 'page' : undefined} disabled={!installationAllowed || catalogBusy || busy} onclick={() => { if (!browsing) { cancelLocalInstallReview(); requestedUpdate = null; browsing = true; } }}><Store size={16} />插件市场</Button>
      <div class="plugin-library-fill"></div>
      {#if !browsing}
        <Button variant="ghost" size="sm" class="local-package" disabled={!installationAllowed || busy || runningKey !== null} onclick={installLocal}><Upload size={15} />本地安装</Button>
      {/if}
      <Button variant="ghost" size="sm" disabled={catalogBusy || busy} onclick={() => { removePlugin = null; removeOpen = true; }}><History size={15} />卸载记录</Button>
    </nav>
  {/if}
  <div class="plugin-pane">
  {#if selectedPlugin}
    <div class="plugins-detail-header">
      <Button variant="ghost" size="sm" aria-label="返回已安装插件" onclick={closeDetails}><ArrowLeft size={15} />所有插件</Button>
      <PluginIcon png={selectedPlugin.components[0].icon_png} size={23} />
      <strong title={selectedPlugin.name}>{selectedPlugin.name}</strong>
      <div class="plugin-detail-toolbar">
        <SegmentedControl.Root value={detailSection} onValueChange={(value) => { detailSection = value as typeof detailSection; error = ''; }} aria-label="插件详情">
          <SegmentedControl.Item value="manage">{selectedManagementPage ? '打开插件' : '管理'}</SegmentedControl.Item>
          <SegmentedControl.Item value="permissions">权限</SegmentedControl.Item>
          <SegmentedControl.Item value="about">关于</SegmentedControl.Item>
        </SegmentedControl.Root>
      </div>
    </div>
  {:else if !browsing}
    <div class="plugins-header">
      <div class="plugins-title-group">
        <h2>已安装插件</h2>
        {#if supported}
          <span class="plugins-count-badge">{allPlugins.length}</span>
        {/if}
      </div>
      <div class="plugins-header-actions">
        {#if supported && (allPlugins.length > 0 || installedQuery.trim())}
          <div class="plugins-search"><Search size={14} aria-hidden="true" /><Input class="pl-8" aria-label="搜索已安装插件" placeholder="搜索已安装插件…" bind:value={installedQuery} oninput={() => { updateCheckError = ''; }} /></div>
          {#if allPlugins.length}
            <SegmentedControl.Root value={installedViewMode} onValueChange={(value) => setInstalledViewMode(value as ViewMode)} aria-label="已安装插件显示方式">
              <SegmentedControl.Item value="card" size="icon" title="卡片视图" aria-label="卡片视图"><LayoutGrid class="h-3.5 w-3.5" /></SegmentedControl.Item>
              <SegmentedControl.Item value="list" size="icon" title="列表视图" aria-label="列表视图"><List class="h-3.5 w-3.5" /></SegmentedControl.Item>
            </SegmentedControl.Root>
          {/if}
          <span class="plugins-header-divider" aria-hidden="true"></span>
        {/if}
        {#if supported}
          <Button variant="outline" size="sm" aria-label="检查已安装插件" disabled={busy || checkingUpdates || runningKey !== null} onclick={refreshInstalled}>
            <RefreshCw size={13} class={busy || checkingUpdates ? 'animate-spin' : ''} />检查更新
          </Button>
          <Button size="sm" disabled={busy || runningKey !== null || !installationAllowed} onclick={openInstallModal}><Plus size={14} />安装插件</Button>
        {/if}
      </div>
    </div>
  {/if}

  {#if supported === null}<div class="plugins-empty" role="status">正在读取插件状态…</div>
  {:else if !supported}<div class="plugins-empty"><Puzzle size={28} />当前设备尚未开放插件运行。</div>
  {:else if snapshot.platform && (snapshot.platform.state === 'starting' || snapshot.platform.state === 'unavailable')}<div class="plugins-empty" role="status">原生设备身份尚未核对，暂不将缓存或空列表视为当前安装结果。</div>
  {:else if selectedPlugin}
    <div class="plugins-detail-scroll" class:plugin-management-active={detailSection === 'manage' && !!selectedManagementPage}>
      {#if updateCandidates[selectedPlugin.id]}
        <div class="plugin-update-banner" role="status"><ArrowUpCircle size={17} /><span>可更新至 {updateCandidates[selectedPlugin.id].tag_name}（{pluginChannelLabel[releaseChannel]}）</span><Button size="sm" onclick={() => openUpdate(selectedPlugin.id, updateCandidates[selectedPlugin.id].tag_name)}>查看更新</Button></div>
      {/if}
      {#if selectedPlugin.components.some(component => component.permission_review_required)}
        <div class="plugin-authorization-notice" role="status"><ShieldCheck size={16} class="plugin-notice-icon" /><span>新版插件已安装，但新增或必需的运行权限尚未确认，因此暂未启用。</span><Button variant="outline" size="sm" onclick={() => { detailSection = 'permissions'; }}>检查权限</Button></div>
      {/if}
      {#if detailSection === 'permissions' || !selectedManagementPage}
        <div class="plugin-permission-header">
          <h3>{detailSection === 'permissions' ? '插件权限' : selectedPlugin.name}</h3>
          <label class="plugin-master-switch"><strong>{pluginStatus(selectedPlugin)}</strong><Switch size="sm" checked={pluginEnabled(selectedPlugin)} disabled={busy || runningKey !== null || !snapshot.checked} onCheckedChange={(checked) => void togglePlugin(selectedPlugin, checked)} aria-label={pluginEnabled(selectedPlugin) ? '停用插件' : '启用插件'} /></label>
        </div>
      {/if}
      {#if detailSection === 'manage'}
        {#if selectedManagementPage}
          <div class="plugin-management-surface">
            <PluginPageFrame pluginId={selectedPlugin.id} pageId={selectedManagementPage.id} title={selectedManagementPage.title} components={selectedPlugin.components} {initialRoute} onSnapshot={(value) => { snapshot = value; }} />
          </div>
        {:else}
          <section class="plugin-detail-section"><div class="plugin-section-heading"><div><h3>基础配置与诊断</h3><p>此版本没有提供独立管理页面。这里仅保留宿主声明式配置和开发诊断。</p></div></div></section>
          {#each selectedPlugin.components as component (componentKey(component))}
            <section class="plugin-detail-section">
              <div class="plugin-section-heading"><div><h3>{component.component_id}</h3></div><span class="plugin-status" class:authorized={component.enabled && !component.blocked} class:blocked={!!component.blocked}>{component.blocked ? '暂不可用' : component.configuration?.configured === false ? '待配置' : component.enabled ? '已启用' : '未启用'}</span></div>
              {#if component.blocked}<p class="plugins-error">{component.blocked}</p>{/if}
              {#if component.configuration}
                <div class="plugin-configuration-grid">
                  <div class="plugin-configuration-intro"><strong>{component.configuration.schema.title}</strong>{#if component.configuration.schema.description}<p>{component.configuration.schema.description}</p>{/if}</div>
                  {#each component.configuration.schema.fields as field (field.id)}
                    <label class="configuration-field">
                      <span>{field.label}{field.required ? ' *' : ''}</span>
                      {#if field.kind === 'select'}
                        <FieldSelect disabled={busy} aria-label={field.label} value={configurationDrafts[componentKey(component)]?.[field.id] ?? field.default ?? ''} onValueChange={(value) => { configurationDrafts = { ...configurationDrafts, [componentKey(component)]: { ...(configurationDrafts[componentKey(component)] ?? {}), [field.id]: value } }; }} options={field.options} />
                      {:else}
                        <Input disabled={busy} aria-label={field.label} type={field.kind === 'https_origin' ? 'url' : 'text'} value={configurationDrafts[componentKey(component)]?.[field.id] ?? field.default ?? ''} oninput={(event) => { configurationDrafts = { ...configurationDrafts, [componentKey(component)]: { ...(configurationDrafts[componentKey(component)] ?? {}), [field.id]: event.currentTarget.value } }; }} placeholder={field.kind === 'https_origin' ? 'https://panel.example.com' : field.kind === 'https_origin_list' ? '["https://panel.example.com"]' : ''} />
                      {/if}
                      {#if field.description}<small>{field.description}</small>{/if}
                    </label>
                  {/each}
                  {#if configurationErrors[componentKey(component)]}<p class="plugins-error" role="alert">{configurationErrors[componentKey(component)]}</p>{/if}
                  <div class="plugin-section-actions"><Button size="sm" disabled={busy || !configurationValid(component, configurationDrafts[componentKey(component)] ?? {})} onclick={() => saveConfiguration(component)}>保存配置</Button><Button size="sm" variant="outline" disabled={busy} onclick={() => loadConfigurationDraft(component)}>放弃草稿并重新载入</Button></div>
                </div>
              {/if}
              <details class="plugin-diagnostics"><summary>开发诊断</summary><div class="plugin-section-actions">{#if component.enabled}<Button size="sm" variant="outline" disabled={busy} onclick={() => stop(component)}><Square size={14} />停用组件</Button>{/if}<Button size="sm" disabled={busy || runningKey !== null || !component.enabled || !!component.blocked} onclick={() => run(component)}><Play size={14} />运行诊断</Button></div>{#if result}<div class="plugins-result" role="status"><strong>{resultTitle}</strong><p>{resultDescription}</p><details><summary>查看技术结果</summary><pre>{result}</pre></details></div>{/if}</details>
            </section>
          {/each}
        {/if}
      {:else if detailSection === 'permissions'}
        <section class="plugin-detail-section">
          <div class="plugin-section-heading"><div><h3>访问权限</h3><p>权限名称、访问范围和授权状态由客户端固定展示，插件不能修改或隐藏。</p></div></div>
          {#if selectedPlugin.components.some(component => component.permission_review_required || !component.enabled && component.permissions.some(permission => permission.required))}
            <p class="plugins-notice">启用组件前需要确认权限。必需权限已预选；你可以直接启用，也可以一键选择全部可用权限。</p>
          {/if}
          {#each selectedPlugin.components as component (componentKey(component))}
            <div class="plugin-permission-group">
              <div class="plugin-section-heading"><div><strong>{component.component_id}</strong><p>批准结果由客户端持久化；新增权限或扩大范围时必须重新确认。</p></div><span class="plugin-status" class:authorized={component.enabled}>{component.enabled ? '已启用' : component.permissions.some(permission => permission.granted) ? '已停用' : '未授权'}</span></div>
              {#if component.permissions.some(permission => permission.supported)}
                <div class="plugin-permission-tools">
                  <span>已选择 {(permissionSelections[componentKey(component)] ?? []).length} / {component.permissions.filter(permission => permission.supported).length} 项</span>
                  <div>
                    <Button size="sm" variant="ghost" disabled={busy || component.enabled} onclick={() => setPermissionSelection(component, 'required')}>仅选必需</Button>
                    <Button size="sm" variant="outline" disabled={busy || component.enabled} onclick={() => setPermissionSelection(component, 'all')}>全选可用权限</Button>
                  </div>
                </div>
              {/if}
              {#each component.permissions as permission}
                <label class="permission-row"><Choice checked={(permissionSelections[componentKey(component)] ?? []).includes(permissionKey(permission.request))} onchange={(event) => changePermission(component, permissionKey(permission.request), event.currentTarget.checked)} disabled={!permission.supported || component.enabled} /><span>{permissionLabel(permission.request.capability)}{permission.required ? '（必需）' : '（可选）'}<small>{permission.request.scope === 'self' ? '仅此插件的身份信息' : permission.request.scope}{permission.supported ? '' : ` · ${permission.unsupported_reason ?? '暂不可用'}`}</small></span></label>
              {/each}
              {#if component.permissions.length === 0}<p class="plugin-muted-block">此组件没有申请宿主访问权限。</p>{/if}
              <div class="plugin-section-actions">{#if component.permissions.some(permission => permission.granted)}<Button size="sm" variant="ghost" disabled={busy} onclick={() => revokePermissions(component)}>撤销已批准权限</Button>{/if}{#if component.enabled}<Button size="sm" variant="outline" disabled={busy} onclick={() => stop(component)}><Square size={14} />停用组件</Button>{:else}<Button size="sm" disabled={busy || !canApprove(component, permissionSelections[componentKey(component)] ?? [])} onclick={() => approve(component)}><ShieldCheck size={14} />允许并启用</Button>{/if}</div>
            </div>
          {/each}
        </section>
      {:else}
        <section class="plugin-detail-section plugin-about">
          <div class="plugin-about-summary">
            <div class="plugin-icon"><Puzzle size={18} /></div>
            <div class="plugin-about-identity">
              <div class="plugin-title-row"><h3>{selectedPlugin.name}</h3><span class="plugin-detail-version" title={selectedPlugin.version}>{selectedPlugin.version}</span></div>
              <p>{selectedPlugin.description}</p>
            </div>
          </div>
          <dl><div><dt>插件 ID</dt><dd title={selectedPlugin.id}>{selectedPlugin.id}</dd></div><div><dt>发布者</dt><dd>{selectedPlugin.publisher}</dd></div>{#if selectedPlugin.license}<div><dt>许可证</dt><dd>{selectedPlugin.license}</dd></div>{/if}<div><dt>组件</dt><dd>{selectedPlugin.components.map(component => component.component_id).join('、')}</dd></div></dl>
          <div class="plugin-about-links">{#if selectedPlugin.repository}<Button variant="outline" size="sm" onclick={() => openExternal(selectedPlugin.repository)}><ExternalLink size={14} />代码仓库</Button>{/if}{#if selectedPlugin.documentation}<Button variant="outline" size="sm" onclick={() => openExternal(selectedPlugin.documentation)}><ExternalLink size={14} />使用文档</Button>{/if}{#if selectedPlugin.homepage}<Button variant="outline" size="sm" onclick={() => openExternal(selectedPlugin.homepage)}><ExternalLink size={14} />主页</Button>{/if}</div>
          <div class="plugin-danger-zone"><div><strong>卸载插件</strong><p>卸载前可先查看将清理的内容和保留的用户数据。</p></div><Button variant="destructive" size="sm" disabled={busy || runningKey !== null} onclick={() => { removePlugin = selectedPlugin; removeOpen = true; }}><Trash2 size={14} />卸载</Button></div>
        </section>
      {/if}
    </div>
  {:else if browsing}
    <section class="plugin-market-pane" aria-label="插件市场">
      {#if localInstallError && !localInstallReview}<p class="plugins-error" role="alert">{localInstallError}</p>{/if}
      {@render catalogView()}
    </section>
  {:else}
    <div class="plugins-scroll">
      {#if localInstallError && !installOpen && !localInstallReview}<p class="plugins-error" role="alert">{localInstallError}</p>{/if}
      {#if updateCheckError}<p class="plugins-notice plugins-error" role="alert">{updateCheckError}</p>{/if}
      {#if error}<p class="plugins-notice plugins-error" role="alert">{error}</p>{/if}
      {#if !snapshot.checked}<p class="plugins-notice">请先检查插件登记，再确认访问权限。</p>{/if}
      {#each snapshot.notices as notice}<p class="plugins-notice">{notice}</p>{/each}
      {#if allPlugins.length === 0}
        <div class="plugins-empty"><Puzzle size={28} /><strong>{snapshot.checked ? '还没有已安装的插件' : '安装状态尚未核对'}</strong><p>{snapshot.checked ? '打开插件市场在线安装，也可以选择本地插件包。' : '当前读取尚未确认，不能将列表视为没有安装。可重新检查，或明确选择插件包。'}</p><Button size="sm" disabled={!installationAllowed} onclick={openInstallModal}>查看安装选项</Button></div>
      {:else if allPlugins.length > 0 && !installedPlugins.length}
        <div class="plugins-empty"><Search size={28} /><p>没有找到匹配的插件。</p><Button variant="ghost" size="sm" onclick={() => { installedQuery = ''; }}>清除搜索</Button></div>
      {:else}
        <div class="plugins-collection installed-plugins" class:card-view={installedViewMode === 'card'} class:list-view={installedViewMode === 'list'}>
          {#each installedPlugins as plugin (plugin.id)}
            {@const needsPermissions = plugin.components.some(component => component.permission_review_required)}
            {@const needsConfig = plugin.components.some(component => component.configuration?.configured === false)}
            <article class="plugin-card installed-plugin-card">
              <button class="plugin-card-open" data-slot="surface-button" type="button" aria-label={`打开 ${plugin.name} 详情`} onclick={() => openDetails(plugin)}></button>
              <div class="plugin-card-heading">
                <PluginIcon png={plugin.components[0].icon_png} size={40} />
                <div class="plugin-identity">
                  <div class="plugin-name-row">
                    <strong title={plugin.name}>{plugin.name}</strong>
                  </div>
                  <div class="plugin-sub-row">
                    <span class="plugin-meta" title={`发布者 ${plugin.publisher}`}>{plugin.publisher}</span>
                    <span class="plugin-meta-sep" aria-hidden="true">·</span>
                    <span class="plugin-version" title={plugin.version}>{plugin.version}</span>
                  </div>
                </div>
              </div>
              {#if updateCandidates[plugin.id]}<Button variant="outline" size="sm" class="plugin-update-indicator" aria-label={`${plugin.name}有更新：${pluginChannelLabel[releaseChannel]} ${updateCandidates[plugin.id].tag_name}`} title={`更新到 ${updateCandidates[plugin.id].tag_name}（${pluginChannelLabel[releaseChannel]}）`} onclick={() => openUpdate(plugin.id, updateCandidates[plugin.id].tag_name)}><ArrowUpCircle size={13} />更新</Button>{/if}
              <p class="plugin-description">{plugin.description}</p>
              <div class="plugin-card-actions plugin-toggle-action">
                <span class="plugin-state-pill" data-state={pluginStatusTone(plugin)}>
                  <span class="plugin-state-dot" aria-hidden="true"></span>
                  <span>{pluginStatus(plugin)}</span>
                </span>
                {#if plugin.pages.some(page => page.kind === 'management') && !needsPermissions && pluginEnabled(plugin)}
                  <Button size="sm" class="plugin-card-action-btn" onclick={() => openDetails(plugin)}>打开</Button>
                  <Button variant="ghost" size="sm" class="plugin-card-action-btn" aria-label={plugin.name + '权限与管理'} onclick={() => openDetails(plugin, 'permissions')}><Ellipsis size={16} /></Button>
                {:else if needsPermissions && !needsConfig}
                  <Button variant="outline" size="xs" class="plugin-card-action-btn" disabled={busy || runningKey !== null} onclick={() => openPermissionGuide(plugin.id)}>检查权限并启用</Button>
                {:else}
                  <label class="plugin-card-toggle">
                    <Switch size="sm" checked={pluginEnabled(plugin)} disabled={busy || runningKey !== null || !snapshot.checked} onCheckedChange={(checked) => void togglePlugin(plugin, checked)} aria-label={`${plugin.name}${pluginEnabled(plugin) ? '停用' : '启用'}`} />
                  </label>
                {/if}
              </div>
            </article>
          {/each}
        </div>
      {/if}
    </div>
  {/if}
  {#if selectedPlugin && (message || error)}<div class="plugins-feedback" aria-live="polite">{#if message}<p>{message}</p>{/if}{#if error}<p class="plugins-error" role="alert">{error}</p>{/if}</div>{/if}
  </div>
  </div>
</div>

{#snippet catalogView()}
      <PluginCatalog installed={snapshot.components} channel={releaseChannel} onchannelchange={selectReleaseChannel} {requestedUpdate} onrefresh={(catalog) => checkUpdates(catalog)} onlocalinstall={installLocal} onmanage={manageInstalled} onbusy={(value) => { catalogBusy = value; }} disabled={busy || runningKey !== null} oninstalled={(value, review) => { installationFinished(value, review); }} />
{/snippet}

<DraggableModal
  title="安装插件"
  open={installOpen || !!localInstallReview}
  onClose={() => { if (!busy && !catalogBusy) { installOpen = false; cancelLocalInstallReview(); } }}
  closeDisabled={busy || catalogBusy || runningKey !== null}
  bodyScrollable={false}
  width="min(780px, calc(100vw - 32px))"
>
  <div class="plugin-install-modal-body">
    <div class="plugin-install-market" class:plugin-install-hidden={!!localInstallReview}>
      {#if localInstallError && !localInstallReview}<p class="plugins-error plugin-install-error" role="alert">{localInstallError}</p>{/if}
      {#if installOpen && !browsing}{@render catalogView()}{/if}
    </div>
    {#if localInstallReview}
      <div class="plugin-local-review">
        <div class="plugin-local-review-nav"><Button variant="ghost" size="sm" disabled={busy} onclick={cancelLocalInstallReview}><ArrowLeft size={14} />{installOpen || browsing ? '返回插件市场' : '返回已安装'}</Button><span>{localInstallReview.first_install ? '确认本地插件来源' : '确认插件更新范围'}</span></div>
        <div class="plugin-local-review-scroll">
          <section class="plugin-detail-section">
            <div class="plugin-section-heading"><div><h3>{localInstallReview.first_install ? `安装 ${localInstallReview.plugin_id}` : `更新 ${localInstallReview.plugin_id}`}</h3><p>{localInstallReview.first_install ? `首次安装版本 ${localInstallReview.candidate_version}` : `从 ${localInstallReview.current_version} 更新到 ${localInstallReview.candidate_version}`}。本地安装由你确认发布者和声明，不要求插件先上架市场。</p></div></div>
            <p class="plugins-notice">发布者：{localInstallReview.publisher}<br />签名指纹：<span class="plugin-trust-fingerprint">{localInstallReview.publisher_fingerprint}</span></p>
            <p class="plugins-notice">安装完成后插件保持停用；请在权限页检查并批准实际权限后再启用。同一插件后续更新必须使用相同签名。</p>
            {#if localInstallReview.requested_surfaces.includes('znet-sink.ui.management.v1')}<p class="plugins-notice">此插件提供独立管理页面。</p>{/if}
            <div class="plugin-permission-group">
              {#if localInstallReview.added_permissions.length === 0}<p class="plugin-muted-block">此版本没有新增宿主权限。</p>{/if}
              {#each localInstallReview.added_permissions as change}
                <div class="permission-row"><span><strong>{permissionLabel(change.request.capability)}</strong>{change.required ? '（必需）' : '（可选）'}<small>组件 {change.component_id} · {change.request.scope}</small></span></div>
              {/each}
            </div>
            {#if localInstallError}<p class="plugins-error" role="alert">{localInstallError}</p>{/if}
            {#if localInstallInspection}<p class="plugins-notice" role="status">{localInstallInspection}</p>{/if}
        {#if !localInstallPlan && !localInstallPath && !busy}
          <p class="plugins-notice" role="status">本次安装确认已使用，不能重放。可重新读取安装状态，或返回市场重新选择和审阅。</p>
          <Button variant="outline" disabled={busy} onclick={inspectLocalInstallation}>重新读取安装状态</Button>
        {/if}
          </section>
        </div>
        <div class="plugin-local-review-footer"><Button variant="outline" disabled={busy} onclick={cancelLocalInstallReview}>返回</Button><Button disabled={busy || (!localInstallPlan && !localInstallPath)} onclick={confirmLocalUpgrade}>{busy ? localInstallChecking ? '正在核对…' : '正在安装…' : localInstallReview.first_install ? '信任并安装' : '确认并更新'}</Button></div>
      </div>
    {/if}
  </div>
</DraggableModal>

<PluginUninstall open={removeOpen} pluginId={removePlugin?.id ?? null} onClose={() => removeOpen=false} onChanged={uninstallChanged} />

<style>
  .plugin-permission-tools { display: flex; align-items: center; justify-content: space-between; gap: 10px; color: var(--muted-foreground); font-size: 11px; }
  .plugin-permission-tools > div { display: flex; align-items: center; gap: 6px; }
  .permission-row { display: flex; align-items: flex-start; gap: 10px; padding: 10px; border: 1px solid var(--border); border-radius: 8px; font-size: 12px; }
  .permission-row :global([data-slot='choice']) { margin-top: 3px; flex-shrink: 0; }
  .permission-row span { min-width: 0; }
  small { display: block; margin-top: 4px; color: var(--muted-foreground); font-size: 11px; overflow-wrap: anywhere; }
  .configuration-field { display: grid; gap: 7px; min-width: 0; font-size: 12px; font-weight: 500; }
  .configuration-field small { margin-top: 0; font-weight: 400; }
</style>
