<script lang="ts">
  import { Textarea } from '$lib/components/ui/textarea';
  import * as Tabs from '$lib/components/AppTabs';
  import type { UnlistenFn } from '@tauri-apps/api/event';
  import { open as openFile } from '@tauri-apps/plugin-dialog';
  import { openExternalUrl as openLink } from '$lib/services/platform';
  import { AlertTriangle, ArrowRightLeft, Download, FolderOpen, RefreshCcw, Save } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Badge } from '$lib/components/ui/badge';
  import {
    getAppConfig,
    getCoreConfigSnapshot,
    getCoreProcessStatus,
    updateAppConfig,
    getGuiCoreHealth,
    getAppErrorMessage,
  } from '$lib/services/core';
  import { guiState } from '$lib/services/gui-state.svelte';
  import {
    listKernelVersions,
    installKernelVersion,
    switchLocalKernel,
    detectKernelVersion,
    getKernelUpgradeRecoveryStatus,
    recoverInterruptedKernelUpgrade,
    onDownloadProgress,
    onInstallProgress,
  } from '$lib/services/kernel-version';
  import type { AppConfig } from '$lib/types/app-config';
  import type { CoreKernelInfo } from '$lib/types/core';
  import type {
    ReleaseChannel,
    KernelRelease,
    KernelVersionList,
    KernelDownloadProgress,
    KernelInstallResult,
    KernelInstallStage,
    KernelUpgradeRecoveryStatus,
  } from '$lib/types/kernel-version';
  import DraggableModal from '$lib/components/DraggableModal.svelte';
  import { success, warning } from '$lib/services/toast.svelte';

  import { installStageLabels } from '$lib/services/kernel-version-policy';

  const FALLBACK_DOWNLOAD_URL = 'https://github.com/zerodenet/core/releases/latest';
  const CHANNEL_LABELS: Record<ReleaseChannel, string> = {
    stable: '稳定版',
    beta: '测试版',
    nightly: '开发版',
  };

  let appConfig = $state<AppConfig | null>(null);
  let kernelInfo = $state<CoreKernelInfo | null>(null);
  let executablePathDraft = $state('');
  let networkProbeUrlsDraft = $state('');
  let loading = $state(false);
  let saving = $state(false);
  let switching = $state(false);
  let isCoreRunning = $state(false);
  let message = $state<string | null>(null);
  let messageTone = $state<'info' | 'error'>('info');

  // Version management state
  let installedVersion = $state<string | null>(null);
  let runningVersion = $state<string | null>(null);
  let versionManagerOpen = $state(false);
  let versionList = $state<KernelVersionList | null>(null);
  let versionListLoading = $state(false);
  let activeChannel = $state<ReleaseChannel>('stable');
  let downloadProgress = $state<KernelDownloadProgress | null>(null);
  let installBusy = $state(false);
  let installStage = $state<KernelInstallStage>('preparing');
  let installError = $state<string | null>(null);
  let versionListError = $state<string | null>(null);
  let installingVersion = $state<string | null>(null);
  let installResult = $state<KernelInstallResult | null>(null);
  let recoveryStatus = $state<KernelUpgradeRecoveryStatus | null>(null);
  let recoveringUpgrade = $state(false);

  const kernelName = $derived(kernelInfo?.kernel ?? appConfig?.core.kernel ?? 'zero');
  const hasExecutable = $derived(Boolean(kernelInfo?.executableExists));
  const recommendedInstallDir = $derived(kernelInfo?.recommendedInstallDir ?? '');
  const trimmedPathDraft = $derived(executablePathDraft.trim());
  const pathDirty = $derived(trimmedPathDraft !== (kernelInfo?.executablePath ?? ''));
  const canSwitchLocal = $derived(trimmedPathDraft.length > 0 && (pathDirty || isCoreRunning));
  const busy = $derived(loading || saving || switching || installBusy || recoveringUpgrade);
  const normalizedNetworkProbeUrlsDraft = $derived.by(() => parseNetworkProbeUrls(networkProbeUrlsDraft));
  const networkProbeUrlsDirty = $derived(
    normalizedNetworkProbeUrlsDraft.join('\n') !== (appConfig?.core.networkProbeUrls ?? []).join('\n'),
  );
  const currentVersion = $derived(runningVersion ?? installedVersion ?? null);
  const versionMismatch = $derived(
    Boolean(runningVersion && installedVersion && runningVersion !== installedVersion),
  );

  const channelFilteredVersions = $derived(
    (versionList?.versions ?? []).filter((v) => v.channel === activeChannel),
  );

  function parseNetworkProbeUrls(value: string): string[] {
    return value
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter(Boolean);
  }

  async function refresh(options: { preserveMessage?: boolean } = {}) {
    loading = true;
    if (!options.preserveMessage) {
      message = null;
      messageTone = 'info';
    }
    try {
      const [config, info, process, recovery] = await Promise.all([
        getAppConfig(),
        getCoreConfigSnapshot(),
        getCoreProcessStatus().catch(() => null),
        getKernelUpgradeRecoveryStatus().catch(() => null),
      ]);
      appConfig = config;
      kernelInfo = info;
      recoveryStatus = recovery;
      executablePathDraft = info.executablePath ?? '';
      networkProbeUrlsDraft = (config.core.networkProbeUrls ?? []).join('\n');
      isCoreRunning = process?.state === 'running';

      // Detect installed version
      try {
        const detect = await detectKernelVersion();
        installedVersion = detect.version ?? null;
      } catch {
        installedVersion = null;
      }

      // Skip runtime health probing when the kernel is intentionally stopped
      // (for example right after a successful install swap).
      if (isCoreRunning) {
        try {
          const health = await getGuiCoreHealth();
          runningVersion = health.engineVersion ? stripV(health.engineVersion) : null;
        } catch {
          runningVersion = null;
        }
      } else {
        runningVersion = null;
      }
    } catch (error) {
      message = getAppErrorMessage(error, '读取内核信息失败');
      messageTone = 'error';
    } finally {
      loading = false;
    }
  }

  async function handleRecoverInterruptedUpgrade() {
    if (recoveringUpgrade) return;
    recoveringUpgrade = true;
    message = null;
    messageTone = 'info';
    try {
      const result = await recoverInterruptedKernelUpgrade();
      message = result.message;
      messageTone = 'info';
      if (result.recovered) success(result.message);
      await refresh({ preserveMessage: true });
      void guiState.refreshAll?.();
    } catch (error) {
      const notice = getAppErrorMessage(error, '恢复中断升级失败');
      message = notice;
      messageTone = 'error';
      warning(notice);
    } finally {
      recoveringUpgrade = false;
    }
  }

  async function switchExecutablePath(targetPath?: string) {
    const target = (targetPath ?? executablePathDraft).trim();
    if (!target) {
      const notice = '请输入或选择内核可执行文件路径';
      message = notice;
      messageTone = 'error';
      warning(notice);
      return;
    }
    switching = true;
    message = null;
    messageTone = 'info';
    try {
      const result = await switchLocalKernel(target);
      executablePathDraft = result.executablePath;
      if (result.version) {
        installedVersion = stripV(result.version);
        if (result.restarted) {
          runningVersion = stripV(result.version);
        }
      }
      const notice = result.message || '已切换内核可执行文件';
      message = notice;
      messageTone = 'info';
      success(notice);
      await refresh({ preserveMessage: true });
      void guiState.refreshAll?.();
    } catch (error) {
      const notice = getAppErrorMessage(error, '切换内核失败，当前内核保持不变');
      message = notice;
      messageTone = 'error';
      warning(notice);
      await refresh({ preserveMessage: true });
    } finally {
      switching = false;
    }
  }

  async function saveNetworkProbeUrls() {
    if (!appConfig) return;

    const urls = parseNetworkProbeUrls(networkProbeUrlsDraft);
    if (urls.length === 0) {
      const notice = '请至少保留一个网络检测地址';
      message = notice;
      messageTone = 'error';
      warning(notice);
      return;
    }

    saving = true;
    message = null;
    messageTone = 'info';
    try {
      const updated = await updateAppConfig({
        core: { networkProbeUrls: urls },
      });
      appConfig = updated;
      networkProbeUrlsDraft = updated.core.networkProbeUrls.join('\n');
      message = '已保存网络检测地址';
      messageTone = 'info';
    } catch (error) {
      message = getAppErrorMessage(error, '保存网络检测地址失败');
      messageTone = 'error';
    } finally {
      saving = false;
    }
  }

  async function chooseExecutablePath() {
    const selected = await openFile({
      title: '选择内核可执行文件',
      defaultPath: executablePathDraft || recommendedInstallDir || undefined,
      multiple: false,
      directory: false,
    });
    if (typeof selected === 'string' && selected.trim()) {
      const nextPath = selected.trim();
      executablePathDraft = nextPath;
      await switchExecutablePath(nextPath);
    }
  }

  async function openVersionManager() {
    if (installBusy) return;
    versionManagerOpen = true;
    installError = null;
    installResult = null;
    downloadProgress = null;
    await loadVersions();
  }

  function closeVersionManager() {
    if (installBusy) return;
    versionManagerOpen = false;
    versionList = null;
    downloadProgress = null;
    installResult = null;
  }

  async function loadVersions(force = false) {
    if (versionListLoading || installBusy) return;
    versionListLoading = true;
    versionListError = null;
    try {
      versionList = await listKernelVersions({ force });
    } catch (error) {
      versionListError = getAppErrorMessage(error, '获取版本列表失败');
      warning(versionListError);
    } finally {
      versionListLoading = false;
    }
  }

  async function handleInstallVersion(release: KernelRelease) {
    if (installBusy) return;
    if (!release.assetDownloadUrl) {
      warning('该版本没有当前平台的安装包');
      return;
    }

    installBusy = true;
    installStage = 'preparing';
    installError = null;
    installingVersion = release.version;
    downloadProgress = null;
    installResult = null;

    let unlisten: UnlistenFn | null = null;
    let unlistenStage: UnlistenFn | null = null;

    try {
      unlisten = await onDownloadProgress((progress) => {
        if (progress.version === release.version) downloadProgress = progress;
      });
      unlistenStage = await onInstallProgress((progress) => {
        if (progress.version === release.version) installStage = progress.stage;
      });
      const result = await installKernelVersion(
        release.version,
        release.assetDownloadUrl,
        release.checksumSha256 ?? undefined,
        recommendedInstallDir || undefined,
      );
      installResult = result;
      if (result.success) {
        installedVersion = stripV(result.version);
        runningVersion = null;
        executablePathDraft = result.executablePath;
        // The backend transaction has already persisted the path and restored runtime.
        // Writing it again can cause an unnecessary second core transition.
        success(`内核 ${result.version} 安装成功`);
        await refresh();
        void guiState.refreshAll?.();
      } else {
        installError = result.message || '安装未完成，请重试';
      }
    } catch (error) {
      installError = getAppErrorMessage(error, '安装失败，请重试或导出诊断信息');
      warning(installError);
    } finally {
      unlisten?.();
      unlistenStage?.();
      installBusy = false;
      installingVersion = null;
    }
  }

  function formatBytes(value?: number): string {
    if (!value || value <= 0) return '—';
    const units = ['B', 'KB', 'MB', 'GB', 'TB'];
    let size = value;
    let unit = 0;
    while (size >= 1024 && unit < units.length - 1) {
      size /= 1024;
      unit += 1;
    }
    return `${size.toFixed(size >= 10 || unit === 0 ? 0 : 1)} ${units[unit]}`;
  }

  function formatDate(value?: number): string {
    if (!value) return '—';
    return new Intl.DateTimeFormat('zh-CN', {
      dateStyle: 'medium',
      timeStyle: 'short',
    }).format(value);
  }

  /** Strip leading 'v' so all version comparisons are prefix-free. */
  function stripV(v: string): string {
    return v.startsWith('v') ? v.slice(1) : v;
  }

  function isCurrentVersion(version: string): boolean {
    if (currentVersion) return stripV(version) === currentVersion;
    return false;
  }

  // 标记每个渠道的第一个（最新）版本
  function isLatestInChannel(release: KernelRelease): boolean {
    const channelVersions = channelFilteredVersions;
    if (channelVersions.length === 0) return false;
    return channelVersions[0].version === release.version;
  }

  $effect(() => {
    refresh();
  });
