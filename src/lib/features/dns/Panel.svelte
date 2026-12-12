<script lang="ts">
  import { DnsState } from '$lib/features/dns/state.svelte';
  import { onDestroy } from 'svelte';
  import { ArrowRight, Clipboard, LoaderCircle, Search, Settings2, Trash2, XCircle } from '@lucide/svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import ToolJobHistory from '$lib/features/tool-jobs/History.svelte';
  import { Input } from '$lib/components/ui/input';
  import * as Select from '$lib/components/ui/select';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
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
  import type { DnsLookupResult, DnsRecord } from '$lib/types/diagnostics';

  let {
    desktop = false,
    section = 'all',
    hideInlineForm = false,
    onInspectCache,
    onTraceTarget,
  }: {
    desktop?: boolean;
    section?: 'all' | 'trace' | 'cache';
    hideInlineForm?: boolean;
    onInspectCache?: (host: string) => void;
    onTraceTarget?: (host: string) => void;
  } = $props();

  const dns = new DnsState({
    start: startToolJob,
    list: listToolJobs,
    cancel: cancelToolJob,
    subscribe: subscribeToolJobs,
    scope: getToolScope,
    subscribeScope: subscribeToolScope,
    getAppErrorMessage,
    confirm: (message) => window.confirm(message),
  });

  let dnsCopyFeedback = $state<string | null>(null);
  let cacheSubTab = $state<'dns' | 'fakeip'>('dns');
  let copyFeedbackTimer: ReturnType<typeof setTimeout> | null = null;

  export function runLookupFor(host: string) {
    dns.dnsHost = host;
    void dns.runDns();
  }

  export function inspectCacheFor(domain: string) {
    cacheSubTab = 'dns';
    dns.cacheDomain = domain;
    void dns.runCache();
  }

  export function isReady() {
    return dns.jobs.ready;
  }

  export function isBusy() {
    return dns.dnsLoading;
  }

  // The kernel may carry records under any of several field names.
  function dnsRecords(r: DnsLookupResult): DnsRecord[] {
    return r.answers ?? r.records ?? r.results ?? [];
  }

  function fmtElapsed(ms: number | undefined): string {
    return ms == null ? '' : `${ms}ms`;
  }

  function jobLabel(kind: string): string {
    return (
      {
        dns_lookup: '域名查询',
        dns_cache: '缓存读取',
        fake_ip_lookup: 'Fake-IP 查询',
        fake_ip_clear: 'Fake-IP 清理',
      } as Record<string, string>
    )[kind] ?? kind;
  }

  async function copyText(text: string) {
    try {
      await copyTextToClipboard(text);
      dnsCopyFeedback = '已复制 JSON';
    } catch (error) {
      dnsCopyFeedback = getAppErrorMessage(error, '复制失败');
    }
    if (copyFeedbackTimer) clearTimeout(copyFeedbackTimer);
    copyFeedbackTimer = setTimeout(() => {
      dnsCopyFeedback = null;
      copyFeedbackTimer = null;
    }, 3_000);
  }

  function onDnsKey(e: KeyboardEvent) {
    if (e.key === 'Enter') dns.runDns();
  }

  onDestroy(() => {
    dns.dispose();
    if (copyFeedbackTimer) clearTimeout(copyFeedbackTimer);
  });
</script>

<ToolJobHistory jobs={dns.jobs} notices />

