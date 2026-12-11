<script lang="ts">
  import { History } from '@lucide/svelte';
  import type { ToolJobsState } from './state.svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Dialog from '$lib/components/ui/dialog';

  let { jobs, notices = false }: { jobs: ToolJobsState; notices?: boolean } = $props();
  let open = $state(false);
  let selectedId = $state<number | null>(null);
  const history = $derived(jobs.history());
  const selected = $derived(history.find((job) => job.id === selectedId) ?? history[0] ?? null);
  const labels: Record<string, string> = {
    dns_lookup: 'DNS 查询',
    dns_cache: 'DNS 缓存',
    fake_ip_lookup: 'Fake-IP 查询',
    fake_ip_clear: 'Fake-IP 清理',
    route_trace: '路由评估',
  };
  const states: Record<string, string> = {
    queued: '排队',
    running: '执行中',
    cancelling: '停止中',
    completed: '完成',
    failed: '失败',
    timed_out: '超时',
    cancelled: '取消',
    invalidated_by_config_change: '配置已变',
    invalidated_by_core_restart: '内核已重启',
  };

  function stateTone(state: string): 'ok' | 'err' | 'warn' | 'muted' {
    if (state === 'completed') return 'ok';
    if (state === 'failed') return 'err';
    if (state === 'timed_out' || state === 'running' || state === 'cancelling') return 'warn';
    return 'muted';
  }

  function formatShortTime(ts: number): string {
    if (!Number.isFinite(ts) || ts <= 0) return '—';
    return new Date(ts).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit', second: '2-digit' });
  }
</script>

