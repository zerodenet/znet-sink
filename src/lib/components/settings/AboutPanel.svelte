<script lang="ts">
  import { getName, getVersion } from '@tauri-apps/api/app';
  import { updater, formatBytes } from '$lib/services/updater.svelte';
  import AppLogo from '$lib/components/AppLogo.svelte';
  import DraggableModal from '$lib/components/DraggableModal.svelte';
  import { Button } from '$lib/components/ui/button';
  import { mobilePlatform } from '$lib/features/mobile/platform.svelte';
  import NativeDiagnosticExport from '$lib/components/mobile/NativeDiagnosticExport.svelte';
  import DesktopDiagnosticExport from './DesktopDiagnosticExport.svelte';
  import {
    appendLog,
    getAppBuildInfo,
    guiClearDebugStorage,
    guiDebugStorageSummary,
    type AppBuildInfo,
    type GuiDiagnosticExport,
    type GuiDebugStorageSummary,
  } from '$lib/services/core';
  import { openPath, revealItemInDir } from '$lib/services/platform';
  import {
    success as toastSuccess,
    warning as toastWarning,
  } from '$lib/services/toast.svelte';

  let appName = $state('ZNet Sink');
  let appVersion = $state('0.0.1');
  let buildInfo = $state<AppBuildInfo | null>(null);
  let loaded = $state(false);
  let exportingDiagnostics = $state(false);
  let debugStorage = $state<GuiDebugStorageSummary | null>(null);
  let debugStorageError = $state<string | null>(null);
  let cleanupConfirmOpen = $state(false);
  let cleaningDebugStorage = $state(false);
  let cleanupError = $state<string | null>(null);
  let cleanupNotice = $state<string | null>(null);

  $effect(() => {
    void loadAppInfo();
    void loadDebugStorage();
  });

  async function loadAppInfo() {
    try {
      const [name, ver, info] = await Promise.all([
        getName(),
        getVersion(),
        getAppBuildInfo().catch(() => null),
      ]);
      appName = name;
      appVersion = info?.client.version || ver;
      buildInfo = info;
    } catch {
      // running outside Tauri (browser dev), use defaults
      appName = 'ZNet Sink';
      appVersion = '0.0.1';
      buildInfo = null;
    }
    loaded = true;
  }

  async function copyBuildIdentity() {
    const lines = [
      `Client: ${appName} v${appVersion}`,
      ...(buildInfo ? [
        `Client Commit: ${buildInfo.client.gitCommit}${buildInfo.client.gitDirty ? ' (dirty)' : ''}`,
        `Client Build: ${buildInfo.client.buildTimeUtc} (${buildInfo.client.profile} / ${buildInfo.client.target})`,
        `Client PID: ${buildInfo.client.pid}`,
        `Client Path: ${buildInfo.client.executablePath ?? 'unknown'}`,
        `Kernel Version: ${buildInfo.kernel.version ?? 'unknown'}`,
        `Kernel State: ${buildInfo.kernel.running ? (buildInfo.kernel.managed ? `running (managed, PID ${buildInfo.kernel.pid ?? '?'})` : 'running (external)') : 'stopped'}`,
        `Kernel Path: ${buildInfo.kernel.executablePath ?? 'unknown'}`,
      ] : []),
    ];
    try {
      await navigator.clipboard.writeText(lines.join('\n'));
      toastSuccess('已复制客户端与内核构建身份');
    } catch {
      toastWarning('复制构建身份失败');
    }
  }

  async function handleCheckUpdate() {
    const hasUpdate = await updater.checkForUpdate();
    if (!hasUpdate) {
      // toast handled in service
    }
  }

  async function handleDownloadUpdate() {
    await updater.downloadAndInstall();
  }

  function logDiagnosticsPathAction(message: string, fields: Record<string, unknown>) {
    void appendLog({ source: 'app', level: 'info', message, fields }).catch((error) => {
      console.error('Failed to append diagnostics path action log:', error);
    });
  }

  async function loadDebugStorage() {
    try {
      debugStorage = await guiDebugStorageSummary();
      debugStorageError = null;
    } catch (error) {
      debugStorage = null;
      debugStorageError = error instanceof Error ? error.message : String(error);
    }
  }

  function openCleanupConfirm() {
    cleanupError = null;
    cleanupNotice = null;
    cleanupConfirmOpen = true;
    void loadDebugStorage();
  }

  function closeCleanupConfirm() {
    if (cleaningDebugStorage) return;
    cleanupConfirmOpen = false;
    cleanupError = null;
  }

  async function handleClearDebugStorage() {
    if (cleaningDebugStorage) return;
    cleaningDebugStorage = true;
    cleanupError = null;
    try {
      const result = await guiClearDebugStorage();
      await loadDebugStorage();
      if (result.failures.length > 0) {
        cleanupError = `已清理 ${formatBytes(result.bytesReclaimed)}，但有 ${result.failures.length} 项未能完成：${result.failures.map((failure) => failure.message).join('；')}`;
        return;
      }

      cleanupConfirmOpen = false;
      cleanupNotice = `已清理现有调试数据，释放 ${formatBytes(result.bytesReclaimed)}`;
    } catch (error) {
      cleanupError = `清理本地调试数据失败：${error instanceof Error ? error.message : String(error)}`;
    } finally {
      cleaningDebugStorage = false;
    }
  }

  async function handleExportedDiagnostics(result: GuiDiagnosticExport) {
    toastSuccess(`诊断材料已导出（${result.files.length} 个文件）`);
    try {
      await openPath(result.directory);
    } catch (openError) {
      try {
        await revealItemInDir(result.directory);
        logDiagnosticsPathAction('已在资源管理器中定位诊断目录', {
          area: 'diagnostics',
          operation: 'diagnostics.open_directory',
          outcome: 'revealed',
          directory: result.directory,
          directOpenError: openError instanceof Error ? openError.message : String(openError),
        });
      } catch (revealError) {
        const openMessage = openError instanceof Error ? openError.message : String(openError);
        const revealMessage = revealError instanceof Error ? revealError.message : String(revealError);
        toastWarning(`诊断材料已导出，但无法打开目录：${result.directory}（${openMessage}；${revealMessage}）`, 8_000);
      }
    }
    await loadDebugStorage();
  }
