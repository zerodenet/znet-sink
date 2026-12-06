<script lang="ts">
  import { History } from '@lucide/svelte';
  import type { ToolJobsState } from './state.svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Dialog from '$lib/components/ui/dialog';

  let { jobs, notices = false }: { jobs: ToolJobsState; notices?: boolean } = $props();
  let open = $state(false);
  let selectedId = $state<number | null>(null);
  const history = $derived(jobs.history());
  const selected = $derived(history.find(job => job.id === selectedId));
  const labels: Record<string, string> = { dns_lookup: 'DNS 查询', dns_cache: 'DNS 缓存', fake_ip_lookup: 'Fake-IP 查询', fake_ip_clear: 'Fake-IP 清理', route_trace: '路由评估' };
  const states: Record<string, string> = { queued: '排队', running: '执行中', cancelling: '停止后等待在途结果', completed: '完成', failed: '失败', timed_out: '超时', cancelled: '取消', invalidated_by_config_change: '配置变化已失效', invalidated_by_core_restart: '内核变化已失效' };
</script>

{#if notices && jobs.error}
  <div role="status" class="scope-notice"><span>{jobs.error}</span><Button variant="outline" onclick={() => { void jobs.init().then(() => jobs.refreshScope()).catch(() => {}); }}>重新核对</Button></div>
{/if}
{#if notices && jobs.unsupportedIdentity}
  <p role="status">部分任务身份无法无损表示，未加入当前结果或控制目标；已提交操作保持未确认，不会自动重放。需宿主提供受支持的身份格式后重新核对。</p>
{/if}
{#if !notices && history.length}
  <Dialog.Root bind:open onOpenChange={(next) => { if (next) selectedId = null; }}>
    <Dialog.Trigger>
      {#snippet child({ props })}
        <Button {...props} variant="ghost" size="icon-sm" aria-label={`任务历史（${history.length}）`} title={`任务历史（${history.length}）`}><History /></Button>
      {/snippet}
    </Dialog.Trigger>
    <Dialog.Content class="max-w-3xl">
      <Dialog.Header><Dialog.Title>任务历史</Dialog.Title><Dialog.Description>历史记录仅供追溯，不代表当前网络状态。</Dialog.Description></Dialog.Header>
      <Dialog.Body>
        <div class="history-layout">
          <div class="history-list" role="group" aria-label="历史任务">
            {#each history as job (job.id)}
              <Button variant="ghost" class="justify-start" aria-pressed={selectedId === job.id} onclick={() => selectedId = job.id}>
                #{job.id} · {labels[job.kind] ?? job.kind} · {states[job.state] ?? job.state}
              </Button>
            {/each}
          </div>
          {#if selected}
            <div class="history-detail">
              <dl><dt>目标</dt><dd>{selected.subject || '未提供'}</dd><dt>配置</dt><dd>{selected.scope.profileId ?? '未绑定配置'}</dd><dt>配置版本</dt><dd>{selected.scope.configRevision}</dd><dt>客户端内核代次</dt><dd>{selected.scope.coreInstanceId}</dd><dt>记录时间</dt><dd>{new Date(selected.updatedAtUnixMs).toLocaleString()}</dd></dl>
              {#if selected.error}<p role="status">{selected.error.code} · {selected.error.message}</p>{/if}
              {#if selected.result !== undefined}<pre>{JSON.stringify(selected.result, null, 2)}</pre>{:else}<p>没有保留结果正文。</p>{/if}
            </div>
          {/if}
        </div>
      </Dialog.Body>
    </Dialog.Content>
  </Dialog.Root>
{/if}

<style>
  .scope-notice { display:flex; gap:8px; align-items:center; flex-wrap:wrap; font-size:12px; color:var(--muted-foreground); }
  .history-layout { display:grid; grid-template-columns:minmax(135px, 2fr) minmax(0, 3fr); gap:12px; font-size:12px; }
  .history-list { display:flex; flex-direction:column; overflow:auto; max-height:42vh; min-width:0; }
  .history-detail { min-width:0; }
  dl { display:grid; grid-template-columns:105px minmax(0,1fr); gap:6px; }
  dd, p { overflow-wrap:anywhere; }
  pre { margin-top:8px; white-space:pre-wrap; overflow-wrap:anywhere; }
  @media (max-width:540px) { .history-layout { grid-template-columns:1fr; } .history-list { max-height:20vh; } }
</style>
