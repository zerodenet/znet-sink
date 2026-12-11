<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import { open as openFile } from '@tauri-apps/plugin-dialog';
  import {
    AlertTriangle,
    FileText,
    FolderOpen,
    Pencil,
    Plus,
    RefreshCw,
    RotateCcw,
    Save,
    Search,
    Trash2,
  } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Dialog from '$lib/components/ui/dialog';
  import { Input } from '$lib/components/ui/input';
  import { Switch } from '$lib/components/ui/switch';
  import { getAppErrorMessage } from '$lib/services/core';
  import {
    getHostsSnapshot,
    reloadMountedHostsFiles,
    saveHostsConfig,
  } from '$lib/services/hosts';
  import { proxyConfigSignal } from '$lib/services/proxy-config-signal.svelte';
  import {
    cloneHostsConfig,
    isLikelyIpAddress,
    normalizeHostPattern,
    parseHostAddressesInput,
    type ClientHostsConfig,
    type ClientHostsEntry,
    type ClientMountedHostsFile,
    type HostsSnapshot,
    type MountedHostsFileStatus,
  } from '$lib/types/hosts';

  let loading = $state(true);
  let saving = $state(false);
  let reloading = $state(false);
  let error = $state('');
  let statusMessage = $state('');
  let snapshot = $state<HostsSnapshot | null>(null);
  let draft = $state<ClientHostsConfig>({ entries: [], mountedFiles: [] });
  let acceptedKey = $state('');
  let searchQuery = $state('');
  let expandedWarningIds = $state<Record<string, boolean>>({});

  // Entry dialog state
  let entryDialogOpen = $state(false);
  let editingEntryId = $state<string | null>(null);
  let entryPatternDraft = $state('');
  let entryAddressesDraft = $state('');
  let entryCommentDraft = $state('');
  let entryDialogError = $state('');

  // Mounted file dialog state
  let mountDialogOpen = $state(false);
  let mountNameDraft = $state('');
  let mountPathDraft = $state('');
  let mountDialogError = $state('');

  let alive = true;

  const currentKey = $derived(JSON.stringify(draft));
  const dirty = $derived(snapshot !== null && currentKey !== acceptedKey);

  const systemHostsAlreadyMounted = $derived.by(() => {
    const sysPath = snapshot?.systemHostsPath;
    if (!sysPath) return false;
    const target = normalizePathKey(sysPath);
    return draft.mountedFiles.some((file) => normalizePathKey(file.path) === target);
  });

  const fileStatusById = $derived.by(() => {
    const map = new Map<string, MountedHostsFileStatus>();
    for (const st of snapshot?.mountedFileStatuses ?? []) {
      map.set(st.id, st);
    }
    return map;
  });

  const filteredEffectiveEntries = $derived.by(() => {
    const list = snapshot?.effectiveEntries ?? [];
    const q = searchQuery.trim().toLowerCase();
    if (!q) return list;
    return list.filter(
      (entry) =>
        entry.pattern.toLowerCase().includes(q)
        || entry.sourceLabel.toLowerCase().includes(q)
        || entry.addresses.some((ip) => ip.toLowerCase().includes(q)),
    );
  });

  function normalizePathKey(path: string): string {
    return path.trim().replace(/\\/g, '/').toLowerCase();
  }

  function makeId(prefix: string): string {
    if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
      return `${prefix}-${crypto.randomUUID().slice(0, 8)}`;
    }
    return `${prefix}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 6)}`;
  }

  function applySnapshot(next: HostsSnapshot, resetDraft = true) {
    snapshot = next;
    if (resetDraft) {
      draft = cloneHostsConfig(next.config);
      acceptedKey = JSON.stringify(draft);
    }
  }

  async function load(resetDraft = true) {
    loading = true;
    error = '';
    try {
      const next = await getHostsSnapshot();
      if (!alive) return;
      applySnapshot(next, resetDraft);
    } catch (cause) {
      if (!alive) return;
      error = getAppErrorMessage(cause, '读取 Hosts 配置失败');
    } finally {
      if (alive) loading = false;
    }
  }

  function discardDraft() {
    if (!snapshot) return;
    draft = cloneHostsConfig(snapshot.config);
    acceptedKey = JSON.stringify(draft);
    error = '';
    statusMessage = '';
  }

  async function save() {
    if (saving || reloading || !dirty) return;
    saving = true;
    error = '';
    statusMessage = '';
    try {
      const [next, outcome] = await saveHostsConfig(cloneHostsConfig(draft));
      if (!alive) return;
      applySnapshot(next, true);
      if (outcome && outcome.status === 'succeeded') {
        statusMessage = '已保存并热重载到运行中的 Zero 内核。';
      } else if (outcome && outcome.status === 'not-submitted') {
        statusMessage = '已保存；将在下次连接或启动内核时自动生效。';
      } else if (outcome?.message) {
        statusMessage = outcome.message;
      } else {
        statusMessage = 'Hosts 配置已保存。';
      }
    } catch (cause) {
      if (!alive) return;
      error = getAppErrorMessage(cause, '保存 Hosts 配置失败，当前草稿已保留');
    } finally {
      if (alive) saving = false;
    }
  }

  async function reloadMounted() {
    if (saving || reloading) return;
    reloading = true;
    error = '';
    statusMessage = '';
    try {
      const [next, outcome] = await reloadMountedHostsFiles();
      if (!alive) return;
      applySnapshot(next, !dirty);
      if (outcome?.status === 'succeeded') {
        statusMessage = '已重新读取挂载的 Hosts 文件并热重载生效。';
      } else if (outcome?.status === 'not-submitted') {
        statusMessage = '已重新读取挂载的 Hosts 文件；将在下次启动内核时生效。';
      } else if (outcome?.message) {
        statusMessage = outcome.message;
      } else {
        statusMessage = '已重新读取挂载的 Hosts 文件。';
      }
    } catch (cause) {
      if (!alive) return;
      error = getAppErrorMessage(cause, '重新读取挂载 Hosts 文件失败');
    } finally {
      if (alive) reloading = false;
    }
  }

  // ── Manual Entry Dialog ──

  function openAddEntry() {
    editingEntryId = null;
    entryPatternDraft = '';
    entryAddressesDraft = '';
    entryCommentDraft = '';
    entryDialogError = '';
    entryDialogOpen = true;
  }

  function openEditEntry(entry: ClientHostsEntry) {
    editingEntryId = entry.id;
    entryPatternDraft = entry.pattern;
    entryAddressesDraft = entry.addresses.join(', ');
    entryCommentDraft = entry.comment ?? '';
    entryDialogError = '';
    entryDialogOpen = true;
  }

  function saveEntryDialog() {
    const normalized = normalizeHostPattern(entryPatternDraft);
    if (!normalized.ok) {
      entryDialogError = normalized.error;
      return;
    }
    const addresses = parseHostAddressesInput(entryAddressesDraft);
    if (addresses.length === 0) {
      entryDialogError = '请至少填写一个 IPv4 或 IPv6 地址';
      return;
    }
    const invalidIp = addresses.find((ip) => !isLikelyIpAddress(ip));
    if (invalidIp) {
      entryDialogError = `无效 IP 地址「${invalidIp}」`;
      return;
    }

    const existing = editingEntryId
      ? draft.entries.find((item) => item.id === editingEntryId)
      : undefined;
    const willBeEnabled = existing ? existing.enabled : true;

    if (
      willBeEnabled
      && draft.entries.some(
        (item) =>
          item.id !== editingEntryId
          && item.enabled
          && item.pattern.toLowerCase() === normalized.value,
      )
    ) {
      entryDialogError = `已存在启用中的重复域名「${normalized.value}」`;
      return;
    }

    const comment = entryCommentDraft.trim() || undefined;
    if (editingEntryId) {
      draft.entries = draft.entries.map((item) =>
        item.id === editingEntryId
          ? {
              ...item,
              pattern: normalized.value,
              addresses,
              ...(comment ? { comment } : { comment: undefined }),
            }
          : item,
      );
    } else {
      draft.entries = [
        ...draft.entries,
        {
          id: makeId('host'),
          pattern: normalized.value,
          addresses,
          enabled: true,
          ...(comment ? { comment } : {}),
        },
      ];
    }
    entryDialogOpen = false;
    statusMessage = '';
  }

  function toggleEntry(id: string, enabled: boolean) {
    draft.entries = draft.entries.map((item) =>
      item.id === id ? { ...item, enabled } : item,
    );
    statusMessage = '';
  }

  function removeEntry(id: string) {
    draft.entries = draft.entries.filter((item) => item.id !== id);
    statusMessage = '';
  }

  // ── Mounted Hosts File Actions ──

  function mountSystemHosts() {
    if (!snapshot?.systemHostsPath || systemHostsAlreadyMounted) return;
    draft.mountedFiles = [
      ...draft.mountedFiles,
      {
        id: makeId('mount'),
        name: '系统 Hosts',
        path: snapshot.systemHostsPath,
        enabled: true,
      },
    ];
    statusMessage = '';
  }

  async function pickMountedFile() {
    try {
      const selected = await openFile({
        multiple: false,
        directory: false,
        title: '选择要只读挂载的 Hosts 文件',
      });
      if (!selected) return;
      const pickedPath = Array.isArray(selected) ? selected[0] : selected;
      if (!pickedPath) return;
      addMountedFile(deriveFileName(pickedPath), pickedPath);
    } catch {
      openManualMountDialog();
    }
  }

  function openManualMountDialog() {
    mountNameDraft = '';
    mountPathDraft = '';
    mountDialogError = '';
    mountDialogOpen = true;
  }

  function deriveFileName(path: string): string {
    const cleaned = path.trim().replace(/[\\/]+$/, '');
    const parts = cleaned.split(/[\\/]/);
    return parts[parts.length - 1] || 'hosts';
  }

  function addMountedFile(name: string, path: string): boolean {
    const trimmedPath = path.trim();
    if (!trimmedPath) {
      mountDialogError = '请输入 Hosts 文件路径';
      return false;
    }
    const key = normalizePathKey(trimmedPath);
    if (draft.mountedFiles.some((file) => normalizePathKey(file.path) === key)) {
      const msg = `该文件已在挂载列表中：${trimmedPath}`;
      if (mountDialogOpen) mountDialogError = msg;
      else error = msg;
      return false;
    }
    const trimmedName = name.trim() || deriveFileName(trimmedPath);
    draft.mountedFiles = [
      ...draft.mountedFiles,
      {
        id: makeId('mount'),
        name: trimmedName,
        path: trimmedPath,
        enabled: true,
      },
    ];
    statusMessage = '';
    error = '';
    return true;
  }

  function saveMountDialog() {
    if (addMountedFile(mountNameDraft, mountPathDraft)) {
      mountDialogOpen = false;
    }
  }

  function toggleMountedFile(id: string, enabled: boolean) {
    draft.mountedFiles = draft.mountedFiles.map((file) =>
      file.id === id ? { ...file, enabled } : file,
    );
    statusMessage = '';
  }

  function removeMountedFile(id: string) {
    draft.mountedFiles = draft.mountedFiles.filter((file) => file.id !== id);
    statusMessage = '';
  }

  function toggleWarnings(id: string) {
    expandedWarningIds = {
      ...expandedWarningIds,
      [id]: !expandedWarningIds[id],
    };
  }

  onMount(() => {
    void load(true);
    const offProfile = proxyConfigSignal.onActiveChanged(() => {
      void load(!dirty);
    });
    return () => {
      offProfile();
    };
  });

  onDestroy(() => {
    alive = false;
  });