</script>

<div class="about-root">
  <!-- Hero -->
  <div class="about-hero">
    <div class="about-logo">
      <AppLogo size={48} />
    </div>
    <div class="about-hero-text">
      <span class="about-hero-name">{appName}</span>
      <span class="about-hero-tagline">零域网络代理客户端</span>
    </div>
    {#if loaded}
      <span class="about-version-badge">v{appVersion}</span>
    {:else}
      <span class="about-version-badge loading">...</span>
    {/if}
  </div>

  <div class="config-separator"></div>

  <!-- App info -->
  <div class="config-section">
    <div class="config-section-title" style="display:flex;align-items:center;justify-content:space-between;">
      <span>应用与构建身份</span>
      <Button variant="outline" size="xs" onclick={copyBuildIdentity}>复制构建身份</Button>
    </div>

    <div class="config-row">
      <span class="config-label">应用名称</span>
      <span class="config-value">{appName}</span>
    </div>

    <div class="config-row">
      <span class="config-label">客户端版本</span>
      <span class="config-value mono">
        v{appVersion}{#if buildInfo && buildInfo.client.gitCommit !== 'unknown'} ({buildInfo.client.gitCommit}{buildInfo.client.gitDirty ? '-dirty' : ''}){/if}
      </span>
    </div>

    {#if buildInfo}
      <div class="config-row">
        <span class="config-label">构建时间与模式</span>
        <span class="config-value mono">{buildInfo.client.buildTimeUtc} · {buildInfo.client.profile} ({buildInfo.client.target})</span>
      </div>

      {#if buildInfo.client.executablePath}
        <div class="config-row">
          <span class="config-label">客户端路径</span>
          <span class="config-value mono" style="word-break:break-all;">{buildInfo.client.executablePath} (PID {buildInfo.client.pid})</span>
        </div>
      {/if}

      <div class="config-row">
        <span class="config-label">内核身份</span>
        <span class="config-value mono">
          {buildInfo.kernel.version ?? '未记录版本'} · {buildInfo.kernel.running ? (buildInfo.kernel.managed ? `托管运行 (PID ${buildInfo.kernel.pid ?? '?'})` : '外部运行') : '未运行'}
        </span>
      </div>

      {#if buildInfo.kernel.executablePath}
        <div class="config-row">
          <span class="config-label">内核路径</span>
          <span class="config-value mono" style="word-break:break-all;">{buildInfo.kernel.executablePath}</span>
        </div>
      {/if}
    {:else}
      <div class="config-row">
        <span class="config-label">构建标识</span>
        <span class="config-value mono">org.zerodenet.znetsink</span>
      </div>
    {/if}
  </div>

  <div class="config-separator"></div>

  <!-- Resources -->
  <div class="config-section">
    <div class="config-section-title">资源</div>

    <div class="config-row">
      <span class="config-label">仓库地址</span>
      <a
        class="config-value mono link"
        href="https://github.com/zerodenet/znet-sink"
        target="_blank"
        rel="noopener noreferrer"
      >
        github.com/zerodenet/znet-sink
        <svg width="10" height="10" viewBox="0 0 10 10" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round" class="link-icon">
          <path d="M3 1H1v8h8V7"/>
          <path d="M6 1h3v3"/>
          <path d="M10 0L4.5 5.5"/>
        </svg>
      </a>
    </div>

    <div class="config-row">
      <span class="config-label">许可证</span>
      <span class="config-value">Mozilla Public License 2.0</span>
    </div>

    <div class="config-row">
      <span class="config-label">描述</span>
      <span class="config-value desc">ZNet Sink 是一款轻量级网络代理管理客户端，提供配置管理、订阅同步、实时连接监控、TUN 虚拟网卡等能力。</span>
    </div>
  </div>

  <!-- Update -->
  <div class="config-separator"></div>

  <div class="config-section">
    <div class="config-section-title">更新</div>

    {#if updater.checking}
      <div class="config-row">
        <span class="config-label">状态</span>
        <span class="config-value muted">检查中…</span>
      </div>
    {:else if updater.restartRequired}
      <div class="config-row">
        <span class="config-value">更新已安装，请重启应用。{updater.lastError ?? ''}</span>
        <Button size="sm" onclick={() => updater.restartApp()} disabled={updater.busy}>重启应用</Button>
      </div>
    {:else if updater.updateAvailable && updater.status !== 'error'}
      <div class="update-banner">
        <div class="update-banner-header">
          <svg width="14" height="14" viewBox="0 0 10 10" fill="none" stroke="#F59E0B" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <path d="M5 1.5v5M2.5 4L5 6.5 7.5 4"/>
            <line x1="1" y1="9" x2="9" y2="9"/>
          </svg>
          <span class="update-banner-title">新版本可用</span>
        </div>
        <div class="update-banner-body">
          <span>v{updater.latestVersion}（当前 v{updater.currentVersion}）</span>
          {#if updater.releaseNotes}
            <span class="update-notes">{updater.releaseNotes.slice(0, 200)}{updater.releaseNotes.length > 200 ? '…' : ''}</span>
          {/if}
        </div>
        {#if updater.downloading}
          <div class="update-progress">
            <div class="update-progress-bar">
              <div
                class="update-progress-fill"
                class:indeterminate={updater.progressPct == null}
                style={updater.progressPct != null ? `width: ${updater.progressPct}%` : ''}
              ></div>
            </div>
            <span class="update-progress-text">
              {updater.downloadLabel} · {updater.progressPct != null ? `${updater.progressPct}%` : '计算大小中'}
              · {formatBytes(updater.downloaded)}{updater.total != null ? ` / ${formatBytes(updater.total)}` : ''}
            </span>
          </div>
        {/if}
        <Button variant="default" size="sm"

          onclick={handleDownloadUpdate}
          disabled={updater.busy || updater.restartRequired}
        >
          {updater.downloading ? '下载中…' : '下载并安装'}
        </Button>
      </div>
    {:else}
      <div class="config-row">
        <span class="config-label">状态</span>
        <span class="config-value">{updater.status === 'error' ? (updater.lastError ?? '更新检查失败，请重试') : updater.status === 'up-to-date' ? '已是最新' : '尚未检查更新'}</span>
      </div>
      <div class="config-row">
        <span class="config-label"></span>
        <Button variant="outline" size="sm"  onclick={handleCheckUpdate} disabled={updater.busy}>
          <svg width="12" height="12" viewBox="0 0 12 12" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
            <polyline points="1 6 3 8 7 2"/>
            <path d="M11 6A5 5 0 1 1 9.6 2.4"/>
          </svg>
          <span>检查更新</span>
        </Button>
      </div>
    {/if}
  </div>

  <div class="config-separator"></div>

  <div class="config-section">
    <div class="config-section-title">故障诊断</div>
    <div class="config-row">
      <span class="config-label">诊断材料</span>
      <span class="config-value desc">先预览版本、状态与有界公共诊断事实。原始日志正文、未知字段、错误、原始文件及秘密均省略，原始本地记录保持不变。</span>
    </div>
    <div class="config-row">
      <span class="config-label">本地调试数据</span>
      {#if debugStorage}
        <span class="config-value mono">
          {formatBytes(debugStorage.totalBytes)} · {debugStorage.diagnosticExportCount} 个诊断包
        </span>
      {:else if debugStorageError}
        <span class="config-value storage-error" title={debugStorageError}>无法读取占用</span>
      {:else}
        <span class="config-value muted">计算中…</span>
      {/if}
    </div>
    <div class="config-row">
      <span class="config-label"></span>
      <div class="diagnostic-actions">
        {#if mobilePlatform.runtimePlatform !== 'desktop'}
          <NativeDiagnosticExport disabled={exportingDiagnostics || cleaningDebugStorage} />
        {:else}
        <DesktopDiagnosticExport disabled={cleaningDebugStorage} onbusy={(value) => exportingDiagnostics = value} onexported={handleExportedDiagnostics} />
        {/if}
        <Button variant="destructive" size="sm"  onclick={openCleanupConfirm} disabled={exportingDiagnostics || cleaningDebugStorage}>
          <span>清理本地调试数据</span>
        </Button>
      </div>
    </div>
    {#if cleanupNotice}
      <div class="cleanup-notice" role="status">{cleanupNotice}</div>
    {/if}
  </div>

  <!-- Footer -->
  <div class="about-footer">
    <span class="about-copyright">&copy; {new Date().getFullYear()} ZeroDenet. All rights reserved.</span>
  </div>
</div>

<DraggableModal
  title="清理本地调试数据"
  description="永久删除现有日志与应用生成的诊断包。"
  open={cleanupConfirmOpen}
  onClose={closeCleanupConfirm}
  closeDisabled={cleaningDebugStorage}
  width="min(480px, 90vw)"
>
  <div class="cleanup-confirm">
    <p class="cleanup-copy">本次将清理：</p>
    <ul class="cleanup-list">
      <li>应用日志、IPC 调试记录、界面生命周期日志和内核运行日志</li>
      <li>已导出的 {debugStorage?.diagnosticExportCount ?? 0} 个诊断材料目录</li>
    </ul>

    <div class="cleanup-size">
      <span>当前可清理空间</span>
      <strong>{debugStorage ? formatBytes(debugStorage.totalBytes) : '正在计算…'}</strong>
      {#if debugStorage}
        <small>
          活动日志 {formatBytes(debugStorage.liveLogBytes)}，诊断包 {formatBytes(debugStorage.diagnosticExportBytes)}
        </small>
      {/if}
    </div>

    <p class="cleanup-warning">
      代理配置、订阅、规则、应用设置和内核文件不会被删除。应用或内核继续运行时会按需生成新的日志。
    </p>

    {#if cleanupError}
      <div class="cleanup-error" role="alert">{cleanupError}</div>
    {/if}
  </div>

  {#snippet footer()}
    <Button variant="outline" onclick={closeCleanupConfirm} disabled={cleaningDebugStorage}>取消</Button>
    <Button variant="destructive" onclick={handleClearDebugStorage} disabled={cleaningDebugStorage}>
      {cleaningDebugStorage ? '清理中…' : '确认清理'}
    </Button>
  {/snippet}
</DraggableModal>

<style>
  .about-root {
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  /* ---- Hero ---- */
  .about-hero {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 12px 14px;
  }

  .about-logo {
    flex-shrink: 0;
  }

  .about-hero-text {
    display: flex;
    flex-direction: column;
    gap: 1px;
    flex: 1;
    min-width: 0;
  }

  .about-hero-name {
    font-size: 15px;
    font-weight: 700;
    letter-spacing: -0.02em;
    color: var(--foreground);
    line-height: 1.3;
  }

  .about-hero-tagline {
    font-size: 11px;
    color: var(--muted-foreground);
    opacity: 0.75;
  }

  .about-version-badge {
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    padding: 3px 8px;
    border-radius: 5px;
    font-size: 11px;
    font-weight: 600;
    font-family: var(--font-mono);
    background: var(--muted);
    color: var(--muted-foreground);
  }

  .about-version-badge.loading {
    opacity: 0.4;
  }

  /* ---- Shared: config helpers ---- */
  .config-separator {
    height: 1px;
    background: var(--border);
    margin: 0 12px;
  }

  .config-section {
    display: flex;
    flex-direction: column;
    padding: 8px 0;
  }

  .config-section-title {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.07em;
    text-transform: uppercase;
    color: var(--muted-foreground);
    padding: 0 12px 6px;
    opacity: 0.7;
  }

  .config-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 6px 12px;
    gap: 12px;
    transition: background 0.1s ease;
  }

  .config-row:hover {
    background: var(--muted);
  }

  .config-label {
    font-size: 12px;
    color: var(--muted-foreground);
    flex-shrink: 0;
    min-width: 72px;
  }

  .config-value {
    font-size: 12px;
    color: var(--foreground);
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: min(360px, 65%);
    user-select: text;
  }

  .config-value.mono {
    font-family: var(--font-mono);
    font-size: 12px;
    color: var(--muted-foreground);
  }

  .config-value.desc {
    white-space: normal;
    text-align: right;
    line-height: 1.45;
    font-size: 11.5px;
    max-width: 240px;
    color: var(--muted-foreground);
  }

  .config-value.link {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--primary);
    text-decoration: none;
    cursor: pointer;
    transition: opacity 0.12s ease;
  }

  .config-value.link:hover {
    opacity: 0.8;
  }

  .link-icon {
    flex-shrink: 0;
    opacity: 0.5;
  }

  .config-value.muted {
    color: var(--muted-foreground);
    opacity: 0.6;
  }

  /* ---- Update banner ---- */
  .update-banner {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 4px 12px;
    padding: 12px;
    border-radius: 8px;
    border: 1px solid rgba(245, 158, 11, 0.25);
    background: rgba(245, 158, 11, 0.06);
  }

  .update-banner-header {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .update-banner-title {
    font-size: 13px;
    font-weight: 700;
    color: #D97706;
  }

  .update-banner-body {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
    color: var(--foreground);
    line-height: 1.5;
  }

  .update-notes {
    font-size: 11px;
    color: var(--muted-foreground);
    line-height: 1.45;
    white-space: pre-line;
  }

  .update-progress {
    display: flex;
    flex-direction: column;
    gap: 5px;
  }

  .update-progress-bar {
    height: 4px;
    border-radius: 2px;
    background: rgba(245, 158, 11, 0.18);
    overflow: hidden;
  }

  .update-progress-fill {
    height: 100%;
    background: #D97706;
    border-radius: 2px;
    transition: width 0.2s ease;
  }

  .update-progress-fill.indeterminate {
    width: 30%;
    animation: about-indeterminate 1.2s ease-in-out infinite;
  }

  @keyframes about-indeterminate {
    0% { transform: translateX(-100%); }
    100% { transform: translateX(400%); }
  }

  .update-progress-text {
    font-size: 11px;
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
    color: var(--muted-foreground);
  }

  .diagnostic-actions {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: 4px;
  }

  .storage-error {
    color: var(--destructive);
  }

  .cleanup-notice {
    margin: 2px 12px 4px 96px;
    color: var(--muted-foreground);
    font-size: 11px;
    line-height: 1.4;
    text-align: right;
  }

  .cleanup-confirm {
    display: flex;
    flex-direction: column;
    gap: 12px;
    color: var(--foreground);
    font-size: 12px;
  }

  .cleanup-copy,
  .cleanup-warning {
    margin: 0;
    line-height: 1.55;
  }

  .cleanup-list {
    display: flex;
    flex-direction: column;
    gap: 5px;
    margin: -4px 0 0;
    padding-left: 20px;
    color: var(--muted-foreground);
    line-height: 1.5;
  }

  .cleanup-size {
    display: grid;
    grid-template-columns: 1fr auto;
    align-items: baseline;
    gap: 3px 12px;
    padding: 10px 12px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--muted);
  }

  .cleanup-size strong {
    font-family: var(--font-mono);
    font-size: 13px;
  }

  .cleanup-size small {
    grid-column: 1 / -1;
    color: var(--muted-foreground);
    line-height: 1.4;
  }

  .cleanup-warning {
    color: var(--muted-foreground);
  }

  .cleanup-error {
    padding: 9px 10px;
    border: 1px solid color-mix(in srgb, var(--destructive) 35%, transparent);
    border-radius: 7px;
    background: color-mix(in srgb, var(--destructive) 8%, transparent);
    color: var(--destructive);
    line-height: 1.5;
    overflow-wrap: anywhere;
  }

  /* ---- Footer ---- */
  .about-footer {
    margin-top: auto;
    padding: 10px 12px;
    border-top: 1px solid var(--border);
    text-align: center;
  }

  .about-copyright {
    font-size: 11px;
    color: var(--muted-foreground);
    opacity: 0.5;
  }
</style>