{#if dns.jobs.active().length > 0}
  <div class="job-strip" aria-label="DNS 与 Fake-IP 活动任务">
    {#each dns.jobs.active() as job (job.id)}
      <div class="job-item">
        <LoaderCircle class="animate-spin" />
        <span>#{job.id} · {jobLabel(job.kind)} · {job.subject}</span>
        <small>
          {job.state === 'queued'
            ? '排队中'
            : job.state === 'cancelling'
              ? '正在停止'
              : '执行中'}
        </small>
        <Button variant="ghost" size="xs" onclick={() => dns.cancel(job.id)} title="停止任务">
          <XCircle />停止
        </Button>
      </div>
    {/each}
  </div>
{/if}

{#if section === 'all' || section === 'trace'}
  <!-- DNS lookup -->
  <section class="diag-tool" class:console-col={desktop && section === 'trace'} aria-label="域名查询">
    <div class="lookup-head">
      <div class="head-title-group">
        <h2 class="diag-title">域名查询</h2>
        {#if dns.dnsResult?.rcode != null}
          <Badge variant="secondary" class="mono">{dns.dnsResult.rcode}</Badge>
        {/if}
      </div>
      <div class="head-actions">
        {#if dns.dnsResult?.server}
          <span class="head-meta mono">
            {dns.dnsResult.server}{dns.dnsResult.elapsedMs != null ? ` · ${fmtElapsed(dns.dnsResult.elapsedMs)}` : ''}
          </span>
        {/if}
        <ToolJobHistory jobs={dns.jobs} />
      </div>
    </div>

    {#if !hideInlineForm}
      <div class="diag-form">
        <Input
          class="diag-input"
          placeholder="example.com"
          bind:value={dns.dnsHost}
          onkeydown={onDnsKey}
          disabled={dns.dnsLoading}
        />
        <Button
          size="sm"
          onclick={() => dns.runDns()}
          disabled={!dns.jobs.ready || dns.dnsLoading || !dns.dnsHost.trim()}
        >
          {#if dns.dnsLoading}<LoaderCircle class="animate-spin" />{:else}<Search />{/if}
          {dns.dnsLoading ? '查询中…' : '查询'}
        </Button>
      </div>
    {/if}

    {#if dns.dnsLoading}
      <div class="diag-state">查询中…</div>
    {:else if dns.dnsError}
      <div class="diag-error" role="alert">{dns.dnsError}</div>
    {:else if dns.dnsResult}
      <div class="diag-result">
        <div class="diag-meta">
          {#if dns.dnsResult.rcode != null}<span>rcode {dns.dnsResult.rcode}</span>{/if}
          {#if dns.dnsResult.server}<span>server {dns.dnsResult.server}</span>{/if}
          {#if dns.dnsResult.elapsedMs != null}<span>{fmtElapsed(dns.dnsResult.elapsedMs)}</span>{/if}
          {#if dnsCopyFeedback}<span class="copy-feedback" role="status">{dnsCopyFeedback}</span>{/if}
          {#if onInspectCache && (dns.dnsResult.hostname || dns.dnsHost.trim())}
            <Button
              variant="ghost"
              size="xs"
              onclick={() => onInspectCache?.(dns.dnsResult?.hostname || dns.dnsHost.trim())}
            >
              查缓存 <ArrowRight class="h-3 w-3" />
            </Button>
          {/if}
          <Button
            variant="ghost"
            size="xs"
            class="diag-copy"
            onclick={() => copyText(JSON.stringify(dns.dnsResult, null, 2))}
          >
            <Clipboard />复制 JSON
          </Button>
        </div>

        {#if dnsRecords(dns.dnsResult).length > 0}
          <div class="dns-list">
            {#each dnsRecords(dns.dnsResult) as rec}
              <div class="dns-rec">
                <span class="dns-type">{rec.type ?? '?'}</span>
                <span class="dns-name">{rec.name ?? dns.dnsResult.hostname ?? ''}</span>
                <span class="dns-value">{rec.value ?? rec.data ?? ''}</span>
                {#if rec.ttl != null}<span class="dns-ttl">ttl {rec.ttl}</span>{/if}
              </div>
            {/each}
          </div>
        {:else if dns.dnsResult.resolved_addresses?.length}
          <div class="dns-list">
            {#each dns.dnsResult.resolved_addresses as address}
              <div class="dns-rec">
                <span class="dns-type">IP</span>
                <span class="dns-name">{dns.dnsResult.hostname ?? dns.dnsHost}</span>
                <span class="dns-value">{address}</span>
              </div>
            {/each}
          </div>
        {:else if dns.dnsResult.error}
          <div class="diag-error">{dns.dnsResult.error}</div>
        {:else}
          <pre class="diag-json">{JSON.stringify(dns.dnsResult, null, 2)}</pre>
        {/if}

        {#if dns.dnsResult.attempts?.length}
          <div class="dns-attempts">
            <strong>DNS 后端尝试 · {dns.dnsResult.query_role ?? 'default'}</strong>
            {#each dns.dnsResult.attempts as attempt, index}
              <div class:failed={attempt.success === false}>
                <span>#{index + 1} {attempt.server_tag ?? 'unknown'} · {attempt.transport ?? '?'}</span>
                <small>
                  {attempt.server_endpoints?.join(' · ') || '无具体端点'}
                  {attempt.outbound ? ` · outbound ${attempt.outbound}` : ''}
                </small>
                <small>{attempt.success ? '成功' : attempt.failure_reason || '失败'}</small>
              </div>
            {/each}
          </div>
        {/if}
      </div>
    {:else if desktop && section === 'trace'}
      <div class="console-empty">
        输入目标域名后点击上方「联合诊断」或「仅查 DNS」，查看解析记录与后端尝试链。
      </div>
    {/if}
  </section>
{/if}

{#if section === 'cache' && desktop}
  <div class="cache-console">
    <header class="cache-toolbar">
      <SegmentedControl.Root
        value={cacheSubTab}
        onValueChange={(value) => (cacheSubTab = value as 'dns' | 'fakeip')}
        aria-label="缓存检查分类"
      >
        <SegmentedControl.Item value="dns">DNS 缓存</SegmentedControl.Item>
        <SegmentedControl.Item value="fakeip">Fake-IP 映射</SegmentedControl.Item>
      </SegmentedControl.Root>
      <div class="cache-toolbar-actions">
        <ToolJobHistory jobs={dns.jobs} />
        <Button
          variant="outline"
          size="sm"
          class="fake-config-button"
          onclick={() => store.openSettings('dns')}
          title="管理内核 DNS 与 Fake-IP 配置"
        >
          <Settings2 class="h-3.5 w-3.5" />DNS 设置
        </Button>
      </div>
    </header>

    {#if cacheSubTab === 'dns'}
      <section class="diag-tool cache-tool console-cache-pane" aria-label="DNS 缓存">
        <div class="diag-form cache-inline-form">
          <Input
            class="diag-input"
            aria-label="缓存域名"
            placeholder="留空列出全部实时缓存，或输入域名筛选"
            bind:value={dns.cacheDomain}
            onkeydown={(e) => e.key === 'Enter' && dns.runCache()}
            disabled={dns.cacheLoading}
          />
          <Input
            class="cache-limit-input mono"
            aria-label="缓存列表上限"
            title="列表上限（1–500）"
            type="number"
            min="1"
            max="500"
            step="1"
            bind:value={dns.cacheLimit}
            disabled={dns.cacheLoading}
          />
          <Button size="sm" onclick={() => dns.runCache()} disabled={!dns.jobs.ready || dns.cacheLoading}>
            {#if dns.cacheLoading}<LoaderCircle class="animate-spin" />{:else}<Search />{/if}
            {dns.cacheLoading ? '读取中…' : '读取缓存'}
          </Button>
        </div>

        {#if dns.cacheError}<div class="diag-error" role="alert">{dns.cacheError}</div>{/if}

        {#if dns.cacheResult}
          {@const cache = dns.cacheResult}
          <div class="cache-facts" aria-label="当前 DNS 缓存结果">
            <div class="cache-status-line">
              <Badge variant={cache.enabled ? 'secondary' : 'outline'}>
                {cache.enabled ? '内核缓存已启用' : '内核缓存未启用'}
              </Badge>
              {#if cache.domain !== undefined}
                <span class="mono">{cache.domain}</span>
                <span>{cache.hit ? '命中缓存' : '未命中缓存（未发起新解析）'}</span>
              {:else}
                <span>返回 {cache.count ?? 0} 项实时快照</span>
              {/if}
            </div>

            {#if cache.domain !== undefined}
              {#if cache.hit}
                <div class="cache-table">
                  <div class="cache-thead">
                    <span>域名</span><span>解析地址</span><span>剩余 TTL</span><span>操作</span>
                  </div>
                  <div class="cache-trow">
                    <span class="mono truncate">{cache.domain}</span>
                    <span class="mono truncate">{cache.addresses?.join(', ') || '—'}</span>
                    <span class="mono">{cache.ttl_seconds != null ? `${cache.ttl_seconds}s` : '—'}</span>
                    <span>
                      {#if onTraceTarget}
                        <Button variant="outline" size="xs" onclick={() => onTraceTarget?.(cache.domain ?? '')}>
                          链路诊断
                        </Button>
                      {/if}
                    </span>
                  </div>
                </div>
              {/if}
            {:else if (cache.entries?.length ?? 0) === 0}
              <div class="console-empty">本次读取没有缓存条目。</div>
            {:else}
              <div class="cache-table">
                <div class="cache-thead">
                  <span>域名</span><span>解析地址</span><span>剩余 TTL</span><span>操作</span>
                </div>
                {#each cache.entries ?? [] as entry}
                  <div class="cache-trow">
                    <span class="mono truncate" title={entry.domain}>{entry.domain}</span>
                    <span class="mono truncate" title={entry.addresses.join(', ')}>
                      {entry.addresses.join(', ') || '—'}
                    </span>
                    <span class="mono">
                      {entry.ttl_seconds != null ? `${entry.ttl_seconds}s` : '—'}
                    </span>
                    <span>
                      {#if onTraceTarget}
                        <Button variant="outline" size="xs" onclick={() => onTraceTarget?.(entry.domain)}>
                          链路诊断
                        </Button>
                      {/if}
                    </span>
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        {:else}
          <div class="console-empty">
            读取内核当前 DNS 解析缓存快照（不会触发新解析或分配 Fake-IP）。
          </div>
        {/if}
      </section>
    {:else}
      <section class="diag-tool console-cache-pane" aria-label="Fake-IP 映射">
        <div class="diag-form cache-inline-form">
          <Select.Root
            type="single"
            value={dns.fakeDirection}
            disabled={dns.fakeLoading || dns.fakeClearLoading}
            onValueChange={(value) => {
              if (value === 'domain' || value === 'ip') dns.fakeDirection = value;
            }}
          >
            <Select.Trigger class="diag-select" aria-label="Fake-IP 查询方向">
              {dns.fakeDirection === 'domain' ? '域名 → Fake-IP' : 'Fake-IP → 域名'}
            </Select.Trigger>
            <Select.Content>
              <Select.Item value="domain" label="域名 → Fake-IP">域名 → Fake-IP</Select.Item>
              <Select.Item value="ip" label="Fake-IP → 域名">Fake-IP → 域名</Select.Item>
            </Select.Content>
          </Select.Root>
          <Input
            class="diag-input"
            placeholder={dns.fakeDirection === 'domain' ? 'open.bigmodel.cn' : '198.18.0.2'}
            bind:value={dns.fakeQuery}
            onkeydown={(event) => event.key === 'Enter' && dns.runFakeIp()}
            disabled={dns.fakeLoading || dns.fakeClearLoading}
          />
          <Button
            size="sm"
            onclick={() => dns.runFakeIp()}
            disabled={!dns.jobs.ready || dns.fakeLoading || dns.fakeClearLoading || !dns.fakeQuery.trim()}
          >
            {#if dns.fakeLoading}<LoaderCircle class="animate-spin" />{:else}<Search />{/if}
            {dns.fakeLoading ? '查询中…' : '查询'}
          </Button>
          <Button
            variant="outline"
            size="sm"
            onclick={() => dns.clearFakeIp('selected')}
            disabled={!dns.jobs.ready || dns.fakeLoading || dns.fakeClearLoading || !dns.fakeQuery.trim()}
          >
            {#if dns.fakeClearLoading}<LoaderCircle class="animate-spin" />{:else}<Trash2 />{/if}
            删除当前映射
          </Button>
          <Button
            variant="destructive"
            size="sm"
            onclick={() => dns.clearFakeIp('all')}
            disabled={!dns.jobs.ready || dns.fakeLoading || dns.fakeClearLoading}
          >
            {#if dns.fakeClearLoading}<LoaderCircle class="animate-spin" />{:else}<Trash2 />{/if}
            清空全部
          </Button>
        </div>

        {#if dns.fakeError}<div class="diag-error" role="alert">{dns.fakeError}</div>{/if}
        {#if dns.fakeMessage}<div class="diag-success" role="status">{dns.fakeMessage}</div>{/if}

        {#if dns.fakeResult}
          <div class="fake-summary">
            <div><span>状态</span><strong>{dns.fakeResult.enabled ? '已启用' : '未启用'}</strong></div>
            <div><span>查询</span><strong>{dns.fakeResult.domain ?? dns.fakeResult.ip ?? dns.fakeQuery}</strong></div>
            <div><span>结果</span><strong>{dns.fakeResult.fake_ip ?? dns.fakeResult.domain ?? '未命中'}</strong></div>
            {#if dns.fakeResult.stats}
              <div>
                <span>Live / Retired / Capacity</span>
                <strong>
                  {dns.fakeResult.stats.live_mappings} / {dns.fakeResult.stats.retired_addresses ?? 0} / {dns.fakeResult.stats.capacity}
                </strong>
              </div>
              <div>
                <span>分配 / 过期 / 驱逐</span>
                <strong>
                  {dns.fakeResult.stats.allocations} / {dns.fakeResult.stats.expirations} / {dns.fakeResult.stats.evictions}
                </strong>
              </div>
              <div>
                <span>耗尽 / 冲突 / Reverse miss</span>
                <strong>
                  {dns.fakeResult.stats.exhaustions} / {dns.fakeResult.stats.collisions} / {dns.fakeResult.stats.reverse_misses}
                </strong>
              </div>
            {/if}
          </div>
        {:else}
          <div class="console-empty">
            输入域名或 Fake-IP 地址反查当前映射；清理仅影响内核 Fake-IP 池。
          </div>
        {/if}
      </section>
    {/if}
  </div>
{:else if section === 'all'}
  <section class="diag-tool cache-tool" aria-label="DNS 缓存">
    <div class="diag-head">
      <h2 class="diag-title">DNS 缓存</h2>
      <p class="diag-hint">独立读取内核解析缓存，不进行 DNS 查询、不分配 Fake-IP。留空域名读取有界列表。</p>
    </div>
    <div class="diag-form">
      <label>
        域名（可选）
        <Input aria-label="缓存域名" placeholder="留空列出缓存" bind:value={dns.cacheDomain} disabled={dns.cacheLoading} />
      </label>
      <label>
        列表上限（1–500）
        <Input aria-label="缓存列表上限" type="number" min="1" max="500" step="1" bind:value={dns.cacheLimit} disabled={dns.cacheLoading} />
      </label>
      <Button onclick={() => dns.runCache()} disabled={!dns.jobs.ready || dns.cacheLoading}>
        {dns.cacheLoading ? '读取中…' : '读取缓存'}
      </Button>
    </div>
    {#if dns.cacheError}<div class="diag-error" role="status">{dns.cacheError}</div>{/if}
    {#if dns.cacheResult}
      {@const cache = dns.cacheResult}
      <div class="cache-facts" aria-label="当前 DNS 缓存结果">
        <p>{cache.enabled ? '内核缓存已启用' : '内核缓存未启用'}</p>
        {#if cache.domain !== undefined}
          <p>域名：{cache.domain}</p>
          <p>{cache.hit ? '命中缓存' : '未命中缓存；没有发起新解析'}</p>
          {#if cache.hit}
            <p>地址：{cache.addresses?.join(' · ') || '未提供'}</p>
            <p>剩余 TTL：{cache.ttl_seconds ?? '—'} 秒</p>
          {/if}
        {:else}
          <p>本次返回 {cache.count ?? '—'} 项；仅表示当前上限内的实时列表，不是缓存总量或完整历史。</p>
          {#if cache.entries?.length === 0}<p>本次读取没有缓存条目</p>{/if}
          {#each cache.entries ?? [] as entry}
            <dl>
              <dt>域名</dt><dd>{entry.domain}</dd>
              <dt>地址</dt><dd>{entry.addresses.join(' · ') || '未提供'}</dd>
              <dt>剩余 TTL</dt><dd>{entry.ttl_seconds ?? '—'} 秒</dd>
            </dl>
          {/each}
        {/if}
      </div>
    {/if}
  </section>

  <section class="diag-tool">
    <div class="diag-head-row">
      <div class="diag-head">
        <span class="diag-title">Fake-IP 映射</span>
        <span class="diag-hint">查看已有映射；清理只影响内核 Fake-IP，不会清除外部应用的 DNS 缓存</span>
      </div>
      <Button
        variant="outline"
        size="sm"
        class="fake-config-button"
        onclick={() => store.openSettings('dns')}
        title="管理内核 Fake-IP 配置"
      >
        <Settings2 />管理内核配置
      </Button>
    </div>
    <div class="diag-form">
      <Select.Root
        type="single"
        value={dns.fakeDirection}
        disabled={dns.fakeLoading || dns.fakeClearLoading}
        onValueChange={(value) => {
          if (value === 'domain' || value === 'ip') dns.fakeDirection = value;
        }}
      >
        <Select.Trigger class="diag-select" aria-label="Fake-IP 查询方向">
          {dns.fakeDirection === 'domain' ? '域名 → Fake-IP' : 'Fake-IP → 域名'}
        </Select.Trigger>
        <Select.Content>
          <Select.Item value="domain" label="域名 → Fake-IP">域名 → Fake-IP</Select.Item>
          <Select.Item value="ip" label="Fake-IP → 域名">Fake-IP → 域名</Select.Item>
        </Select.Content>
      </Select.Root>
      <Input
        class="diag-input"
        placeholder={dns.fakeDirection === 'domain' ? 'open.bigmodel.cn' : '198.18.0.2'}
        bind:value={dns.fakeQuery}
        onkeydown={(event) => event.key === 'Enter' && dns.runFakeIp()}
        disabled={dns.fakeLoading || dns.fakeClearLoading}
      />
      <Button
        size="sm"
        onclick={() => dns.runFakeIp()}
        disabled={!dns.jobs.ready || dns.fakeLoading || dns.fakeClearLoading || !dns.fakeQuery.trim()}
      >
        {#if dns.fakeLoading}<LoaderCircle class="animate-spin" />{:else}<Search />{/if}
        {dns.fakeLoading ? '查询中…' : '查询'}
      </Button>
      <Button
        variant="outline"
        size="sm"
        onclick={() => dns.clearFakeIp('selected')}
        disabled={!dns.jobs.ready || dns.fakeLoading || dns.fakeClearLoading || !dns.fakeQuery.trim()}
      >
        {#if dns.fakeClearLoading}<LoaderCircle class="animate-spin" />{:else}<Trash2 />{/if}删除当前映射
      </Button>
      <Button
        variant="destructive"
        size="sm"
        onclick={() => dns.clearFakeIp('all')}
        disabled={!dns.jobs.ready || dns.fakeLoading || dns.fakeClearLoading}
      >
        {#if dns.fakeClearLoading}<LoaderCircle class="animate-spin" />{:else}<Trash2 />{/if}清空全部
      </Button>
    </div>
    {#if dns.fakeError}<div class="diag-error">{dns.fakeError}</div>{/if}
    {#if dns.fakeMessage}<div class="diag-success" role="status">{dns.fakeMessage}</div>{/if}
    {#if dns.fakeResult}
      <div class="fake-summary">
        <div><span>状态</span><strong>{dns.fakeResult.enabled ? '已启用' : '未启用'}</strong></div>
        <div><span>查询</span><strong>{dns.fakeResult.domain ?? dns.fakeResult.ip ?? dns.fakeQuery}</strong></div>
        <div><span>结果</span><strong>{dns.fakeResult.fake_ip ?? dns.fakeResult.domain ?? '未命中'}</strong></div>
        {#if dns.fakeResult.stats}
          <div>
            <span>Live / Retired / Capacity</span>
            <strong>{dns.fakeResult.stats.live_mappings} / {dns.fakeResult.stats.retired_addresses ?? 0} / {dns.fakeResult.stats.capacity}</strong>
          </div>
          <div>
            <span>分配 / 过期 / 驱逐</span>
            <strong>{dns.fakeResult.stats.allocations} / {dns.fakeResult.stats.expirations} / {dns.fakeResult.stats.evictions}</strong>
          </div>
          <div>
            <span>耗尽 / 冲突 / Reverse miss</span>
            <strong>{dns.fakeResult.stats.exhaustions} / {dns.fakeResult.stats.collisions} / {dns.fakeResult.stats.reverse_misses}</strong>
          </div>
        {/if}
      </div>
    {/if}
  </section>
{/if}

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

  .job-item {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    font-size: 11px;
  }

  .job-item > :global(svg) { width: 13px; height: 13px; flex: 0 0 auto; }
  .job-item > span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .job-item > small { margin-left: auto; color: var(--muted-foreground); white-space: nowrap; }

  .diag-tool {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: var(--diagnostic-block-gap, 10px);
    padding: 0 0 var(--diagnostic-section-gap, 16px);
    flex-shrink: 0;
  }

  .diag-tool.console-col {
    flex: 1;
    min-height: 0;
    padding: 12px 14px;
    overflow-y: auto;
  }

  .diag-tool + .diag-tool {
    padding-top: var(--diagnostic-section-gap, 16px);
    border-top: 1px solid var(--border);
  }

  .diag-head {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .lookup-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    min-height: var(--control-height);
  }

  .head-title-group,
  .head-actions {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
  }

  .head-meta {
    font-size: 11px;
    color: var(--muted-foreground);
    white-space: nowrap;
  }

  .diag-head-row {
    flex-wrap: wrap;
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    gap: 12px;
  }

  :global(.fake-config-button) {
    flex: 0 0 auto;
  }

  .diag-title {
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
  }

  .diag-hint {
    font-size: 11.5px;
    color: var(--muted-foreground);
    opacity: 0.85;
  }

  .diag-form {
    min-width: 0;
    display: flex;
    align-items: var(--diagnostic-align, center);
    flex-wrap: wrap;
    gap: var(--diagnostic-form-gap, 7px);
  }

  :global(.diag-select) {
    width: 156px;
    flex: 0 0 156px;
  }

  .cache-console {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .cache-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 8px;
    padding: 8px 14px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }

  .cache-toolbar-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .console-cache-pane {
    flex: 1;
    min-height: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .cache-inline-form {
    align-items: center;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
    background: color-mix(in srgb, var(--muted) 25%, transparent);
    flex-shrink: 0;
  }

  .cache-facts {
    flex: 1;
    min-height: 0;
    padding: 12px 14px;
    overflow-y: auto;
  }

  :global(.cache-limit-input) {
    width: 76px;
    flex: 0 0 76px;
  }

  .cache-status-line {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 10px;
    font-size: 12px;
    color: var(--muted-foreground);
  }

  .cache-table {
    border: 1px solid var(--border);
    border-radius: 9px;
    overflow: hidden;
  }

  .cache-thead,
  .cache-trow {
    display: grid;
    grid-template-columns: minmax(140px, 1.2fr) minmax(160px, 1.4fr) 78px 86px;
    gap: 10px;
    align-items: center;
    padding: 7px 12px;
    border-bottom: 1px solid var(--border);
  }

  .cache-thead {
    background: var(--surface);
    font-size: 11px;
    font-weight: 600;
    color: var(--muted-foreground);
  }

  .cache-trow {
    font-size: 12px;
  }

  .cache-trow:last-child {
    border-bottom: none;
  }

  .truncate {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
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

  .fake-summary {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px;
  }

  .fake-summary > div {
    display: flex;
    min-width: 0;
    flex-direction: column;
    gap: 3px;
    padding: 9px 10px;
    border: 1px solid var(--border);
    border-radius: 8px;
    background: var(--surface);
  }

  .fake-summary span { color: var(--muted-foreground); font-size: 11px; }
  .fake-summary strong { overflow-wrap: anywhere; font-family: var(--font-mono); font-size: 12px; }

  :global(.diag-input) {
    height: var(--control-height);
    font-size: 12px;
    flex: 1;
    min-width: 0;
  }

  .diag-state {
    padding: 4px 2px;
    font-size: 11.5px;
    color: var(--muted-foreground);
  }

  .diag-error {
    padding: 7px 10px;
    border-radius: 7px;
    border: 1px solid color-mix(in srgb, var(--destructive) 22%, var(--border));
    background: color-mix(in srgb, var(--destructive) 8%, transparent);
    color: var(--destructive);
    font-size: 11.5px;
    font-family: var(--font-mono);
    user-select: text;
    -webkit-user-select: text;
  }

  .diag-success {
    padding: 7px 10px;
    border-radius: 7px;
    border: 1px solid color-mix(in srgb, var(--success) 24%, var(--border));
    background: color-mix(in srgb, var(--success) 9%, transparent);
    color: var(--success);
    font-size: 11.5px;
  }

  .diag-result {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .diag-meta {
    flex-wrap: wrap;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 11px;
    color: var(--muted-foreground);
    font-family: var(--font-mono);
  }

  :global(.diag-copy) {
    margin-left: auto;
    font-size: 11px;
  }

  .copy-feedback {
    margin-left: auto;
    color: var(--success);
    font-family: inherit;
  }

  .copy-feedback + :global(.diag-copy) {
    margin-left: 0;
  }

  .dns-list {
    display: flex;
    flex-direction: column;
    border: 1px solid var(--border);
    border-radius: 8px;
    overflow: hidden;
  }

  .dns-attempts { display: flex; flex-direction: column; gap: 5px; margin-top: 4px; }
  .dns-attempts > strong { font-size: 11px; color: var(--muted-foreground); }
  .dns-attempts > div { padding: 7px 10px; border: 1px solid var(--border); border-radius: 7px; background: var(--surface); }
  .dns-attempts > div.failed { border-color: color-mix(in srgb, var(--destructive) 32%, var(--border)); }
  .dns-attempts span, .dns-attempts small { display: block; overflow-wrap: anywhere; }
  .dns-attempts span { font-family: var(--font-mono); font-size: 11px; }
  .dns-attempts small { margin-top: 2px; color: var(--muted-foreground); font-size: 10.5px; }

  .dns-rec {
    flex-wrap: wrap;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    font-size: 11.5px;
    border-bottom: 1px solid var(--border);
  }

  .dns-rec:last-child { border-bottom: none; }

  .dns-type {
    font-family: var(--font-mono);
    font-weight: 700;
    color: var(--accent-foreground);
    min-width: 44px;
    flex-shrink: 0;
  }

  .dns-name {
    font-family: var(--font-mono);
    color: var(--muted-foreground);
    flex-shrink: 0;
    max-width: 160px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .dns-value {
    flex: 1;
    font-family: var(--font-mono);
    color: var(--foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    user-select: text;
    -webkit-user-select: text;
  }

  .dns-ttl {
    font-size: 10.5px;
    font-family: var(--font-mono);
    color: var(--muted-foreground);
    flex-shrink: 0;
  }

  .mono {
    font-family: var(--font-mono);
    font-variant-numeric: tabular-nums;
  }

  .diag-json {
    margin: 0;
    padding: 8px 10px;
    border-radius: 7px;
    background: var(--muted);
    color: var(--foreground);
    font-size: 11px;
    font-family: var(--font-mono);
    line-height: 1.5;
    overflow: auto;
    white-space: pre;
    max-height: 240px;
    user-select: text;
    -webkit-user-select: text;
  }

  .cache-tool label { display: flex; flex-direction: column; gap: var(--diagnostic-label-gap, 6px); min-width: 0; flex: 1 1 150px; font-size: 12px; }
  .cache-facts { font-size: 12px; overflow-wrap: anywhere; }
  .cache-facts dl { display: grid; grid-template-columns: 75px minmax(0, 1fr); gap: 7px; border-top: 1px solid var(--border); padding: 10px 0; }
  .cache-facts dd { min-width: 0; overflow-wrap: anywhere; }

  .diag-tool :global(button:not(.lookup-head button):not(.cache-trow button):not(.diag-meta button)),
  .diag-tool :global(input),
  .job-strip :global(button) {
    min-height: var(--diagnostic-field-height, 44px);
  }

  @media (max-width: 680px) {
    .fake-summary { grid-template-columns: minmax(0, 1fr); }
    .cache-thead, .cache-trow { grid-template-columns: minmax(0, 1fr) minmax(0, 1fr) 64px; }
    .cache-thead > :last-child, .cache-trow > :last-child { display: none; }
  }

  @media (max-width: 360px) {
    .dns-name { max-width: 100%; }
  }
</style>