</script>

<div class="hosts-root" data-testid="hosts-settings-section">
  <div class="hosts-head">
    <div>
      <h2>Hosts 映射</h2>
      <p>
        客户端静态域名映射与只读挂载文件，对所有代理配置生效。优先级：手动覆盖 &gt; 挂载文件 &gt; 当前配置，且优先于 DNS 缓存、Fake-IP 与上游解析器。
      </p>
    </div>
    <div class="hosts-head-actions">
      {#if draft.mountedFiles.length > 0 && !dirty}
        <Button
          type="button"
          variant="outline"
          size="sm"
          onclick={reloadMounted}
          disabled={loading || saving || reloading}
        >
          <RefreshCw class={reloading ? 'spin' : ''} />
          {reloading ? '重新读取中…' : '重新读取并应用'}
        </Button>
      {/if}
      {#if dirty}
        <Button
          type="button"
          variant="outline"
          size="sm"
          onclick={discardDraft}
          disabled={saving}
        >
          <RotateCcw />还原
        </Button>
      {/if}
      <Button
        type="button"
        size="sm"
        onclick={save}
        disabled={loading || saving || reloading || !dirty}
        data-testid="hosts-save-button"
      >
        <Save />{saving ? '应用中…' : '保存并应用'}
      </Button>
      <Button
        type="button"
        variant="ghost"
        size="icon-sm"
        onclick={() => load(!dirty)}
        disabled={loading || saving || reloading}
        aria-label="刷新 Hosts 状态"
      >
        <RefreshCw class={loading ? 'spin' : ''} />
      </Button>
    </div>
  </div>

  {#if error}
    <div class="banner error" role="alert">
      <AlertTriangle size={14} />
      <span>{error}</span>
    </div>
  {/if}

  {#if statusMessage}
    <div class="banner info" role="status">
      <span>{statusMessage}</span>
    </div>
  {/if}

  {#if loading && !snapshot}
    <div class="empty-state">加载 Hosts 配置中…</div>
  {:else}
    <!-- Mounted Hosts Files -->
    <section class="hosts-card" data-testid="hosts-mounted-files-section">
      <div class="card-head">
        <div>
          <div class="card-title">挂载 Hosts 文件（只读）</div>
          <p class="card-desc">
            直接挂载本机系统 Hosts 或外部自定义 hosts 文件，客户端只读取不修改原文件；外部文件变更后可点击「重新读取并应用」热更新。
          </p>
        </div>
        <div class="card-actions">
          <Button
            type="button"
            variant="outline"
            size="xs"
            onclick={mountSystemHosts}
            disabled={!snapshot?.systemHostsPath || systemHostsAlreadyMounted || saving}
            data-testid="hosts-mount-system-btn"
          >
            <FileText size={13} />
            {systemHostsAlreadyMounted ? '已挂载系统 Hosts' : '挂载系统 Hosts'}
          </Button>
          <Button
            type="button"
            variant="outline"
            size="xs"
            onclick={pickMountedFile}
            disabled={saving}
          >
            <FolderOpen size={13} />选择文件
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="xs"
            onclick={openManualMountDialog}
            disabled={saving}
            data-testid="hosts-add-mount-path-btn"
          >
            <Plus size={13} />填写路径
          </Button>
        </div>
      </div>

      {#if snapshot?.systemHostsPath}
        <div class="sys-path-hint">
          <span>系统默认路径：</span>
          <code class="mono">{snapshot.systemHostsPath}</code>
          <span class="pill" class:pill-warn={!snapshot.systemHostsReadable}>
            {snapshot.systemHostsReadable ? '可读' : '不可读'}
          </span>
        </div>
      {/if}

      {#if draft.mountedFiles.length === 0}
        <div class="empty-state">暂未挂载外部 Hosts 文件。</div>
      {:else}
        <div class="item-list">
          {#each draft.mountedFiles as file (file.id)}
            {@const st = fileStatusById.get(file.id)}
            <div class="item-row">
              <div class="item-main">
                <div class="item-title-line">
                  <strong class="item-name">{file.name}</strong>
                  <span class="pill">只读</span>
                  {#if !file.enabled}
                    <span class="pill">已停用</span>
                  {:else if !st}
                    <span class="pill">待保存读取</span>
                  {:else if st.readable}
                    <span class="pill pill-ok">{st.entryCount} 条</span>
                    {#if st.warningCount > 0}
                      <Button
                        type="button"
                        variant="ghost"
                        size="xs"
                        onclick={() => toggleWarnings(file.id)}
                      >
                        跳过 {st.warningCount} 行异常
                      </Button>
                    {/if}
                  {:else}
                    <span class="pill pill-danger">读取失败</span>
                  {/if}
                </div>
                <div class="item-sub mono" title={file.path}>{file.path}</div>
                {#if st?.error}
                  <div class="item-error">{st.error}</div>
                {/if}
                {#if st && st.warningCount > 0 && expandedWarningIds[file.id]}
                  <div class="warning-box">
                    {#each st.warnings as w (w.lineNumber + '-' + w.message)}
                      <div>第 {w.lineNumber} 行：{w.message}</div>
                    {/each}
                  </div>
                {/if}
              </div>
              <div class="item-controls">
                <Switch
                  checked={file.enabled}
                  onCheckedChange={(checked) => toggleMountedFile(file.id, checked)}
                  aria-label={`启用挂载文件 ${file.name}`}
                />
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  onclick={() => removeMountedFile(file.id)}
                  aria-label={`移除挂载文件 ${file.name}`}
                >
                  <Trash2 size={14} />
                </Button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- Manual Host Overrides -->
    <section class="hosts-card" data-testid="hosts-manual-entries-section">
      <div class="card-head">
        <div>
          <div class="card-title">自定义 Hosts 覆盖（{draft.entries.length}）</div>
          <p class="card-desc">
            支持精确域名（如 <code>app.internal</code>）与前导通配符子域（如 <code>*.corp.internal</code>），支持同时填写多个 IPv4 / IPv6 地址。
          </p>
        </div>
        <Button
          type="button"
          variant="outline"
          size="xs"
          onclick={openAddEntry}
          disabled={saving}
          data-testid="hosts-add-entry-btn"
        >
          <Plus size={13} />添加条目
        </Button>
      </div>

      {#if draft.entries.length === 0}
        <div class="empty-state">暂无自定义 Hosts 条目。点击右上角「添加条目」新增静态解析覆盖。</div>
      {:else}
        <div class="item-list">
          {#each draft.entries as entry (entry.id)}
            <div class="item-row" class:row-muted={!entry.enabled}>
              <div class="item-main">
                <div class="item-title-line">
                  <code class="mono item-pattern">{entry.pattern}</code>
                  {#if entry.pattern.startsWith('*.')}
                    <span class="pill">通配符</span>
                  {/if}
                  {#if !entry.enabled}
                    <span class="pill">已停用</span>
                  {/if}
                </div>
                <div class="item-sub mono">{entry.addresses.join(' , ')}</div>
                {#if entry.comment}
                  <div class="item-comment">{entry.comment}</div>
                {/if}
              </div>
              <div class="item-controls">
                <Switch
                  checked={entry.enabled}
                  onCheckedChange={(checked) => toggleEntry(entry.id, checked)}
                  aria-label={`启用 Hosts ${entry.pattern}`}
                />
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  onclick={() => openEditEntry(entry)}
                  aria-label={`编辑 Hosts ${entry.pattern}`}
                >
                  <Pencil size={14} />
                </Button>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-sm"
                  onclick={() => removeEntry(entry.id)}
                  aria-label={`删除 Hosts ${entry.pattern}`}
                >
                  <Trash2 size={14} />
                </Button>
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>

    <!-- Effective Merged Preview -->
    <section class="hosts-card" data-testid="hosts-effective-preview-section">
      <div class="card-head">
        <div>
          <div class="card-title">
            最终生效预览（{snapshot?.effectiveEntries.length ?? 0} 条）
          </div>
          <p class="card-desc">
            展示当前已保存配置与{#if snapshot?.activeProfileName}活动配置「{snapshot.activeProfileName}」{:else}代理配置{/if}合成后的实际静态映射表。{#if dirty}（有未保存草稿，保存后将刷新此表）{/if}
          </p>
        </div>
        <div class="search-wrap">
          <Search size={13} class="search-icon" />
          <Input
            bind:value={searchQuery}
            placeholder="筛选域名、IP 或来源"
            class="h-7 pl-7 text-xs w-[190px]"
            aria-label="筛选生效 Hosts 条目"
          />
        </div>
      </div>

      {#if snapshot?.hasWildcardEntries}
        <div class="wildcard-note">
          当前包含 <code>*.domain</code> 通配符子域条目，需运行支持通配符 Hosts 的 Zero 内核方可匹配子域。
        </div>
      {/if}

      {#if (snapshot?.effectiveEntries.length ?? 0) === 0}
        <div class="empty-state">当前没有生效的静态 Hosts 映射。</div>
      {:else if filteredEffectiveEntries.length === 0}
        <div class="empty-state">没有匹配「{searchQuery}」的条目。</div>
      {:else}
        <div class="effective-list">
          {#each filteredEffectiveEntries as row (row.pattern)}
            <div class="effective-row">
              <div class="effective-left">
                <code class="mono item-pattern">{row.pattern}</code>
                {#if row.wildcard}<span class="pill">通配符</span>{/if}
                <span class="mono effective-ips">{row.addresses.join(', ')}</span>
              </div>
              <div class="effective-right">
                <span
                  class="pill"
                  class:pill-ok={row.sourceKind === 'manual'}
                >
                  {row.sourceLabel}
                </span>
                {#if row.overriddenSources && row.overriddenSources.length > 0}
                  <span class="override-note" title={`覆盖：${row.overriddenSources.join('、')}`}>
                    覆盖 {row.overriddenSources.length} 层
                  </span>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </section>
  {/if}
</div>

<!-- Add / Edit Manual Entry Dialog -->
<Dialog.Root bind:open={entryDialogOpen}>
  <Dialog.Content class="max-w-[460px]">
    <Dialog.Header>
      <Dialog.Title>{editingEntryId ? '编辑 Hosts 条目' : '添加 Hosts 条目'}</Dialog.Title>
      <Dialog.Description>
        支持精确域名（如 app.internal）或前导通配符子域（如 *.corp.internal）。
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Body>
      <div class="dialog-form">
        <label class="field">
          <span>域名或通配符</span>
          <Input
            bind:value={entryPatternDraft}
            placeholder="例如 app.internal 或 *.corp.internal"
            data-testid="hosts-entry-pattern-input"
          />
        </label>
        <label class="field">
          <span>IP 地址（多个可用逗号或空格分隔）</span>
          <Input
            bind:value={entryAddressesDraft}
            placeholder="例如 192.168.1.50, fd00::50"
            data-testid="hosts-entry-addresses-input"
          />
        </label>
        <label class="field">
          <span>备注（可选）</span>
          <Input
            bind:value={entryCommentDraft}
            placeholder="例如 本地测试网关"
          />
        </label>
        {#if entryDialogError}
          <div class="item-error" role="alert">{entryDialogError}</div>
        {/if}
      </div>
    </Dialog.Body>
    <Dialog.Footer>
      <Button type="button" variant="outline" onclick={() => (entryDialogOpen = false)}>取消</Button>
      <Button type="button" onclick={saveEntryDialog} data-testid="hosts-entry-confirm-btn">确定</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<!-- Manual Mount Path Dialog -->
<Dialog.Root bind:open={mountDialogOpen}>
  <Dialog.Content class="max-w-[460px]">
    <Dialog.Header>
      <Dialog.Title>添加挂载 Hosts 文件</Dialog.Title>
      <Dialog.Description>
        填写本地标准 hosts 文件的绝对路径；客户端仅只读解析，不会修改原文件。
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Body>
      <div class="dialog-form">
        <label class="field">
          <span>显示名称（可选）</span>
          <Input
            bind:value={mountNameDraft}
            placeholder="例如 公司内网 Hosts"
            data-testid="hosts-mount-name-input"
          />
        </label>
        <label class="field">
          <span>文件绝对路径</span>
          <Input
            bind:value={mountPathDraft}
            placeholder={snapshot?.systemHostsPath ?? '/etc/hosts'}
            data-testid="hosts-mount-path-input"
          />
        </label>
        {#if mountDialogError}
          <div class="item-error" role="alert">{mountDialogError}</div>
        {/if}
      </div>
    </Dialog.Body>
    <Dialog.Footer>
      <Button type="button" variant="outline" onclick={() => (mountDialogOpen = false)}>取消</Button>
      <Button type="button" onclick={saveMountDialog} data-testid="hosts-mount-confirm-btn">添加</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  .hosts-root {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .hosts-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .hosts-head h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 600;
    color: var(--foreground);
  }

  .hosts-head p {
    margin: 4px 0 0;
    font-size: 12px;
    color: var(--muted-foreground);
    max-width: 640px;
    line-height: 1.5;
  }

  .hosts-head-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .banner {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 9px 12px;
    border-radius: 8px;
    font-size: 12px;
    border: 1px solid var(--border);
  }

  .banner.error {
    color: var(--destructive);
    background: color-mix(in srgb, var(--destructive) 8%, transparent);
    border-color: color-mix(in srgb, var(--destructive) 30%, var(--border));
  }

  .banner.info {
    color: var(--foreground);
    background: color-mix(in srgb, var(--primary) 7%, transparent);
    border-color: color-mix(in srgb, var(--primary) 24%, var(--border));
  }

  .hosts-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px;
    border-radius: 10px;
    border: 1px solid var(--border);
    background: var(--card);
  }

  .card-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
    flex-wrap: wrap;
  }

  .card-title {
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
  }

  .card-desc {
    margin: 3px 0 0;
    font-size: 11.5px;
    color: var(--muted-foreground);
    line-height: 1.45;
  }

  .card-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .sys-path-hint {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
    font-size: 11.5px;
    color: var(--muted-foreground);
    padding: 6px 10px;
    border-radius: 7px;
    background: color-mix(in srgb, var(--muted) 50%, transparent);
  }

  .item-list {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .item-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 12px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--muted) 25%, transparent);
  }

  .row-muted {
    opacity: 0.65;
  }

  .item-main {
    min-width: 0;
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .item-title-line {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .item-name,
  .item-pattern {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--foreground);
    word-break: break-all;
  }

  .item-sub {
    font-size: 11.5px;
    color: var(--muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .item-comment {
    font-size: 11.5px;
    color: var(--muted-foreground);
  }

  .item-error {
    font-size: 11.5px;
    color: var(--destructive);
  }

  .warning-box {
    margin-top: 4px;
    padding: 6px 8px;
    border-radius: 6px;
    font-size: 11px;
    color: var(--muted-foreground);
    background: color-mix(in srgb, var(--warning) 10%, transparent);
    border: 1px solid color-mix(in srgb, var(--warning) 28%, var(--border));
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .item-controls {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  .pill {
    display: inline-flex;
    align-items: center;
    padding: 1px 7px;
    border-radius: 999px;
    font-size: 10.5px;
    font-weight: 500;
    background: var(--muted);
    color: var(--muted-foreground);
  }

  .pill-ok {
    background: color-mix(in srgb, var(--primary) 13%, transparent);
    color: var(--primary);
  }

  .pill-warn {
    background: color-mix(in srgb, var(--warning) 16%, transparent);
    color: var(--warning);
  }

  .pill-danger {
    background: color-mix(in srgb, var(--destructive) 14%, transparent);
    color: var(--destructive);
  }

  .empty-state {
    padding: 14px;
    text-align: center;
    font-size: 12px;
    color: var(--muted-foreground);
    border-radius: 8px;
    border: 1px dashed var(--border);
  }

  .search-wrap {
    position: relative;
    display: flex;
    align-items: center;
  }

  .search-wrap :global(.search-icon) {
    position: absolute;
    left: 8px;
    color: var(--muted-foreground);
    pointer-events: none;
  }

  .wildcard-note {
    font-size: 11.5px;
    color: var(--muted-foreground);
    padding: 7px 10px;
    border-radius: 7px;
    background: color-mix(in srgb, var(--muted) 45%, transparent);
  }

  .effective-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 260px;
    overflow-y: auto;
    padding-right: 2px;
  }

  .effective-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
    padding: 7px 10px;
    border-radius: 7px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--muted) 22%, transparent);
    font-size: 12px;
  }

  .effective-left,
  .effective-right {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    min-width: 0;
  }

  .effective-ips {
    font-size: 11.5px;
    color: var(--muted-foreground);
  }

  .override-note {
    font-size: 11px;
    color: var(--muted-foreground);
  }

  .dialog-form {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 5px;
    font-size: 12px;
    color: var(--foreground);
  }

  .mono {
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
  }

  :global(.spin) {
    animation: hosts-spin 0.9s linear infinite;
  }

  @keyframes hosts-spin {
    from {
      transform: rotate(0deg);
    }
    to {
      transform: rotate(360deg);
    }
  }
</style>