{#if notices && jobs.error}
  <div role="status" class="scope-notice"><span>{jobs.error}</span><Button variant="outline" onclick={() => { void jobs.init().then(() => jobs.refreshScope()).catch(() => {}); }}>重新核对</Button></div>
{/if}
{#if notices && jobs.unsupportedIdentity}
  <p role="status">部分任务身份无法无损表示，未加入当前结果或控制目标；已提交操作保持未确认，不会自动重放。需宿主提供受支持的身份格式后重新核对。</p>
{/if}
{#if !notices && history.length}
  <Dialog.Root bind:open onOpenChange={(next) => { if (next) selectedId = history[0]?.id ?? null; }}>
    <Dialog.Trigger>
      {#snippet child({ props })}
        <Button {...props} variant="ghost" size="icon-sm" aria-label={`任务历史（${history.length}）`} title={`任务历史（${history.length}）`}><History /></Button>
      {/snippet}
    </Dialog.Trigger>
    <Dialog.Content class="max-w-3xl">
      <Dialog.Header>
        <Dialog.Title>任务历史</Dialog.Title>
        <Dialog.Description>历史记录仅供追溯，不代表当前网络状态。</Dialog.Description>
      </Dialog.Header>
      <Dialog.Body>
        <div class="history-layout">
          <div class="history-list" role="group" aria-label="历史任务">
            {#each history as job (job.id)}
              {@const active = selected?.id === job.id}
              {@const kindLabel = labels[job.kind] ?? job.kind}
              {@const stateLabel = states[job.state] ?? job.state}
              <button
                data-slot="surface-button"
                type="button"
                class="history-row"
                class:active
                aria-pressed={active}
                aria-label={`#${job.id} · ${kindLabel} · ${stateLabel}`}
                onclick={() => { selectedId = job.id; }}
              >
                <span class="history-row-top">
                  <span class="history-row-title">
                    <span class="history-id">#{job.id}</span>
                    <span>{kindLabel}</span>
                  </span>
                  <span class="history-state tone-{stateTone(job.state)}">{stateLabel}</span>
                </span>
                <span class="history-row-sub">
                  <span class="history-subject" title={job.subject || '未提供'}>{job.subject || '未提供目标'}</span>
                  <span class="history-time">{formatShortTime(job.updatedAtUnixMs)}</span>
                </span>
              </button>
            {/each}
          </div>

          <div class="history-detail">
            {#if selected}
              {@const kindLabel = labels[selected.kind] ?? selected.kind}
              {@const stateLabel = states[selected.state] ?? selected.state}
              <div class="detail-head">
                <div class="detail-title">
                  <span class="history-id">#{selected.id}</span>
                  <strong>{kindLabel}</strong>
                  <span class="history-state tone-{stateTone(selected.state)}">{stateLabel}</span>
                </div>
                <span class="detail-time">{new Date(selected.updatedAtUnixMs).toLocaleString()}</span>
              </div>

              <dl class="detail-meta">
                <div><dt>目标</dt><dd class="mono">{selected.subject || '未提供'}</dd></div>
                <div><dt>配置</dt><dd>{selected.scope.profileId ?? '未绑定配置'}</dd></div>
                <div><dt>配置版本</dt><dd class="mono">{selected.scope.configRevision}</dd></div>
                <div><dt>客户端内核代次</dt><dd class="mono">{selected.scope.coreInstanceId}</dd></div>
              </dl>

              {#if selected.error}
                <p class="detail-error" role="status">{selected.error.code} · {selected.error.message}</p>
              {/if}

              {#if selected.result !== undefined}
                <pre class="detail-json">{JSON.stringify(selected.result, null, 2)}</pre>
              {:else}
                <p class="detail-empty">没有保留结果正文。</p>
              {/if}
            {:else}
              <p class="detail-empty">选择左侧任务以查看诊断详情。</p>
            {/if}
          </div>
        </div>
      </Dialog.Body>
    </Dialog.Content>
  </Dialog.Root>
{/if}

<style>
  .scope-notice { display:flex; gap:8px; align-items:center; flex-wrap:wrap; font-size:12px; color:var(--muted-foreground); }
  .history-layout {
    display: grid;
    grid-template-columns: minmax(215px, 245px) minmax(0, 1fr);
    gap: 0;
    min-height: 300px;
    max-height: min(62vh, 480px);
    border: 1px solid var(--border);
    border-radius: 10px;
    overflow: hidden;
    background: var(--card);
    font-size: 12px;
  }
  .history-list {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 6px;
    overflow-y: auto;
    min-width: 0;
    border-right: 1px solid var(--border);
    background: color-mix(in srgb, var(--muted) 45%, var(--card));
  }
  .history-row {
    display: flex;
    flex-direction: column;
    gap: 4px;
    width: 100%;
    padding: 8px 10px;
    border: 1px solid transparent;
    border-radius: 8px;
    background: transparent;
    color: var(--foreground);
    text-align: left;
    cursor: pointer;
    transition: background 0.12s ease, border-color 0.12s ease;
  }
  .history-row:hover {
    background: color-mix(in srgb, var(--muted) 85%, transparent);
  }
  .history-row.active {
    background: var(--card);
    border-color: color-mix(in srgb, var(--primary) 38%, var(--border));
    box-shadow: 0 1px 2px rgba(15, 23, 42, 0.04);
  }
  .history-row:focus-visible {
    outline: 2px solid var(--ring);
    outline-offset: -2px;
  }
  .history-row-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
    min-width: 0;
  }
  .history-row-title {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    min-width: 0;
    font-size: 12px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .history-id {
    font-family: var(--font-mono, monospace);
    font-size: 11px;
    font-weight: 600;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
  }
  .history-state {
    flex-shrink: 0;
    padding: 1px 6px;
    border-radius: 999px;
    font-size: 10.5px;
    font-weight: 500;
    line-height: 1.4;
  }
  .history-state.tone-ok { color: var(--success); background: color-mix(in srgb, var(--success) 12%, transparent); }
  .history-state.tone-err { color: var(--destructive); background: color-mix(in srgb, var(--destructive) 12%, transparent); }
  .history-state.tone-warn { color: #8a5300; background: color-mix(in srgb, var(--warning) 16%, transparent); }
  :global(.dark) .history-state.tone-warn { color: #f5c36b; }
  .history-state.tone-muted { color: var(--muted-foreground); background: var(--muted); }
  .history-row-sub {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    font-size: 11px;
    color: var(--muted-foreground);
    min-width: 0;
  }
  .history-subject {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .history-time {
    flex-shrink: 0;
    font-family: var(--font-mono, monospace);
    font-size: 10.5px;
    font-variant-numeric: tabular-nums;
  }
  .history-detail {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding: 14px 16px;
    min-width: 0;
    min-height: 0;
    overflow-y: auto;
  }
  .detail-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px;
    padding-bottom: 8px;
    border-bottom: 1px solid var(--border);
  }
  .detail-title {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }
  .detail-time {
    font-size: 11px;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
  }
  .detail-meta {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px 14px;
    margin: 0;
    padding: 10px 12px;
    border-radius: 8px;
    background: color-mix(in srgb, var(--muted) 65%, transparent);
  }
  .detail-meta > div {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }
  .detail-meta dt {
    font-size: 10.5px;
    color: var(--muted-foreground);
  }
  .detail-meta dd {
    margin: 0;
    font-size: 11.5px;
    color: var(--foreground);
    overflow-wrap: anywhere;
  }
  .mono {
    font-family: var(--font-mono, monospace);
  }
  .detail-error {
    margin: 0;
    padding: 8px 10px;
    border-radius: 8px;
    background: color-mix(in srgb, var(--destructive) 9%, transparent);
    color: var(--destructive);
    font-size: 11.5px;
    overflow-wrap: anywhere;
  }
  .detail-json {
    margin: 0;
    padding: 10px 12px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: color-mix(in srgb, var(--muted) 55%, var(--card));
    font-family: var(--font-mono, monospace);
    font-size: 11px;
    line-height: 1.5;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    max-height: 260px;
    overflow: auto;
  }
  .detail-empty {
    margin: 0;
    padding: 18px 0;
    color: var(--muted-foreground);
    font-size: 12px;
  }
  @media (max-width: 600px) {
    .history-layout { grid-template-columns: 1fr; max-height: 70vh; }
    .history-list { max-height: 26vh; border-right: 0; border-bottom: 1px solid var(--border); }
    .detail-meta { grid-template-columns: 1fr; }
  }
</style>
