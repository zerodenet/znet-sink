<script lang="ts">
  import { RouteTraceState } from './state.svelte';
  import { routeActionLabel, routeModeLabel } from './result';
  import type { TraceRouteContext } from '$lib/types/diagnostics';
  import { onDestroy } from 'svelte';
  import { ArrowRight, ChevronDown, Clipboard, LoaderCircle, Network, XCircle } from '@lucide/svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  import ToolJobHistory from '$lib/features/tool-jobs/History.svelte';
  import { getAppErrorMessage } from '$lib/services/core';
  import {
    cancelToolJob,
    listToolJobs,
    startToolJob,
    subscribeToolJobs,
    getToolScope,
    subscribeToolScope,
  } from '$lib/features/tool-jobs/client';
  import { copyTextToClipboard } from '$lib/services/clipboard';
  import { store } from '$lib/services/store.svelte';

  let {
    desktop = false,
    hideInlineForm = false,
  }: {
    desktop?: boolean;
    hideInlineForm?: boolean;
  } = $props();

  const route = new RouteTraceState({
    start: startToolJob,
    list: listToolJobs,
    cancel: cancelToolJob,
    subscribe: subscribeToolJobs,
    scope: getToolScope,
    subscribeScope: subscribeToolScope,
    getAppErrorMessage,
  });

  let copyFeedback = $state<string | null>(null);
  let copyEpoch = 0;
  let advancedOpen = $state(false);

  export function runTraceFor(
    target: string,
    port: number,
    protocol: 'tcp' | 'udp',
    inboundTag: string,
    context?: TraceRouteContext,
  ) {
    route.traceTarget = target;
    route.tracePort = port;
    route.traceProtocol = protocol;
    route.traceInboundTag = inboundTag;
    if (context !== undefined) route.applyContext(context);
    void route.runTrace();
  }

  export function isReady() {
    return route.jobs.ready;
  }

  export function isBusy() {
    return route.traceLoading;
  }

  async function copyResult() {
    if (!route.traceResult) return;
    const result = route.traceResult;
    const epoch = route.jobs.epoch;
    const copy = ++copyEpoch;
    try {
      await copyTextToClipboard(JSON.stringify(result, null, 2));
      if (
        copy === copyEpoch &&
        epoch === route.jobs.epoch &&
        route.traceResult === result &&
        !route.jobs.disposed
      ) {
        copyFeedback = '已复制评估结果';
      }
    } catch {
      if (
        copy === copyEpoch &&
        epoch === route.jobs.epoch &&
        route.traceResult === result &&
        !route.jobs.disposed
      ) {
        copyFeedback = '复制未完成，请重试';
      }
    }
  }

  $effect(() => {
    const epoch = route.jobs.epoch;
    const result = route.traceResult;
    void epoch;
    void result;
    copyFeedback = null;
  });

  onDestroy(() => {
    copyEpoch++;
    route.dispose();
  });
</script>

<ToolJobHistory jobs={route.jobs} notices />

