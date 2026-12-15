<script lang="ts">
  import bypassDefaults from '$lib/constants/bypass-defaults.json';
  import {
    Activity,
    LayoutDashboard,
    Layers,
    Network,
    Puzzle,
    ScrollText,
    Server,
    Shield,
    Terminal,
  } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Textarea } from '$lib/components/ui/textarea';
  import { appendLog, getAppErrorMessage, getAppConfig, updateAppConfig, guiLogPaths, type GuiLogPaths } from '$lib/services/core';
  import { copyTextToClipboard } from '$lib/services/clipboard';
  import { store } from '$lib/services/store.svelte';
  import { setTheme, type ThemeMode } from '$lib/services/theme.svelte';
  import { trafficBallPreference } from '$lib/services/traffic-ball-preference.svelte';
  import type { AppConfig } from '$lib/types/app-config';
  import { Switch } from '$lib/components/ui/switch';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { NAV_TABS, TAB_LABELS } from '$lib/constants/navigation';
  import { onDestroy, tick } from 'svelte';
  import { openPath, revealItemInDir } from '$lib/services/platform';
  import { warning } from '$lib/services/toast.svelte';
  import { inspectEndpointPolicies } from '$lib/features/endpoints/client';
  import type { EndpointPoliciesInspection } from '$lib/features/endpoints/library';
  import KernelSettingsTransfer from '$lib/components/settings/KernelSettingsTransfer.svelte';

  type SettingsScope = 'general' | 'network' | 'logs';
  let { scope = 'general' }: { scope?: SettingsScope } = $props();

  let config = $state<AppConfig | null>(null);
  let configLoading = $state(true);
  let configError = $state<string | null>(null);
  let updateError = $state<string | null>(null);
  let loading = $state(false);
  let updatingMenuKey = $state<string | null>(null);
  let logPaths = $state<GuiLogPaths | null>(null);
  let logPathsError = $state<string | null>(null);
  let copiedField = $state<string | null>(null);
  let pathActionError = $state<string | null>(null);
  let proxyBypassDraft = $state('');
  let policyInspection = $state<EndpointPoliciesInspection | null>(null);
  let copyTimer: ReturnType<typeof setTimeout> | null = null;
  let configRequestGeneration = 0;

  async function reopenGuide() {
    store.resetOnboarding();
    if (store.mobilePresentation) return;
    await tick();
    document.querySelector<HTMLButtonElement>('[data-desktop-guide-close]')?.focus();
  }

  const menuTabs = NAV_TABS.filter((tab) => tab.id !== 'settings');
  const MENU_TAB_ICONS: Record<string, typeof LayoutDashboard> = {
    overview: LayoutDashboard,
    nodes: Server,
    endpoints: Network,
    profiles: Layers,
    rules: Shield,
    connections: Activity,
    logs: ScrollText,
    plugins: Puzzle,
    debug: Terminal,
  };
  const visibleMenuCount = $derived(menuTabs.filter((tab) => isMenuVisible(tab.id)).length);

  function errorMessage(error: unknown): string {
    return error instanceof Error ? error.message : String(error);
  }

  function logPathAction(level: 'info' | 'warn' | 'error', message: string, fields: Record<string, unknown>) {
    void appendLog({ source: 'app', level, message, fields }).catch((error) => {
      console.error('Failed to append path action log:', error);
    });
  }

  async function refreshConfig() {
    const generation = ++configRequestGeneration;
    configLoading = true;
    configError = null;
    updateError = null;
    try {
      const next = await getAppConfig();
      if (generation !== configRequestGeneration) return;
      config = next;
      proxyBypassDraft = visibleBypassRules(next).join('\n');
      if (scope === 'network') {
        policyInspection = await inspectEndpointPolicies().catch(() => null);
      }
    } catch (error) {
      if (generation === configRequestGeneration) {
        configError = getAppErrorMessage(error, '加载应用配置失败');
      }
    } finally {
      if (generation === configRequestGeneration) configLoading = false;
    }
  }

  async function toggleStartupSetting(key: 'autoStart' | 'autoConnect') {
    if (!config) return;
    loading = true;
    updateError = null;
    try {
      const current = config.startup[key];
      const updated = await updateAppConfig({ startup: { [key]: !current } });
      config = updated;
    } catch (error) {
      updateError = getAppErrorMessage(error, '更新启动设置失败');
    } finally {
      loading = false;
    }
  }

  async function toggleCleanupProxyOnExit() {
    if (!config) return;
    loading = true;
    updateError = null;
    try {
      const updated = await updateAppConfig({
        systemProxy: { cleanupProxyOnExit: !config.systemProxy.cleanupProxyOnExit },
      });
      config = updated;
    } catch (error) {
      updateError = getAppErrorMessage(error, '更新系统代理设置失败');
    } finally {
      loading = false;
    }
  }

  async function toggleTrafficBall(enabled: boolean) {
    updateError = null;
    try {
      await trafficBallPreference.setEnabled(enabled);
    } catch (error) {
      updateError = getAppErrorMessage(error, '更新流量悬浮球设置失败');
    }
  }

  async function toggleTrayRateEnabled(enabled: boolean) {
    if (!config) return;
    loading = true;
    updateError = null;
    try {
      const updated = await updateAppConfig({ ui: { trayRateEnabled: enabled } });
      config = updated;
    } catch (error) {
      updateError = getAppErrorMessage(error, '更新状态栏速率显示设置失败');
    } finally {
      loading = false;
    }
  }

  function visibleBypassRules(value: AppConfig): string[] {
    return [...new Set(value.systemProxy.bypassRules ?? [])];
  }

  let bypassSaveSuccess = $state<string | null>(null);
  let bypassSuccessTimer: ReturnType<typeof setTimeout> | null = null;
  const savedProxyBypassText = $derived(config ? visibleBypassRules(config).join('\n') : '');
  const proxyBypassDirty = $derived(config !== null && proxyBypassDraft.trim() !== savedProxyBypassText.trim());

  function parseProxyBypass(value: string): string[] {
    return value.split(/\r?\n/).map((item) => item.trim()).filter(Boolean);
  }

  async function saveProxyBypass() {
    if (!config) return;
    loading = true;
    updateError = null;
    bypassSaveSuccess = null;
    try {
      const updated = await updateAppConfig({
        systemProxy: { bypassRules: parseProxyBypass(proxyBypassDraft) },
      });
      config = updated;
      proxyBypassDraft = visibleBypassRules(updated).join('\n');
      policyInspection = await inspectEndpointPolicies().catch(() => null);
      bypassSaveSuccess = '绕过规则已保存并应用';
      if (bypassSuccessTimer) clearTimeout(bypassSuccessTimer);
      bypassSuccessTimer = setTimeout(() => {
        bypassSaveSuccess = null;
        bypassSuccessTimer = null;
      }, 3500);
    } catch (error) {
      updateError = getAppErrorMessage(error, '更新绕过规则失败');
    } finally {
      loading = false;
    }
  }

  function handleThemeChange(theme: ThemeMode) {
    setTheme(theme);
  }

  async function toggleMenuVisibility(key: string) {
    if (!config || key === 'settings' || store.uiMode !== 'pro' || updatingMenuKey !== null) return;

    updatingMenuKey = key;
    updateError = null;
    try {
      const hidden = new Set((config.ui.hiddenMenuKeys ?? []).map((item) => item.toLowerCase()));
      const visible = !isMenuVisible(key);
      if (visible) hidden.delete(key);
      else hidden.add(key);

      const nextHiddenKeys = Array.from(hidden);
      const updated = await updateAppConfig({
        ui: {
          hiddenMenuKeys: nextHiddenKeys,
          ...(key === 'endpoints' ? { endpointsMenuVisible: visible } : {}),
        },
      });

      config = {
        ...updated,
        ui: {
          ...updated.ui,
          hiddenMenuKeys: nextHiddenKeys,
        },
      };

      await store.refreshInteractionSurface();

      if (!store.isNavVisible(store.activeTab)) {
        store.activeTab = 'overview';
      }
    } catch (error) {
      updateError = getAppErrorMessage(error, '更新菜单设置失败');
    } finally {
      updatingMenuKey = null;
    }
  }

  function isMenuVisible(key: string): boolean {
    if (!config) return false;
    if ((config.ui.hiddenMenuKeys ?? []).some((item) => item.toLowerCase() === key)) return false;
    if (key === 'endpoints') return config.ui.endpointsMenuVisible ?? store.isNavVisible(key);
    return true;
  }

  async function loadLogPaths() {
    try {
      logPaths = await guiLogPaths();
      logPathsError = null;
    } catch (e) {
      logPathsError = getAppErrorMessage(e, '获取日志路径失败');
    }
  }

  async function copyToClipboard(text: string, field: string) {
    pathActionError = null;
    try {
      await copyTextToClipboard(text);
      logPathAction('info', '已复制应用路径', { action: 'copy_path', field, path: text });
      copiedField = field;
      if (copyTimer) clearTimeout(copyTimer);
      copyTimer = setTimeout(() => {
        copiedField = null;
        copyTimer = null;
      }, 2000);
    } catch (clipboardError) {
      const message = getAppErrorMessage(clipboardError, '浏览器未能复制路径');
      pathActionError = message;
      logPathAction('error', message, {
        action: 'copy_path_failed', field, path: text, clipboardError: errorMessage(clipboardError),
      });
    }
  }

  async function openDirectory(path: string) {
    pathActionError = null;
    try {
      await openPath(path);
      logPathAction('info', '已打开应用目录', { action: 'open_directory', path });
    } catch (openError) {
      logPathAction('warn', '直接打开目录失败，尝试在资源管理器中定位', {
        action: 'open_directory_fallback', path, error: errorMessage(openError),
      });
      try {
        await revealItemInDir(path);
        logPathAction('info', '已在资源管理器中定位应用目录', {
          action: 'reveal_directory', path,
        });
      } catch (revealError) {
        const message = `无法打开目录: ${errorMessage(revealError)}`;
        pathActionError = message;
        logPathAction('error', message, {
          action: 'open_directory_failed', path,
          openError: errorMessage(openError),
          revealError: errorMessage(revealError),
        });
        warning(message);
      }
    }
  }

  async function revealLogFile(path: string) {
    pathActionError = null;
    try {
      await revealItemInDir(path);
      logPathAction('info', '已在资源管理器中定位日志文件', {
        action: 'reveal_log_file', path,
      });
    } catch (error) {
      const message = `无法定位日志文件: ${errorMessage(error)}`;
      pathActionError = message;
      logPathAction('error', message, {
        action: 'reveal_log_file_failed', path, error: errorMessage(error),
      });
      warning(message);
    }
  }

  const THEMES: Array<{ value: ThemeMode; label: string }> = [
    { value: 'light', label: '明亮' },
    { value: 'dark', label: '暗色' },
    { value: 'system', label: '跟随系统' },
  ];

  $effect(() => {
    if (scope === 'logs') {
      void loadLogPaths();
    } else {
      void refreshConfig();
    }
  });

  onDestroy(() => {
    if (copyTimer) clearTimeout(copyTimer);
  });