</script>

<div class="panel">
  <div class="header">
    <div class="heading">
      <div class="title-row">
        <div class="title">版本管理</div>
        {#if currentVersion}
          <Badge variant="secondary">v{currentVersion}</Badge>
        {:else if hasExecutable}
          <Badge variant="outline">版本未确认</Badge>
        {:else}
          <Badge variant="outline">未安装</Badge>
        {/if}
      </div>
      <div class="desc">
        管理当前内核版本与可执行文件，支持 stable / beta / nightly 渠道。
      </div>
    </div>

    <div class="actions">
      <Button variant={hasExecutable ? 'outline' : 'default'} size="sm" data-desktop-guide-target="kernel" onclick={openVersionManager} disabled={busy}>
        <Download class="h-3.5 w-3.5" />
        <span>版本管理</span>
      </Button>
      <Button variant="ghost" size="icon-sm" aria-label="刷新内核信息" onclick={() => refresh()} disabled={busy}>
        <RefreshCcw class="h-3.5 w-3.5" />
      </Button>
    </div>
  </div>

  {#if recoveryStatus?.blocked}
    <div role="alert" class="rounded-lg border border-amber-500/40 bg-amber-500/10 p-3 flex flex-wrap items-center justify-between gap-2 text-xs">
      <div class="flex items-start gap-2 min-w-0 flex-1">
        <AlertTriangle class="h-4 w-4 shrink-0 text-amber-600 dark:text-amber-400 mt-0.5" />
        <div class="space-y-0.5 min-w-0">
          <div class="font-medium text-foreground">检测到上次内核升级中断</div>
          <div class="text-muted-foreground break-all">{recoveryStatus.message}</div>
        </div>
      </div>
      <Button size="sm" variant="outline" onclick={handleRecoverInterruptedUpgrade} disabled={busy}>
        {recoveringUpgrade ? '恢复中…' : recoveryStatus.canRestoreBackup ? '从备份恢复' : '清理中断记录'}
      </Button>
    </div>
  {/if}

  {#if !kernelInfo}
    <div class="loading">加载内核信息中...</div>
  {:else if !hasExecutable}
    <div class="empty-state">
      <div class="empty-icon">
        <Download class="h-5 w-5" />
      </div>
      <div class="empty-title">当前没有可用内核</div>
      <div class="empty-desc">
        通过版本管理安装内核，或手动选择已有的可执行文件。
      </div>
      <div class="empty-actions">
        <Button onclick={openVersionManager} disabled={busy}>
          <Download class="h-3.5 w-3.5" />
          <span>版本管理</span>
        </Button>
        <Button variant="outline" onclick={chooseExecutablePath} disabled={busy}>
          <FolderOpen class="h-3.5 w-3.5" />
          <span>选择文件</span>
        </Button>
      </div>
    </div>
  {:else}
    <div class="summary">
      <div class="summary-grid">
        <div class="field">
          <div class="field-label">内核标识</div>
          <Input value={kernelName} readonly class="mono" />
        </div>

        <div class="field">
          <div class="field-label">当前版本</div>
          {#if versionMismatch}
            <div class="value mono">运行中 v{runningVersion}</div>
            <div class="field-hint mismatch">磁盘文件为 v{installedVersion}，点击“重载内核”以生效</div>
          {:else}
            <div class="value mono">{currentVersion ?? '—'}</div>
          {/if}
        </div>

        <div class="field">
          <div class="field-label">可执行文件</div>
          <div class="path-row">
            <Input bind:value={executablePathDraft} class="mono" placeholder="请选择内核可执行文件" disabled={busy} />
            <Button variant="outline" size="sm" onclick={chooseExecutablePath} disabled={busy}>
              <FolderOpen class="h-3.5 w-3.5" />
              <span>选择</span>
            </Button>
            <Button
              size="sm"
              onclick={() => switchExecutablePath()}
              disabled={busy || !canSwitchLocal}
              title={pathDirty ? '校验并切换至所选内核可执行文件' : '重新校验并重启当前路径的内核可执行文件'}
            >
              {#if switching}
                <span>切换中…</span>
              {:else if pathDirty || !isCoreRunning}
                <ArrowRightLeft class="h-3.5 w-3.5" />
                <span>切换内核</span>
              {:else}
                <RefreshCcw class="h-3.5 w-3.5" />
                <span>重载内核</span>
              {/if}
            </Button>
          </div>
          <div class="field-hint">
            切换本地文件时会先校验 Zero 版本，运行中自动重启并恢复代理与 TUN，失败自动回滚。
          </div>
        </div>

        <div class="field">
          <div class="field-label">文件名</div>
          <div class="value mono">{kernelInfo.fileName ?? '—'}</div>
        </div>

        <div class="field">
          <div class="field-label">文件大小</div>
          <div class="value mono">{formatBytes(kernelInfo.sizeBytes)}</div>
        </div>

        <div class="field">
          <div class="field-label">最后更新</div>
          <div class="value mono">{formatDate(kernelInfo.modifiedAtUnixMs)}</div>
        </div>
      </div>

      {#if kernelInfo.warnings.length}
        <div class="warning">
          <div class="warning-title">
            <AlertTriangle class="h-3.5 w-3.5" />
            <span>提示</span>
          </div>
          {#each kernelInfo.warnings as warn}
            <div class="warning-line">{warn}</div>
          {/each}
        </div>
      {/if}

      <div class="probe-urls-card">
        <div class="probe-urls-header">
          <div class="probe-urls-text">
            <span class="probe-urls-title">网络检测地址</span>
            <span class="probe-urls-desc">
              每行一个 http 或 https 地址。GUI 不会指定内核代理，而是按应用进程继承的网络环境依次请求；存在代理环境变量时走代理，否则直连。
            </span>
          </div>
          <Button
            size="sm"
            onclick={saveNetworkProbeUrls}
            disabled={busy || !networkProbeUrlsDirty}
          >
            <Save class="h-3.5 w-3.5" />
            <span>保存地址</span>
          </Button>
        </div>

        <Textarea
          bind:value={networkProbeUrlsDraft}
          class="font-mono"
          rows={4}
          spellcheck="false"
          disabled={busy}
          placeholder="https://ipinfo.io/json"
        ></Textarea>
      </div>
    </div>
  {/if}

  {#if message}
    <div
      class="message"
      class:message-error={messageTone === 'error'}
      role={messageTone === 'error' ? 'alert' : 'status'}
    >
      {message}
    </div>
  {/if}
</div>

<DraggableModal
  title="内核版本管理"
  open={versionManagerOpen}
  onClose={closeVersionManager}
  closeDisabled={installBusy}
  width="min(560px, 90vw)"
>
  {#snippet headerActions()}
    <Button variant="ghost" size="icon-sm" aria-label="刷新内核版本列表" onclick={() => loadVersions(true)} disabled={versionListLoading || installBusy}>
      <RefreshCcw class="h-3.5 w-3.5" />
    </Button>
  {/snippet}

  <Tabs.Root value={activeChannel} onValueChange={(value) => {
    activeChannel = value as ReleaseChannel;
    installResult = null;
    downloadProgress = null;
  }}>
    <Tabs.List class="w-full" aria-label="内核发布渠道">
      {#each (['stable', 'beta', 'nightly'] as ReleaseChannel[]) as ch}
        <Tabs.Trigger
          value={ch}
          class="flex-1"
          disabled={installBusy}
        >
          {CHANNEL_LABELS[ch]}
        </Tabs.Trigger>
      {/each}
    </Tabs.List>
    <Tabs.Content value={activeChannel}>

    {#if installError}
      <div role="alert" class="rounded-md border border-destructive/40 bg-destructive/5 p-3 text-sm whitespace-pre-wrap break-words">{installError}</div>
    {/if}
    {#if versionListError}
      <div role="alert" class="rounded-md border border-destructive/40 p-3 text-sm">{versionListError}，可点击刷新重试。</div>
    {/if}
    {#if installResult?.success}
      <div class="install-success">
        <svg width="16" height="16" viewBox="0 0 10 10" fill="none" stroke="#22C55E" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"><polyline points="1.5 5 4 7.5 8.5 2.5"/></svg>
        <div class="install-success-text">
          <span class="font-semibold">安装成功</span>
          <span class="text-xs text-muted-foreground">版本 {installResult.version}</span>
          <span class="text-xs text-muted-foreground">{installResult.executablePath}</span>
          {#if installResult.checksumVerified}
            <Badge variant="secondary" class="text-xs">SHA256 已校验</Badge>
          {:else}
            <Badge variant="outline" class="text-xs border-amber-500/50 text-amber-700 dark:text-amber-400">未提供 SHA256 校验</Badge>
          {/if}
        </div>
      </div>
    {:else if installBusy && (installStage !== 'preparing' || !downloadProgress || (downloadProgress.percent ?? 0) >= 100)}
      <div class="progress-container" role="status" aria-live="polite">
        <div class="progress-label">{installStage === 'preparing' && (downloadProgress?.percent ?? 0) >= 100 ? '下载完成，正在校验并安装…' : installStageLabels[installStage]}</div>
        <div class="progress-detail">请等待操作完成，结果将在这里保留。</div>
      </div>
    {:else if downloadProgress && installBusy}
      <div class="progress-container" role="status" aria-live="polite">
        <div class="progress-label">
          {downloadProgress.state === 'retrying' ? `网络中断，正在重试（${Math.min((downloadProgress.attempt ?? 1) + 1, 4)}/4）` : `下载中 v${downloadProgress.version} · 支持断点续传`}
          {downloadProgress.percent ? `${downloadProgress.percent.toFixed(1)}%` : ''}
        </div>
        <div class="progress-track">
          <div class="progress-fill" style="width: {downloadProgress.percent ?? 0}%"></div>
        </div>
        <div class="progress-detail">
          {formatBytes(downloadProgress.bytesDownloaded)}
          {downloadProgress.bytesTotal ? `/ ${formatBytes(downloadProgress.bytesTotal)}` : ''}
        </div>
      </div>
    {:else if versionListLoading}
      <div class="loading">获取版本列表中...</div>
    {:else if versionListError}
      <div class="empty-versions">刷新版本列表后可继续安装。</div>
    {:else if channelFilteredVersions.length === 0}
      <div class="empty-versions">该渠道暂无可用版本</div>
    {:else}
      <div class="version-list">
        {#each channelFilteredVersions as release (release.version)}
          <div class="version-row" class:current={isCurrentVersion(release.version)}>
            <div class="version-info">
              <span class="version-tag">v{release.version}</span>
              {#if isLatestInChannel(release)}
                <Badge variant="default" class="text-xs">最新</Badge>
              {/if}
              {#if isCurrentVersion(release.version)}
                <Badge variant="secondary" class="text-xs">当前</Badge>
              {/if}
            </div>
            <div class="version-meta">
              <span class="version-date">{formatDate(release.publishedAtUnixMs)}</span>
              {#if release.assetSizeBytes}
                <span class="version-size">{formatBytes(release.assetSizeBytes)}</span>
              {/if}
            </div>
            <div class="version-actions">
              {#if release.releaseNotesUrl}
                <Button variant="link" size="sm"  onclick={() => openLink(release.releaseNotesUrl!)} title="查看更新说明">
                  <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M8.5 7v2.5h-7v-7h2.5"/><path d="M9.5 1.5h-4v4M10 1L5.5 5.5"/></svg>
                </Button>
              {/if}
              <Button
                size="sm"
                onclick={() => handleInstallVersion(release)}
                disabled={installBusy || !release.assetDownloadUrl}
              >
                {#if installingVersion === release.version}
                  <span>安装中...</span>
                {:else if isCurrentVersion(release.version)}
                  <span>重装</span>
                {:else}
                  <Download class="h-3.5 w-3.5" />
                  <span>安装</span>
                {/if}
              </Button>
            </div>
          </div>
        {/each}
      </div>
    {/if}
    </Tabs.Content>
  </Tabs.Root>

  {#snippet footer()}
    <Button variant="outline" onclick={closeVersionManager} disabled={installBusy}>
      {installResult?.success ? '关闭' : '取消'}
    </Button>
    <Button variant="link" size="sm"  onclick={() => openLink(FALLBACK_DOWNLOAD_URL)} disabled={installBusy} title="在浏览器中打开下载页">
      <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"><path d="M8.5 7v2.5h-7v-7h2.5"/><path d="M9.5 1.5h-4v4M10 1L5.5 5.5"/></svg>
      <span>手动下载</span>
    </Button>
  {/snippet}
</DraggableModal>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
  }

  .heading {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
  }

  .title-row {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .title {
    font-size: 13px;
    font-weight: 700;
    color: var(--foreground);
  }

  .desc {
    font-size: 11.5px;
    color: var(--muted-foreground);
    line-height: 1.5;
  }

  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .loading {
    padding: 16px 0;
    font-size: 12px;
    color: var(--muted-foreground);
  }

  .empty-state,
  .summary,
  .message {
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--card);
  }

  .empty-state {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
    padding: 24px 16px;
    text-align: center;
  }

  .empty-icon {
    width: 40px;
    height: 40px;
    display: flex;
    align-items: center;
    justify-content: center;
    border-radius: 999px;
    border: 1px solid var(--border);
    color: var(--muted-foreground);
    background: var(--muted);
  }

  .empty-title {
    font-size: 13px;
    font-weight: 700;
    color: var(--foreground);
  }

  .empty-desc {
    font-size: 12px;
    color: var(--muted-foreground);
    line-height: 1.5;
  }

  .empty-actions {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    justify-content: center;
  }

  .summary {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px;
  }

  .summary-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .field-label {
    font-size: 12px;
    color: var(--muted-foreground);
  }

  .field-hint {
    font-size: 11px;
    color: var(--muted-foreground);
    line-height: 1.45;
  }

  .field-hint.mismatch {
    color: var(--warning);
  }

  .path-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    gap: 8px;
    align-items: center;
  }

  .value {
    font-size: 12px;
    color: var(--foreground);
  }

  .mono {
    font-family: var(--font-mono);
  }

  .warning {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 10px 12px;
    border-radius: 8px;
    border: 1px solid rgba(245, 158, 11, 0.2);
    background: rgba(245, 158, 11, 0.08);
  }

  .warning-title {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    font-weight: 700;
    color: var(--warning);
  }

  .warning-line {
    font-size: 12px;
    color: var(--warning);
    line-height: 1.4;
  }

  .probe-urls-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-top: 14px;
    margin-top: 2px;
    border-top: 1px solid var(--border);
  }

  .probe-urls-header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
  }

  .probe-urls-text {
    display: flex;
    flex-direction: column;
    gap: 4px;
    min-width: 0;
  }

  .probe-urls-title {
    font-size: 12px;
    font-weight: 600;
    color: var(--foreground);
  }

  .probe-urls-desc {
    font-size: 11px;
    color: var(--muted-foreground);
    line-height: 1.5;
  }

  .message {
    padding: 10px 12px;
    font-size: 12px;
    line-height: 1.45;
    color: var(--foreground);
  }

  .message-error {
    border-color: color-mix(in srgb, var(--destructive) 40%, transparent);
    background: color-mix(in srgb, var(--destructive) 8%, var(--card));
    color: var(--destructive);
  }

  /* Modal content styles (layout provided by DraggableModal) */

  /* Version list */
  .version-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-height: 340px;
    overflow-y: auto;
    padding: 2px 0;
  }

  .version-row {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    padding: 8px 10px;
    border-radius: 6px;
    transition: background 0.12s ease;
  }

  .version-row:hover {
    background: var(--muted);
  }

  .version-row.current {
    background: rgba(34, 197, 94, 0.06);
    border: 1px solid rgba(34, 197, 94, 0.12);
  }

  .version-info {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
  }

  .version-tag {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-family: var(--font-mono);
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
  }

  .version-meta {
    flex: 0 1 auto;
    display: flex;
    gap: 10px;
    min-width: 0;
    overflow: hidden;
  }

  .version-date {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 11px;
    color: var(--muted-foreground);
  }

  .version-size {
    font-size: 11px;
    color: var(--muted-foreground);
    font-family: var(--font-mono);
  }

  .version-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  .empty-versions {
    padding: 24px 0;
    text-align: center;
    font-size: 12px;
    color: var(--muted-foreground);
  }

  /* Progress bar */
  .progress-container {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: var(--muted);
  }

  .progress-label {
    font-size: 12px;
    font-weight: 600;
    color: var(--foreground);
  }

  .progress-track {
    height: 6px;
    border-radius: 3px;
    background: var(--border);
    overflow: hidden;
  }

  .progress-fill {
    height: 100%;
    border-radius: 3px;
    background: var(--primary);
    transition: width 0.2s ease;
  }

  .progress-detail {
    font-size: 11px;
    color: var(--muted-foreground);
  }

  /* Install success */
  .install-success {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    box-sizing: border-box;
    min-width: 0;
    max-width: 100%;
    padding: 12px;
    border-radius: 8px;
    background: rgba(34, 197, 94, 0.06);
    border: 1px solid rgba(34, 197, 94, 0.15);
  }

  .install-success-text {
    display: flex;
    flex-direction: column;
    gap: 3px;
    min-width: 0;
    overflow: hidden;
    font-size: 13px;
  }

  .install-success-text > :global(.text-xs) {
    min-width: 0;
    overflow-wrap: anywhere;
    word-break: break-word;
  }

  /* Link button */

  :global(.sr-only) {
    position: absolute;
    width: 1px;
    height: 1px;
    padding: 0;
    margin: -1px;
    overflow: hidden;
    clip: rect(0, 0, 0, 0);
    white-space: nowrap;
    border: 0;
  }

  @media (max-width: 720px) {
    .header {
      flex-direction: column;
    }

    .actions {
      width: 100%;
      justify-content: flex-start;
      flex-wrap: wrap;
    }

    .summary-grid {
      grid-template-columns: 1fr;
    }

    .path-row {
      grid-template-columns: 1fr;
    }

    .probe-urls-header {
      flex-direction: column;
    }

    .version-row {
      flex-wrap: wrap;
    }

    .version-meta {
      order: 3;
      width: 100%;
    }
  }
</style>