{#if route.jobs.active('route_trace').length}
  <div class="job-strip" aria-label="路由评估活动任务">
    {#each route.jobs.active('route_trace') as job (job.id)}
      <p>
        <LoaderCircle class="animate-spin" />
        <span>
          #{job.id} · {job.subject} ·
          {job.state === 'queued'
            ? '排队中'
            : job.state === 'cancelling'
              ? '停止后等待在途结果'
              : '执行中'}
        </span>
        <Button variant="ghost" size="xs" onclick={() => route.cancel(job.id)}>
          <XCircle />停止
        </Button>
      </p>
    {/each}
  </div>
{/if}

<section class="diag-tool" class:console-col={desktop} aria-label="路由评估">
  <div class="route-head">
    <div class="head-title-group">
      <h2>路由评估</h2>
      {#if route.traceResult}
        <Badge variant="secondary">
          {{ rule: '规则模式', direct: '直连模式', global: '全局模式' }[route.traceResult.effective_mode]}
        </Badge>
      {/if}
    </div>
    <ToolJobHistory jobs={route.jobs} />
  </div>

  {#if !desktop}
    <p class="hint">
      评估当前配置的命中规则与路由目标；不是 ICMP 逐跳探测，不证明目标可达。内核可能按路由策略解析域名。
    </p>
  {/if}

  {#if !hideInlineForm}
    <div class="diag-form">
      <label>
        目标域名或 IP
        <Input
          aria-label="评估目标"
          placeholder="example.com"
          bind:value={route.traceTarget}
          disabled={route.traceLoading}
          onkeydown={(e) => e.key === 'Enter' && route.runTrace()}
        />
      </label>
      <label>
        端口
        <Input
          aria-label="评估端口"
          type="number"
          min="1"
          max="65535"
          step="1"
          bind:value={route.tracePort}
          disabled={route.traceLoading}
        />
      </label>
      <label>
        传输协议
        <FieldSelect
          aria-label="评估协议"
          bind:value={route.traceProtocol}
          options={[
            { value: 'tcp', label: 'TCP' },
            { value: 'udp', label: 'UDP' },
          ]}
          disabled={route.traceLoading}
        />
      </label>
      <label>
        入站标签（可选）
        <Input
          aria-label="评估入站标签"
          placeholder="当前配置的入站标签"
          bind:value={route.traceInboundTag}
          disabled={route.traceLoading}
        />
      </label>
      <div class="advanced-ctx">
        <button
          data-slot="surface-button"
          type="button"
          class="advanced-toggle-btn"
          aria-expanded={advancedOpen}
          onclick={() => (advancedOpen = !advancedOpen)}
        >
          <span>高级上下文</span>
          <ChevronDown class={advancedOpen ? 'size-3.5 rotate-180 transition-transform' : 'size-3.5 transition-transform'} />
        </button>
        {#if advancedOpen}
          <div class="advanced-grid">
            <label>SNI<Input aria-label="评估 SNI" placeholder="api.example.com" bind:value={route.traceSni} disabled={route.traceLoading} /></label>
            <label>应用协议<Input aria-label="评估应用协议" placeholder="tls / http / quic" bind:value={route.traceAppProtocol} disabled={route.traceLoading} /></label>
            <label>源 IP<Input aria-label="评估源 IP" placeholder="192.168.1.20" bind:value={route.traceSourceIp} disabled={route.traceLoading} /></label>
            <label>源端口<Input aria-label="评估源端口" type="number" min="1" max="65535" placeholder="54321" bind:value={route.traceSourcePort} disabled={route.traceLoading} /></label>
            <label>源 MAC<Input aria-label="评估源 MAC" placeholder="aa:bb:cc:dd:ee:01" bind:value={route.traceSourceMac} disabled={route.traceLoading} /></label>
            <label>进程名<Input aria-label="评估进程名" placeholder="curl" bind:value={route.traceProcessName} disabled={route.traceLoading} /></label>
            <label>进程路径<Input aria-label="评估进程路径" placeholder="/usr/bin/curl" bind:value={route.traceProcessPath} disabled={route.traceLoading} /></label>
            <label>进程 UID<Input aria-label="评估进程 UID" type="number" min="0" placeholder="1000" bind:value={route.traceProcessUid} disabled={route.traceLoading} /></label>
            <label>用户<Input aria-label="评估用户" placeholder="alice" bind:value={route.traceUser} disabled={route.traceLoading} /></label>
            <label>Principal<Input aria-label="评估 Principal" placeholder="spiffe://prod.internal/ns/app/web" bind:value={route.tracePrincipal} disabled={route.traceLoading} /></label>
            <label class="wide-field">模拟解析 IP（离线干跑）<Input aria-label="模拟解析 IP" placeholder="104.18.32.47, 2606:4700::1" bind:value={route.traceResolvedIps} disabled={route.traceLoading} /></label>
          </div>
        {/if}
      </div>
      <Button
        size="sm"
        onclick={() => route.runTrace()}
        disabled={!route.jobs.ready || route.traceLoading || !route.traceTarget.trim()}
      >
        {#if route.traceLoading}<LoaderCircle class="animate-spin" />{:else}<Network />{/if}
        {route.traceLoading ? '评估中…' : '评估'}
      </Button>
    </div>
  {/if}

  {#if route.traceError}
    <p class="error" role="alert">{route.traceError}</p>
  {/if}

  {#if route.traceResult}
    {@const result = route.traceResult}
    <dl class="route-facts" class:kv-card={desktop} aria-label="当前路由评估结果">
      <div class="kv-row">
        <dt>目标</dt>
        <dd class="mono">{result.target}:{result.port} · {result.protocol.toUpperCase()}</dd>
      </div>
      <div class="kv-row">
        <dt>入站</dt>
        <dd class="mono">{result.inbound_tag ?? '未提供'}</dd>
      </div>
      <div class="kv-row">
        <dt>有效模式</dt>
        <dd>{{ rule: '规则', direct: '直连', global: '全局' }[result.effective_mode]}</dd>
      </div>
      <div class="kv-row">
        <dt>路由动作</dt>
        <dd><Badge variant="secondary" class="action-badge">{routeActionLabel(result)}</Badge></dd>
      </div>
      {#if result.route_mode}
        <div class="kv-row">
          <dt>路由路径</dt>
          <dd class="mono">{routeModeLabel(result.route_mode)}</dd>
        </div>
      {/if}
      <div class="kv-row">
        <dt>命中规则</dt>
        <dd class="mono">
          {result.matched_rule
            ? `#${result.matched_rule.index + 1}（索引 ${result.matched_rule.index}）`
            : '未命中具体规则（使用最终动作或模式决策）'}
        </dd>
      </div>
      <div class="kv-row">
        <dt>匹配条件</dt>
        <dd class="mono">{result.matched_rule?.condition ?? '未提供'}</dd>
      </div>
      {#if !desktop}
        <div class="kv-row">
          <dt>解析及出口链</dt>
          <dd>当前接口未提供解析候选、组选择链或最终叶子；不能从路由目标推断。</dd>
        </div>
      {/if}
    </dl>
    <div class="result-actions">
      {#if desktop}
        <Button variant="outline" size="xs" onclick={() => store.openTab('rules')}>
          查看路由规则 <ArrowRight class="h-3 w-3" />
        </Button>
      {/if}
      <Button variant="outline" size={desktop ? 'xs' : 'sm'} onclick={copyResult}>
        <Clipboard class="h-3.5 w-3.5" />复制评估结果
      </Button>
      {#if copyFeedback}<span class="copy-feedback" role="status">{copyFeedback}</span>{/if}
    </div>
  {:else if desktop}
    <div
      class="console-empty"
      title="评估当前配置的命中规则与路由目标；不是 ICMP 逐跳探测，不证明目标可达。"
    >
      输入目标域名或 IP 后点击「联合诊断」或「仅评路由」，查看命中的规则索引、条件与最终路由动作。
    </div>
  {/if}
</section>

<style>
  .job-strip {
    display: flex;
    flex-direction: column;
    gap: 5px;
    padding: 8px 10px;
    border: 1px solid color-mix(in srgb, var(--primary) 30%, var(--border));
    border-radius: 7px;
    background: color-mix(in srgb, var(--primary) 5%, transparent);
    margin: 8px 12px 0;
  }

  .job-strip p {
    margin: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
  }

  .diag-tool {
    display: flex;
    flex-direction: column;
    gap: var(--diagnostic-block-gap, 12px);
    min-width: 0;
  }

  .diag-tool.console-col {
    flex: 1;
    min-height: 0;
    padding: 12px 14px;
    overflow-y: auto;
  }

  .route-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: var(--control-height);
  }

  .head-title-group {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  h2 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
  }

  .hint {
    font-size: 12px;
    color: var(--muted-foreground);
    overflow-wrap: anywhere;
  }

  .diag-form {
    display: grid;
    grid-template-columns: var(--diagnostic-route-columns, repeat(2, minmax(0, 1fr)));
    align-items: end;
    gap: var(--diagnostic-form-gap, 12px);
  }

  label {
    display: flex;
    flex-direction: column;
    gap: var(--diagnostic-label-gap, 6px);
    min-width: 0;
    font-size: 12px;
  }

  label:first-child,
  label:nth-child(4),
  .diag-form > :global(button),
  .advanced-ctx {
    grid-column: var(--diagnostic-route-span, 1 / -1);
  }

  .advanced-toggle-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 4px 0;
    border: 0;
    background: transparent;
    color: var(--muted-foreground);
    font-size: 12px;
    font-weight: 500;
    cursor: pointer;
  }

  .advanced-toggle-btn:hover {
    color: var(--foreground);
  }

  .advanced-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 8px;
    margin-top: 8px;
  }

  .advanced-grid .wide-field {
    grid-column: 1 / -1;
  }

  .diag-tool :global(input),
  .diag-form :global(button),
  .job-strip :global(button) {
    min-height: var(--diagnostic-field-height, 44px);
  }

  .route-facts {
    margin: 0;
    display: flex;
    flex-direction: column;
    font-size: 12.5px;
  }

  .route-facts.kv-card {
    border: 1px solid var(--border);
    border-radius: 9px;
    overflow: hidden;
  }

  .kv-row {
    display: grid;
    grid-template-columns: 88px minmax(0, 1fr);
    gap: 10px;
    padding: 7px 11px;
    align-items: center;
  }

  .kv-row + .kv-row {
    border-top: 1px solid var(--border);
  }

  dt {
    color: var(--muted-foreground);
    font-size: 11.5px;
  }

  dd {
    margin: 0;
    overflow-wrap: anywhere;
    min-width: 0;
  }

  .mono {
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
  }

  :global(.action-badge) {
    background: var(--accent);
    color: var(--accent-foreground);
  }

  .result-actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
  }

  .copy-feedback {
    font-size: 11.5px;
    color: var(--success);
  }

  .console-empty {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 40px 20px;
    text-align: center;
    font-size: 12px;
    color: var(--muted-foreground);
  }

  .error {
    margin: 0;
    padding: 7px 10px;
    border-radius: 7px;
    border: 1px solid color-mix(in srgb, var(--destructive) 22%, var(--border));
    background: color-mix(in srgb, var(--destructive) 8%, transparent);
    color: var(--destructive);
    font-size: 11.5px;
    overflow-wrap: anywhere;
  }
</style>