</script>

{#if scope === 'general'}
  <div class="config-section">
    <div class="config-section-title">界面与窗口</div>

    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">主题</span>
        <span class="label-desc">选择界面配色方案。</span>
      </div>
      <SegmentedControl.Root
        value={store.selectedTheme}
        onValueChange={(value) => handleThemeChange(value as ThemeMode)}
        class="config-segment"
        aria-label="主题"
      >
        {#each THEMES as theme}
          <SegmentedControl.Item value={theme.value}>
            {theme.label}
          </SegmentedControl.Item>
        {/each}
      </SegmentedControl.Root>
    </div>

    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">界面模式</span>
        <span class="label-desc">简约模式保留常用入口，专业模式展示完整控制面。</span>
      </div>
      <SegmentedControl.Root
        value={store.uiMode}
        onValueChange={(value) => {
          if (value === 'lite' || value === 'pro') void store.switchUIMode(value);
        }}
        disabled={store.isSwitchingUiMode}
        class="config-segment"
        aria-label="界面模式"
      >
        <SegmentedControl.Item value="lite">简约</SegmentedControl.Item>
        <SegmentedControl.Item value="pro">专业</SegmentedControl.Item>
      </SegmentedControl.Root>
    </div>

    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">流量悬浮球</span>
        <span class="label-desc">最小化或关闭主窗口时，以悬浮球继续展示实时上下行速率。</span>
      </div>
      <Switch
        checked={trafficBallPreference.enabled}
        onCheckedChange={(checked) => void toggleTrafficBall(checked)}
        disabled={trafficBallPreference.loading || trafficBallPreference.saving}
        aria-label="流量悬浮球"
      />
    </div>

    {#if config}
      <div class="config-row">
        <div class="config-row-label">
          <span class="label-text">状态栏显示实时速率</span>
          <span class="label-desc">在系统状态栏与托盘中展示实时上下行速率；关闭后仅保留图标。</span>
        </div>
        <Switch
          checked={config.ui.trayRateEnabled ?? true}
          onCheckedChange={(checked) => void toggleTrayRateEnabled(checked)}
          disabled={loading}
          aria-label="状态栏显示实时速率"
        />
      </div>
    {/if}
  </div>

  {#if configError || updateError || trafficBallPreference.error}
    <div class="settings-error" role="alert">
      <span>{configError ?? updateError ?? trafficBallPreference.error}</span>
      {#if configError}
        <Button variant="outline" size="sm"  onclick={refreshConfig} disabled={configLoading}>重试</Button>
      {/if}
    </div>
  {/if}

  {#if store.uiMode === 'pro'}
    <div class="config-separator"></div>

    <div class="config-section">
      <div class="config-section-title">界面导航</div>

      <div class="menu-panel">
        <div class="menu-panel-head">
          <div class="menu-panel-title-row">
            <div class="label-text">专业模式菜单</div>
            {#if config}
              <span class="menu-count-badge">已显示 {visibleMenuCount} / {menuTabs.length}</span>
            {/if}
          </div>
          <div class="label-desc">选择需要显示在主导航中的功能入口；设置入口始终保留。</div>
        </div>

        {#if configLoading}
          <div class="config-loading">加载配置中...</div>
        {:else if !config}
          <div class="config-loading error-copy">应用配置不可用，请先重试加载。</div>
        {:else}
          <div class="menu-button-row" role="group" aria-label="专业模式导航入口">
            {#each menuTabs as tab}
              {@const visible = isMenuVisible(tab.id)}
              {@const TabIcon = MENU_TAB_ICONS[tab.id] ?? LayoutDashboard}
              <button
                type="button"
                data-slot="surface-button"
                class="menu-toggle-item"
                class:is-visible={visible}
                onclick={() => toggleMenuVisibility(tab.id)}
                disabled={updatingMenuKey !== null || loading}
                aria-pressed={visible}
              >
                <span class="menu-item-left">
                  <span class="menu-item-icon" aria-hidden="true">
                    <TabIcon class="h-3.5 w-3.5" />
                  </span>
                  <span class="menu-item-label">{TAB_LABELS[tab.id] ?? tab.label}{tab.comingSoon ? '（敬请期待）' : ''}</span>
                </span>
                <span class="menu-switch-track" aria-hidden="true">
                  <span class="menu-switch-thumb"></span>
                </span>
              </button>
            {/each}
          </div>
        {/if}
      </div>
    </div>
  {/if}

  <div class="config-separator"></div>

  <div class="config-section">
    <div class="config-section-title">启动与连接</div>

    {#if configLoading}
      <div class="config-loading">加载配置中...</div>
    {:else if !config}
      <div class="config-loading error-copy">应用配置不可用，请先重试加载。</div>
    {:else}
      <div class="config-row">
        <div class="config-row-label">
          <span class="label-text">启动应用时启动内核</span>
          <span class="label-desc">打开 ZNet Sink 后自动启动当前配置的内核。</span>
        </div>
        <Switch
          checked={config.startup.autoStart}
          onCheckedChange={() => toggleStartupSetting('autoStart')}
          disabled={loading}
          aria-label="启动应用时启动内核"
        />
      </div>

      <div class="config-row">
        <div class="config-row-label">
          <span class="label-text">内核就绪后自动连接</span>
          <span class="label-desc">内核可用后，自动启用由 ZNet Sink 管理的系统代理。</span>
        </div>
        <Switch
          checked={config.startup.autoConnect}
          onCheckedChange={() => toggleStartupSetting('autoConnect')}
          disabled={loading}
          aria-label="内核就绪后自动连接"
        />
      </div>
    {/if}
  </div>

  <div class="config-separator"></div>

  <div class="config-section">
    <div class="config-section-title">数据与迁移</div>
    <KernelSettingsTransfer variant="row" />
  </div>

  <div class="config-separator"></div>

  <div class="config-section">
    <div class="config-section-title">引导</div>

    <div class="config-row">
      <div class="config-row-label">
        <span class="label-text">重新显示新手引导</span>
        <span class="label-desc">
          {store.mobilePresentation
            ? '下次进入应用时重新显示当前版本的引导，不会重置其他设置。'
            : store.uiMode === 'lite'
              ? '在简约模式重新打开操作引导，不会重置设置或连接。'
              : '操作引导仅面向简约模式；当前为专业模式，可先切换至简约模式再开启。'}
        </span>
      </div>
      <Button variant="outline" size="sm" disabled={!store.mobilePresentation && store.uiMode !== 'lite'} onclick={reopenGuide}>
        重新显示
      </Button>
    </div>
  </div>
{:else if scope === 'network'}
  {#if configError || updateError}
    <div class="settings-error" role="alert">
      <span>{configError ?? updateError}</span>
      {#if configError}
        <Button variant="outline" size="sm"  onclick={refreshConfig} disabled={configLoading}>重试</Button>
      {/if}
    </div>
  {/if}

  <div class="config-section">
    <div class="config-section-title">系统代理</div>

    {#if configLoading}
      <div class="config-loading">加载配置中...</div>
    {:else if !config}
      <div class="config-loading error-copy">应用配置不可用，请先重试加载。</div>
    {:else}
      <div class="config-row">
        <div class="config-row-label">
          <span class="label-text">退出时清理系统代理</span>
          <span class="label-desc">退出时关闭 TUN 和内核，并清理本应用的系统代理。关闭窗口会继续后台运行。</span>
        </div>
        <Switch
          checked={config.systemProxy.cleanupProxyOnExit}
          onCheckedChange={toggleCleanupProxyOnExit}
          disabled={loading}
          aria-label="退出时清理系统代理"
        />
      </div>

      <div class="proxy-bypass-editor">
        <div class="config-row-label">
          <label class="label-text" for="custom-bypass-rules">绕过规则（直连地址与域名）</label>
          <span class="label-desc">每行一个 IP、CIDR 或域名，系统代理与 TUN 共用同一份全局权威规则。</span>
        </div>
        <Textarea
          id="custom-bypass-rules"
          class="font-mono"
          bind:value={proxyBypassDraft}
          disabled={loading}
          rows={7}
          spellcheck="false"
          placeholder="每行填写一个 IP、CIDR 或域名"
        ></Textarea>
        <div class="bypass-actions">
          {#if bypassSaveSuccess}
            <span class="text-xs font-medium text-success mr-auto" role="status">{bypassSaveSuccess}</span>
          {:else if proxyBypassDirty}
            <span class="text-xs text-warning mr-auto">有未保存更改</span>
          {/if}
          {#if proxyBypassDirty}
            <Button variant="ghost" size="sm"
              onclick={() => { proxyBypassDraft = savedProxyBypassText; bypassSaveSuccess = null; }}
              disabled={loading}
            >撤销修改</Button>
          {/if}
          <Button variant="outline" size="sm"
            onclick={() => { proxyBypassDraft = bypassDefaults.join('\n'); bypassSaveSuccess = null; }}
            disabled={loading}
          >填入默认内网</Button>
          <Button variant="default" size="sm" onclick={saveProxyBypass} disabled={loading}>保存并应用</Button>
        </div>
      </div>

      {#if policyInspection}
        {@const plan = policyInspection.bypassPlan}
        <div class="effective-bypass-card" data-testid="effective-bypass-plan">
          <div class="effective-bypass-head">
            <strong>实际生效的接管与绕过计划（含端点扣除）</strong>
            <span class="effective-budget">
              TUN 排除：{plan.tunExcludeCount} / {plan.tunExcludeLimit}
              {#if plan.platform === 'windows'}
                · Windows 系统代理：{plan.windowsProxyOverrideLength} / {plan.windowsProxyOverrideLimit} 字符
              {/if}
            </span>
          </div>

          {#if plan.tunExcludeError}
            <div class="settings-error" role="alert">{plan.tunExcludeError}</div>
          {/if}

          {#if plan.subtractedCidrs.length > 0}
            <div class="effective-bypass-block">
              <span class="effective-subtitle">已由启用端点接管（从局域网绕过中精确扣除）</span>
              <div class="effective-chips">
                {#each plan.subtractedCidrs as item (`${item.endpointTag}:${item.cidr}`)}
                  <button
                    type="button"
                    data-slot="surface-button"
                    class="effective-chip subtracted"
                    onclick={() => store.openEndpointPolicyEditor(item.endpointTag)}
                    title="点击编辑该端点接管策略"
                  >
                    <code>{item.cidr}</code>
                    <span>← 端点 {item.endpointTag}</span>
                  </button>
                {/each}
              </div>
            </div>
          {/if}

          <div class="effective-bypass-block">
            <span class="effective-subtitle">实际生效 TUN 排除网段（去重合并后）</span>
            <div class="effective-chips">
              {#each plan.effectiveTunExcludeCidrs as cidr (cidr)}
                <code class="effective-chip">{cidr}</code>
              {/each}
            </div>
          </div>

          {#if plan.unsupportedSystemProxyCidrs.length > 0}
            <div class="effective-bypass-block">
              <span class="effective-subtitle warn">
                当前平台（{plan.platform}）系统代理原生语法不支持以下网段（仅在 TUN 模式下生效）
              </span>
              <div class="effective-chips">
                {#each plan.unsupportedSystemProxyCidrs as cidr (cidr)}
                  <code class="effective-chip warn">{cidr}</code>
                {/each}
              </div>
            </div>
          {/if}
        </div>
      {/if}
    {/if}
  </div>
{:else}
  <div class="config-section">
    <div class="config-section-title">日志与数据</div>

    {#if logPathsError}
      <div class="config-row">
        <div class="config-row-label">
          <span class="label-text" style="color: var(--destructive);">{logPathsError}</span>
        </div>
        <Button variant="outline" size="sm"  onclick={loadLogPaths}>重试</Button>
      </div>
    {:else if logPaths}
      <div class="config-row">
        <div class="config-row-label">
          <span class="label-text">应用日志</span>
          <span class="label-desc log-path">{logPaths.logFile}</span>
        </div>
        <div class="log-actions">
          <Button variant="outline" size="sm"  onclick={() => copyToClipboard(logPaths!.logFile, 'logFile')}>
            {copiedField === 'logFile' ? '已复制' : '复制'}
          </Button>
          <Button variant="outline" size="sm"  onclick={() => revealLogFile(logPaths!.logFile)}>打开目录</Button>
        </div>
      </div>

      <div class="config-row">
        <div class="config-row-label">
          <span class="label-text">内核日志</span>
          <span class="label-desc log-path">{logPaths.coreLogFile}</span>
        </div>
        <div class="log-actions">
          <Button variant="outline" size="sm"  onclick={() => copyToClipboard(logPaths!.coreLogFile, 'coreLogFile')}>
            {copiedField === 'coreLogFile' ? '已复制' : '复制'}
          </Button>
          <Button variant="outline" size="sm"  onclick={() => revealLogFile(logPaths!.coreLogFile)}>打开目录</Button>
        </div>
      </div>

      <div class="config-row">
        <div class="config-row-label">
          <span class="label-text">日志目录</span>
          <span class="label-desc log-path">{logPaths.logsDir}</span>
        </div>
        <div class="log-actions">
          <Button variant="outline" size="sm"  onclick={() => copyToClipboard(logPaths!.logsDir, 'logsDir')}>
            {copiedField === 'logsDir' ? '已复制' : '复制'}
          </Button>
          <Button variant="outline" size="sm"  onclick={() => openDirectory(logPaths!.logsDir)}>打开</Button>
        </div>
      </div>

      <div class="config-row">
        <div class="config-row-label">
          <span class="label-text">数据目录</span>
          <span class="label-desc log-path">{logPaths.dataDir}</span>
        </div>
        <div class="log-actions">
          <Button variant="outline" size="sm"  onclick={() => copyToClipboard(logPaths!.dataDir, 'dataDir')}>
            {copiedField === 'dataDir' ? '已复制' : '复制'}
          </Button>
          <Button variant="outline" size="sm"  onclick={() => openDirectory(logPaths!.dataDir)}>打开</Button>
        </div>
      </div>
    {:else}
      <div class="config-loading">加载路径中...</div>
    {/if}

    {#if pathActionError}
      <div class="settings-error" role="alert">{pathActionError}</div>
    {/if}
  </div>
{/if}

<style>
  .config-section {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .config-section-title {
    font-size: 11.5px;
    font-weight: 600;
    letter-spacing: 0.02em;
    color: var(--muted-foreground);
    padding: 0 0 8px;
  }

  .config-separator {
    height: 1px;
    background: var(--border);
    margin: 20px 0 18px;
  }

  .settings-error {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    margin: 10px 0;
    padding: 8px 10px;
    border: 1px solid rgba(239, 68, 68, 0.22);
    border-radius: 8px;
    background: rgba(239, 68, 68, 0.07);
    color: var(--destructive);
    font-size: 11.5px;
  }

  .error-copy {
    color: var(--destructive);
  }

  .config-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 0;
    border-bottom: 1px solid var(--border);
  }

  .config-row:last-child {
    border-bottom: none;
  }

  .config-row-label {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    flex: 1;
  }

  .label-text {
    font-size: 13px;
    font-weight: 500;
    color: var(--foreground);
  }

  .label-desc {
    font-size: 11.5px;
    color: var(--muted-foreground);
    line-height: 1.5;
  }

  :global(.config-segment) {
    flex-shrink: 0;
  }

  .menu-panel {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 4px 0 2px;
  }

  .menu-panel-head {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .menu-panel-title-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .menu-count-badge {
    font-size: 11px;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
  }

  .menu-button-row {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 1px;
    background: var(--border);
    border: 1px solid var(--border);
    border-radius: 10px;
    overflow: hidden;
  }

  .menu-toggle-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    padding: 10px 12px;
    background: var(--card);
    color: var(--muted-foreground);
    border: none;
    cursor: pointer;
    text-align: left;
    transition: background-color 140ms ease, color 140ms ease;
  }

  .menu-toggle-item:hover:not(:disabled) {
    background: color-mix(in srgb, var(--muted) 55%, var(--card));
    color: var(--foreground);
  }

  .menu-toggle-item:focus-visible {
    outline: 2px solid var(--ring);
    outline-offset: -2px;
    position: relative;
    z-index: 1;
  }

  .menu-toggle-item:disabled {
    opacity: 0.55;
    cursor: wait;
  }

  .menu-toggle-item.is-visible {
    color: var(--foreground);
  }

  .menu-item-left {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
  }

  .menu-item-icon {
    width: 26px;
    height: 26px;
    border-radius: 7px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    background: var(--muted);
    color: var(--muted-foreground);
    transition: background-color 140ms ease, color 140ms ease;
  }

  .menu-toggle-item.is-visible .menu-item-icon {
    background: var(--accent);
    color: var(--accent-foreground);
  }

  .menu-item-label {
    font-size: 13px;
    font-weight: 500;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .menu-switch-track {
    width: 30px;
    height: 17px;
    border-radius: 999px;
    padding: 2px;
    display: inline-flex;
    align-items: center;
    flex-shrink: 0;
    background: var(--input);
    border: 1px solid var(--border);
    transition: background-color 150ms ease, border-color 150ms ease;
  }

  .menu-toggle-item.is-visible .menu-switch-track {
    background: var(--success, #16a34a);
    border-color: var(--success, #16a34a);
  }

  .menu-switch-thumb {
    width: 11px;
    height: 11px;
    border-radius: 50%;
    background: #ffffff;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.16);
    transition: transform 150ms ease;
  }

  .menu-toggle-item.is-visible .menu-switch-thumb {
    transform: translateX(13px);
  }

  @media (max-width: 680px) {
    .menu-button-row {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }

  .config-loading {
    font-size: 12px;
    color: var(--muted-foreground);
    padding: 14px 0;
    text-align: center;
    opacity: 0.6;
  }

  .log-path {
    font-family: var(--font-mono);
    font-size: 11px;
    word-break: break-all;
    line-height: 1.4;
  }

  .log-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  .proxy-bypass-editor {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 0;
  }

  .bypass-actions {
    display: flex;
    justify-content: flex-end;
    gap: 6px;
  }

  .effective-bypass-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-top: 8px;
    padding: 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--surface);
    font-size: 12px;
  }

  .effective-bypass-head {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 6px 12px;
  }

  .effective-bypass-head strong {
    color: var(--foreground);
    font-weight: 600;
  }

  .effective-budget {
    color: var(--muted-foreground);
    font-size: 11.5px;
    font-family: var(--font-mono);
  }

  .effective-bypass-block {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .effective-subtitle {
    color: var(--muted-foreground);
    font-size: 11.5px;
  }

  .effective-subtitle.warn {
    color: var(--warning, #b45309);
  }

  .effective-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .effective-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 2px 7px;
    border-radius: 6px;
    border: 1px solid var(--border);
    background: var(--card);
    color: var(--foreground);
    font-family: var(--font-mono);
    font-size: 11.5px;
  }

  .effective-chip.subtracted {
    cursor: pointer;
    border-color: color-mix(in srgb, var(--primary) 38%, var(--border));
    background: color-mix(in srgb, var(--primary) 8%, var(--card));
    font-family: inherit;
  }

  .effective-chip.subtracted:hover {
    border-color: var(--primary);
  }

  .effective-chip.warn {
    border-color: color-mix(in srgb, var(--warning, #d97706) 40%, var(--border));
    color: var(--warning, #b45309);
  }

  @media (max-width: 760px) {
    .config-row {
      flex-direction: column;
      align-items: stretch;
    }

    :global(.config-segment) {
      width: fit-content;
    }
  }
</style>
