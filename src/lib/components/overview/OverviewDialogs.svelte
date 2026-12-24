<script lang="ts">
  import { ChevronRight, RefreshCw } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import * as Dialog from '$lib/components/ui/dialog';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { runtimeSignals } from '$lib/features/observations/runtime-signals.svelte';
  import { setDetailStreams } from '$lib/features/observations/overview-digest.svelte';
  import { configApplyHealthSummary, controlLinkBackoffLabel, controlLinkPhaseLabel, degradedReasonLabel } from '$lib/services/kernel-health';
  import { formatOverviewSpeed } from '$lib/services/overview-traffic';
  import { formatBinaryBytes, passiveRelayStateLabel, type OverviewModel } from './model';
  import type { OverviewActions, OverviewFeedback, OverviewNetwork } from './types';
  import OperationFeedback from './OperationFeedback.svelte';
  import FlaggedText from '$lib/components/FlaggedText.svelte';

  let { model, network, feedback, actions, busy, refreshing, canEnableTun, canDisableTun, canRecoverTun = canDisableTun, inspect = $bindable(false), policies = $bindable(false), version = $bindable(false), detailTab = $bindable('capture') }: {
    model: OverviewModel; network: OverviewNetwork; feedback: OverviewFeedback; actions: OverviewActions;
    busy: boolean; refreshing: boolean; canEnableTun: boolean; canDisableTun: boolean; canRecoverTun?: boolean; inspect?: boolean; policies?: boolean; version?: boolean; detailTab?: string;
  } = $props();

  let refreshingDnsQueries = $state(false);
  let inspectContentRef = $state<HTMLElement | null>(null);
  let expandedOutboundGroups = $state<Record<string, boolean>>({});
  let expandedPeerAllowedIps = $state<Record<string, boolean>>({});

  function isOutboundGroupExpanded(tag: string): boolean {
    return expandedOutboundGroups[tag] === true;
  }

  function toggleOutboundGroup(tag: string) {
    expandedOutboundGroups = {
      ...expandedOutboundGroups,
      [tag]: !isOutboundGroupExpanded(tag),
    };
  }

  function isPeerAllowedIpsExpanded(key: string): boolean {
    return expandedPeerAllowedIps[key] === true;
  }

  function togglePeerAllowedIps(key: string) {
    expandedPeerAllowedIps = {
      ...expandedPeerAllowedIps,
      [key]: !isPeerAllowedIpsExpanded(key),
    };
  }

  function focusActiveInspectTab(event: Event) {
    event.preventDefault();
    const activeTab = inspectContentRef?.querySelector<HTMLElement>(
      '[data-slot="segmented-item"][data-state="on"]',
    );
    (activeTab ?? inspectContentRef)?.focus({ preventScroll: true });
  }

  const tun = $derived(model.tunSnapshot);
  const tunIssue = $derived(model.findings.find((finding) => finding.target === 'tun' || (finding.target === 'dns' && tun?.hostDns?.state === 'error')));
  const tunNeedsRecover = $derived(model.tunConfirmed && tun?.enabled === true && (!tun.healthy || !!model.egress.issue || tun.hostDns?.state === 'error'));
  const source = $derived(tun?.configSource === 'profile' ? `配置：${tun.configSourceName ?? '当前配置'}` : tun?.configSource === 'app' ? 'ZNet-Sink 缺省' : tun?.configSource === 'runtime' ? '临时运行态' : '尚未取得');
  const probeSummary = $derived(!model.ready ? '等待内核确认' : !model.groups.length ? '没有运行策略组' : model.groups.some((group) => group.failed) ? `${model.groups.filter((group) => group.failed).length} 个已选出口探测失败` : model.groups.every((group) => group.health === '最近探测成功') ? '已选出口有近期成功探测' : '部分已选出口尚无近期探测');
  const hostSnapshot = $derived(model.hostLoad?.snapshot ?? null);
  const inspectTabs = $derived([
    { value: 'capture', label: '流量接管' },
    { value: 'dns', label: '域名解析' },
    { value: 'egress', label: '网络出口' },
    ...(hostSnapshot ? [{ value: 'host', label: '宿主机负载' }] : []),
    { value: 'checks', label: '就绪检查' },
  ]);
  const recentDnsRecords = $derived(runtimeSignals.recentDnsQueries.slice(0, 12));
  const activeInterfaces = $derived(
    (hostSnapshot?.network ?? [])
      .filter((iface) => (iface.rxBytesPerSecond ?? 0) > 0 || (iface.txBytesPerSecond ?? 0) > 0)
      .slice(0, 6),
  );

  $effect(() => {
    if (detailTab === 'host' && !hostSnapshot) {
      detailTab = 'capture';
    }
  });

  $effect(() => {
    const dnsOpen = inspect && detailTab === 'dns';
    void setDetailStreams({ dns: dnsOpen });
    if (dnsOpen && guiState.supportsRecentDnsQueries) {
      void refreshDnsHistory();
    }
    return () => {
      if (dnsOpen) void setDetailStreams({ dns: false });
    };
  });

  async function refreshDnsHistory() {
    if (refreshingDnsQueries || !guiState.supportsRecentDnsQueries) return;
    refreshingDnsQueries = true;
    try {
      await guiState.refreshRecentDnsQueries(50);
    } finally {
      refreshingDnsQueries = false;
    }
  }

  function dnsOutcomeLabel(outcome: string): string {
    switch (outcome) {
      case 'cache_hit': return '缓存';
      case 'fake_ip': return 'Fake-IP';
      case 'upstream_answer': return '上游';
      case 'nx_domain': return 'NXDOMAIN';
      case 'error': return '失败';
      default: return outcome;
    }
  }

  function formatInterfaceRate(bytesPerSec: number | null | undefined): string {
    if (bytesPerSec == null || !Number.isFinite(bytesPerSec)) return '—';
    return formatOverviewSpeed(bytesPerSec / (1024 * 1024));
  }

  function navigate(target: Parameters<OverviewActions['navigate']>[0]) { inspect = policies = version = false; actions.navigate(target); }

  function relatedSettingsTarget(): Parameters<OverviewActions['navigate']>[0] {
    if (detailTab === 'capture') return 'tun';
    if (detailTab === 'dns') return 'dns';
    if (detailTab === 'host') return 'core';
    if (detailTab === 'egress' && model.outboundDevices.length > 0) return 'endpoints';
    return 'network';
  }
</script>

<Dialog.Root bind:open={policies}>
  <Dialog.Content class="max-w-[520px]">
    <Dialog.Header><Dialog.Title>当前策略选择</Dialog.Title><Dialog.Description>按策略组切换出口，规则继续引用原策略组。自动选择组由内核决定出口。</Dialog.Description></Dialog.Header>
    <Dialog.Body>
      {#if policies}
        {#each model.groups as group (group.name)}
          <div class="policy-edit">
            <div class="policy-name"><strong><FlaggedText text={group.name} /></strong><span>{group.switchable ? '可切换' : ['urltest', 'url_test'].includes(group.kind.toLowerCase()) ? '自动测速' : '策略管理'}</span></div>
            {#if group.switchable}<FieldSelect aria-label={`${group.name} 当前出口`} bind:value={() => group.selectedTag, (value) => actions.choosePolicy(group.name, value)} disabled={busy || !model.groupsReady} options={group.options} placeholder="等待选择" />{:else}<p class="automatic-choice"><FlaggedText text={group.selectionLabel} /> · {group.delay}</p>{/if}
            <p>已确认：<FlaggedText text={group.selectionLabel} /> · {group.health}</p><OperationFeedback {feedback} target={`policy:${group.name}`} />
          </div>
        {:else}<p class="hint">{model.ready ? '当前没有运行策略组。静态直连出站不会生成策略组。' : '内核未就绪，暂时无法取得实际策略选择。'}</p>{/each}
      {/if}
    </Dialog.Body>
    <Dialog.Footer><Button variant="outline" onclick={() => navigate('nodes')}>节点与测速</Button><Button onclick={() => policies = false}>完成</Button></Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={inspect}>
  <Dialog.Content
    bind:ref={inspectContentRef}
    class="max-w-[580px]"
    onOpenAutoFocus={focusActiveInspectTab}
  >
    <Dialog.Header><Dialog.Title>网络检查</Dialog.Title><Dialog.Description>查看接管、解析、出口与观测状态，按具体原因处理。状态响应：{model.freshness}。</Dialog.Description></Dialog.Header>
    <Dialog.Body>
      <SegmentedControl.Root bind:value={detailTab} aria-label="检查项目" class="inspection-tabs">
        {#each inspectTabs as tab}<SegmentedControl.Item value={tab.value}>{tab.label}</SegmentedControl.Item>{/each}
      </SegmentedControl.Root>
      <dl class="diagnostic-facts">
        {#if detailTab === 'capture'}
          <div><dt>系统代理</dt><dd>{model.proxy} · {model.endpoint}</dd></div>
          <div><dt>TUN 状态</dt><dd class:danger={!!tunIssue}>{model.tunLabel}{model.tunConfirmed && tun?.desiredEnabled && !tun.enabled ? ' · 期望开启' : ''}</dd></div>
          {#if model.tunConfirmed && tun?.desiredEnabled && !tun.enabled}
            <div><dt>流量接管</dt><dd><Button variant="outline" size="sm" disabled={busy || !canEnableTun} onclick={() => actions.setTun(true)}>重新开启 TUN</Button></dd></div>
          {:else if tunNeedsRecover}
            <div><dt>恢复操作</dt><dd><Button variant="outline" size="sm" disabled={busy || !canRecoverTun} onclick={actions.recoverTun}>立即重试 TUN</Button></dd></div>
          {/if}
          {#if model.tunLifecyclePhase}<div><dt>生命周期阶段</dt><dd>{model.tunLifecyclePhase}</dd></div>{/if}
          <div><dt>接管参数</dt><dd>{model.tunDetails}</dd></div>
          <div><dt>地址 / 配置来源</dt><dd>{model.tunConfirmed && tun?.enabled ? (tun.addresses?.join(' · ') || tun.addr || '—') : '—'} · {source}</dd></div>
          <div><dt>实际出口</dt><dd>IPv4：{model.ipv4} · IPv6：{model.ipv6}</dd></div>
          <div><dt>网络代次 / 回退</dt><dd class:warning={model.tunReconciling}>{model.networkGeneration} / IPv6 → IPv4 {model.tunConfirmed && tun?.enabled ? tun.ipv6ToIpv4Fallbacks : '—'} 次</dd></div>
          {#if tunIssue}<div><dt>异常原因</dt><dd class="danger">{tunIssue.detail}</dd></div>{/if}
        {:else if detailTab === 'dns'}
          <div><dt>当前解析路径</dt><dd>{model.dns}</dd></div>
          <div><dt>DNS 拦截次数</dt><dd>{model.tunConfirmed && tun?.enabled ? tun.dnsHijackedQueries : '—'}</dd></div>
          {#if tun?.hostDns}<div><dt>系统解析入口</dt><dd>{tun.hostDns.state === 'configured' ? `已配置到 ${tun.hostDns.server}` : tun.hostDns.state === 'error' ? tun.hostDns.error : tun.hostDns.state === 'pending' ? '正在确认 DNS 接管' : '未启用系统 DNS 接管'}</dd></div>{/if}
          <div><dt>判断范围</dt><dd>以上表示配置与接管状态，不能代替具体域名的解析测试。</dd></div>
        {:else if detailTab === 'egress'}
          <div><dt>IPv4 出口</dt><dd>{model.ipv4}</dd></div>
          <div><dt>IPv6 出口</dt><dd>{model.ipv6}</dd></div>
          <div><dt>本地网络检测</dt><dd>{network.loading ? '检测中…' : network.error ?? (network.ip || '待检测')}{network.description ? ` · ${network.description}` : ''}</dd></div>
          <div><dt>检测范围</dt><dd>公网地址检测跟随本机当前网络与代理设置，不代表每个策略组的出口地址。</dd></div>
          <div><dt>策略组探测</dt><dd>{probeSummary}</dd></div>
          {#if model.controlLink && model.controlLink.phase !== 'disabled'}
            {@const link = model.controlLink}
            <div>
              <dt>远控连接</dt>
              <dd class="obs-stack">
                <div class="obs-item">
                  <span class="obs-badge" class:danger-badge={link.phase === 'backoff' || link.consecutiveFailures > 0}>
                    {controlLinkPhaseLabel(link.phase)}
                  </span>
                  {#if link.connectedUrl}<span class="obs-meta mono">{link.connectedUrl}</span>{/if}
                  {#if link.activeSubscription}<span class="obs-meta mono">订阅 {link.activeSubscription}</span>{/if}
                  {#if link.consecutiveFailures > 0 || link.nextBackoffMs !== undefined}
                    <span class="obs-meta">失败 {link.consecutiveFailures} 次{link.nextBackoffMs !== undefined ? ` · 退避 ${controlLinkBackoffLabel(link.nextBackoffMs)}` : ''}</span>
                  {/if}
                  {#if link.lastError}<span class="obs-meta danger">{link.lastError}</span>{/if}
                </div>
              </dd>
            </div>
          {/if}
          {#if model.outboundDeviceGroups.length > 0}
            <div>
              <dt>出站设备健康</dt>
              <dd class="obs-stack">
                {#each model.outboundDeviceGroups as group (group.tag)}
                  {@const expanded = isOutboundGroupExpanded(group.tag)}
                  <div
                    class="outbound-group-card"
                    class:is-error={group.severity === 'error'}
                    data-endpoint-tag={group.tag}
                  >
                    <button
                      type="button"
                      data-slot="surface-button"
                      class="outbound-group-trigger"
                      aria-expanded={expanded}
                      onclick={() => toggleOutboundGroup(group.tag)}
                    >
                      <span class="outbound-chevron" class:expanded aria-hidden="true">
                        <ChevronRight size={13} />
                      </span>
                      <span class="outbound-group-heading">
                        <span class="outbound-group-identity">
                          <span class="obs-title mono">{group.tag}</span>
                          {#if group.protocolLabel}
                            <span class="outbound-sep" aria-hidden="true">·</span>
                            <span class="obs-meta">{group.protocolLabel}</span>
                          {/if}
                          <span class="outbound-sep" aria-hidden="true">·</span>
                          <span class="obs-meta">{group.peerCount} 个 Peer</span>
                        </span>
                        <span class="outbound-group-badges">
                          {#each group.summaryBadges as badge (badge.key)}
                            <span
                              class="obs-badge"
                              class:danger-badge={badge.tone === 'error'}
                              class:healthy-badge={badge.tone === 'healthy'}
                            >
                              {badge.label}
                            </span>
                          {/each}
                        </span>
                      </span>
                    </button>
                    {#if expanded}
                      <div class="outbound-peer-list" role="list" aria-label={`${group.tag} Peer 健康列表`}>
                        {#each group.peers as peer (peer.key)}
                          {@const ipsExpanded = isPeerAllowedIpsExpanded(peer.key)}
                          <div class="outbound-peer-row" role="listitem" data-peer-index={peer.peerIndex}>
                            <div class="outbound-peer-main">
                              <span class="outbound-peer-name">{peer.displayName}</span>
                              {#if peer.allowedIps.length === 1}
                                <span class="outbound-ip-chip mono">{peer.allowedIps[0]}</span>
                              {:else if peer.allowedIps.length > 1}
                                {#if !ipsExpanded}
                                  <span class="outbound-ip-chip mono">{peer.allowedIps[0]}</span>
                                {/if}
                                <button
                                  type="button"
                                  data-slot="surface-button"
                                  class="outbound-ip-toggle"
                                  aria-expanded={ipsExpanded}
                                  onclick={() => togglePeerAllowedIps(peer.key)}
                                >
                                  {ipsExpanded ? '收起网段' : `+${peer.allowedIps.length - 1} 个网段`}
                                </button>
                              {/if}
                              <span
                                class="obs-badge outbound-peer-state"
                                class:danger-badge={peer.severity === 'error'}
                                class:healthy-badge={peer.severity === 'healthy'}
                              >
                                {peer.stateLabel}
                              </span>
                              {#if peer.resolutionFailureHint}
                                <span class="obs-badge danger-badge">{peer.resolutionFailureHint}</span>
                              {/if}
                            </div>
                            {#if peer.allowedIps.length > 1 && ipsExpanded}
                              <div class="outbound-ip-expanded" aria-label={`${peer.displayName} 允许网段`}>
                                {#each peer.allowedIps as cidr (cidr)}
                                  <span class="outbound-ip-chip mono">{cidr}</span>
                                {/each}
                              </div>
                            {/if}
                            <div class="outbound-peer-meta">
                              握手 {peer.handshakeAgeLabel} · 认证包 {peer.authenticatedPacketAgeLabel}
                            </div>
                          </div>
                        {/each}
                      </div>
                    {/if}
                  </div>
                {/each}
              </dd>
            </div>
          {/if}
          {#if model.passiveRelayAlerts.length > 0}
            <div>
              <dt>节点被动隔离</dt>
              <dd class="obs-stack">
                {#each model.passiveRelayAlerts as alert (`${alert.policyTag}::${alert.memberTag}`)}
                  <div class="obs-item">
                    <span class="obs-title">{alert.policyTag} → {alert.memberTag}</span>
                    <span class="obs-badge warning-badge">{passiveRelayStateLabel(alert.state)}</span>
                    <span class="obs-meta mono">
                      {alert.target}{alert.port ? `:${alert.port}` : ''}{alert.quarantineDurationMs ? ` · 隔离 ${Math.round(alert.quarantineDurationMs / 1000)}s` : ''}
                    </span>
                  </div>
                {/each}
              </dd>
            </div>
          {/if}
        {:else if detailTab === 'host' && hostSnapshot && model.hostLoad}
          <div><dt>CPU 负载</dt><dd class="mono">{model.hostLoad.cpuLabel}{#if hostSnapshot.cpuAccountingBasis}<span class="obs-meta"> · {hostSnapshot.cpuAccountingBasis}</span>{/if}</dd></div>
          <div><dt>系统内存</dt><dd class="mono">{model.hostLoad.memoryLabel}{#if hostSnapshot.memory}<span class="obs-meta"> · 可用 {formatBinaryBytes(hostSnapshot.memory.availableBytes)}</span>{/if}</dd></div>
          {#if hostSnapshot.filesystem}
            <div><dt>文件系统</dt><dd class="mono">{formatBinaryBytes(hostSnapshot.filesystem.usedBytes)} / {formatBinaryBytes(hostSnapshot.filesystem.totalBytes)}<span class="obs-meta"> · 可用 {formatBinaryBytes(hostSnapshot.filesystem.availableBytes)}</span></dd></div>
          {/if}
          {#if hostSnapshot.process}
            <div>
              <dt>内核进程内存</dt>
              <dd class="mono">
                RSS {formatBinaryBytes(hostSnapshot.process.rssBytes)}
                {#if hostSnapshot.process.cgroupMemoryBytes != null}
                  <span class="obs-meta">
                    · cgroup {formatBinaryBytes(hostSnapshot.process.cgroupMemoryBytes)}{hostSnapshot.process.cgroupMemoryLimitBytes != null ? ` / ${formatBinaryBytes(hostSnapshot.process.cgroupMemoryLimitBytes)}` : ''}
                  </span>
                {/if}
              </dd>
            </div>
          {/if}
          {#if activeInterfaces.length > 0}
            <div>
              <dt>活跃网卡速率</dt>
              <dd class="obs-stack">
                {#each activeInterfaces as iface (iface.name)}
                  <div class="obs-item">
                    <span class="obs-title">{iface.displayName || iface.name}</span>
                    <span class="obs-meta mono">↓ {formatInterfaceRate(iface.rxBytesPerSecond)} · ↑ {formatInterfaceRate(iface.txBytesPerSecond)}</span>
                  </div>
                {/each}
              </dd>
            </div>
          {/if}
        {:else}
          <div><dt>检查时间</dt><dd>{model.selfTestAge}{model.selfTestStale ? ' · 结果待刷新' : ''}</dd></div>
          {#if model.ready && (model.kernelDegraded || model.healthStatus === 'unknown')}
            <div>
              <dt>运行健康</dt>
              <dd class:danger={model.forwardingReady === false} class:warning={model.forwardingReady !== false}>
                {model.healthStatus === 'unknown'
                  ? (model.probeSource === 'ping_fallback' ? '控制接口可通信 · 旧版内核健康待确认' : '控制接口可通信 · 健康待确认')
                  : model.forwardingReady === false
                    ? '控制接口可通信 · 转发未就绪'
                    : '控制接口可通信 · 局部降级（主要转发正常）'}
                {#if model.degradedReasons.length > 0}
                  <span class="obs-meta"> · {model.degradedReasons.map(degradedReasonLabel).join('；')}</span>
                {/if}
              </dd>
            </div>
          {/if}
          {#if model.lastConfigApply}
            <div>
              <dt>配置应用</dt>
              <dd class:danger={!model.lastConfigApply.succeeded && !model.lastConfigApply.retryable} class:warning={!model.lastConfigApply.succeeded && model.lastConfigApply.retryable}>
                {configApplyHealthSummary(model.lastConfigApply)}
                {#if !model.lastConfigApply.succeeded && model.lastConfigApply.error}
                  <span class="obs-meta"> · {model.lastConfigApply.error}</span>
                {/if}
              </dd>
            </div>
          {/if}
          {#if model.pendingCleanup || model.isolatedComponents > 0 || model.isolatedInbounds > 0}
            <div>
              <dt>运行隔离</dt>
              <dd class="warning">
                {[
                  model.isolatedComponents > 0 ? `已隔离组件 ${model.isolatedComponents} 个` : '',
                  model.isolatedInbounds > 0 ? `已隔离入站 ${model.isolatedInbounds} 个` : '',
                  model.pendingCleanup ? '旧资源清理中' : '',
                ].filter(Boolean).join(' · ')}
              </dd>
            </div>
          {/if}
          {#each model.findings as finding}<div><dt>{finding.title}</dt><dd>{finding.detail}<Button variant="link" size="sm" onclick={() => navigate(finding.target)}>去处理</Button></dd></div>{/each}
          {#each model.selfTest?.checks ?? [] as check}<div><dt>{check.status === 'pass' ? '通过' : check.status === 'warn' ? '提醒' : '未通过'} · {check.key}</dt><dd>{check.message || '—'}</dd></div>{/each}
          {#if !model.selfTest}<div><dt>检查状态</dt><dd>尚未取得就绪检查结果，请重新检查。</dd></div>{/if}
        {/if}
      </dl>

      {#if detailTab === 'dns'}
        <div class="dns-history-section">
          <div class="dns-history-header">
            <span class="dns-history-title">近期解析记录{#if guiState.supportsRecentDnsQueries && recentDnsRecords.length > 0} · {recentDnsRecords.length} 条{/if}</span>
            {#if guiState.supportsRecentDnsQueries}
              <Button variant="ghost" size="sm" disabled={refreshingDnsQueries} onclick={refreshDnsHistory}>
                <RefreshCw size={12} class={refreshingDnsQueries ? 'animate-spin' : ''} />
                刷新记录
              </Button>
            {/if}
          </div>
          {#if !guiState.supportsRecentDnsQueries}
            <p class="hint">当前内核未声明近期 DNS 解析观测能力（dns_query_events_v1）。</p>
          {:else if recentDnsRecords.length === 0}
            <p class="hint">暂无近期 DNS 解析记录，产生查询后将自动更新。</p>
          {:else}
            <div class="dns-history-list">
              {#each recentDnsRecords as rec (`${rec.queryId}-${rec.occurredAtUnixMs}-${rec.qname}`)}
                <div class="dns-history-row">
                  <div class="dns-history-main">
                    <span class="mono dns-qname" title={rec.qname}>{rec.qname}</span>
                    <span class="obs-badge">{rec.qtype}</span>
                    <span class="obs-badge" class:danger-badge={rec.outcome === 'error'} class:warning-badge={rec.outcome === 'nx_domain'}>
                      {dnsOutcomeLabel(rec.outcome)}
                    </span>
                    {#if rec.serverTag === 'hosts'}
                      <span class="obs-badge">Hosts</span>
                    {:else if rec.serverTag}
                      <span class="obs-meta mono">{rec.serverTag}</span>
                    {/if}
                    <span class="obs-meta mono">{rec.latencyMs} ms</span>
                  </div>
                  {#if rec.error}
                    <div class="dns-history-detail danger">{rec.error}</div>
                  {:else if rec.answers.length > 0}
                    <div class="dns-history-detail mono">{rec.answers.slice(0, 3).join(', ')}{rec.answers.length > 3 ? ` 等 ${rec.answers.length} 项` : ''}</div>
                  {/if}
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {/if}

      <OperationFeedback {feedback} target="checks" pendingLabel="正在读取运行状态与检测本地网络…" /><OperationFeedback {feedback} target="tun" />
    </Dialog.Body>
    <Dialog.Footer>
      <Button variant="ghost" onclick={() => navigate(relatedSettingsTarget())}>相关设置</Button>
      {#if tunIssue && canDisableTun}<Button variant="outline" disabled={busy} onclick={() => actions.setTun(false)}>{model.tunConfirmed && !model.tunSnapshot?.enabled ? '取消自动恢复' : '关闭 TUN'}</Button>{/if}
      <Button variant="outline" disabled={refreshing || busy} onclick={actions.refresh}>{refreshing ? '检查中…' : '重新检查'}</Button><Button onclick={() => inspect = false}>完成</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<Dialog.Root bind:open={version}>
  <Dialog.Content class="max-w-[460px]"><Dialog.Header><Dialog.Title>当前内核</Dialog.Title><Dialog.Description>当前运行信息与版本管理。</Dialog.Description></Dialog.Header><Dialog.Body><dl class="diagnostic-facts"><div><dt>运行版本</dt><dd>{model.version}</dd></div><div><dt>运行时长</dt><dd>{model.uptime}</dd></div></dl></Dialog.Body><Dialog.Footer><Button variant="outline" onclick={() => navigate('core')}>内核管理</Button><Button onclick={() => version = false}>关闭</Button></Dialog.Footer></Dialog.Content>
</Dialog.Root>

<style>
  .policy-edit + .policy-edit { margin-top:18px; }.policy-name { display:flex; justify-content:space-between; align-items:center; margin-bottom:8px; font-size:12px; }.policy-name span, .policy-edit p, .hint { color:var(--muted-foreground); font-size:11px; }.policy-edit p { margin:6px 0 0; }.policy-edit .automatic-choice { color:var(--foreground); font-size:12px; }
  .diagnostic-facts { margin:12px 0 0; }.diagnostic-facts > div { display:grid; grid-template-columns:100px minmax(0,1fr); gap:10px; padding:10px 0; border-bottom:1px solid var(--border); }dt { font-size:12px; color:var(--muted-foreground); }dd { font-size:12px; margin:0; overflow-wrap:anywhere; }.danger { color:var(--destructive); }.warning { color:var(--warning); }.mono { font-family:var(--font-mono); font-variant-numeric:tabular-nums; }
  .obs-stack { display:flex; flex-direction:column; gap:6px; }.obs-item { display:flex; flex-wrap:wrap; align-items:center; gap:6px; font-size:11.5px; }.obs-title { font-weight:500; color:var(--foreground); }.obs-meta { font-size:11px; color:var(--muted-foreground); }.obs-badge { display:inline-flex; align-items:center; padding:1px 6px; border-radius:999px; font-size:10.5px; background:var(--muted); color:var(--foreground); }.danger-badge { background:color-mix(in srgb,var(--destructive) 14%,transparent); color:var(--destructive); }.warning-badge { background:color-mix(in srgb,var(--warning) 16%,transparent); color:var(--warning); }.healthy-badge { background:color-mix(in srgb,#16a34a 14%,transparent); color:#15803d; }:global(.dark) .healthy-badge { background:color-mix(in srgb,#22c55e 18%,transparent); color:#86efac; }
  .outbound-group-card { border:1px solid var(--border); border-radius:8px; background:color-mix(in srgb,var(--muted) 32%,transparent); overflow:hidden; }
  .outbound-group-card.is-error { border-color:color-mix(in srgb,var(--destructive) 35%,var(--border)); }
  .outbound-group-trigger { width:100%; display:flex; align-items:flex-start; gap:6px; padding:7px 9px; text-align:left; background:transparent; border:0; color:inherit; cursor:pointer; font:inherit; }
  .outbound-group-trigger:hover { background:color-mix(in srgb,var(--muted) 55%,transparent); }
  .outbound-group-trigger:focus-visible { outline:2px solid var(--ring); outline-offset:-2px; }
  .outbound-chevron { display:inline-flex; align-items:center; justify-content:center; margin-top:2px; color:var(--muted-foreground); flex-shrink:0; transition:transform .14s ease; }
  .outbound-chevron.expanded { transform:rotate(90deg); }
  .outbound-group-heading { display:flex; flex-wrap:wrap; align-items:center; justify-content:space-between; gap:4px 8px; flex:1; min-width:0; font-size:11.5px; line-height:1.45; }
  .outbound-group-identity { display:inline-flex; flex-wrap:wrap; align-items:center; gap:3px 5px; min-width:0; }
  .outbound-group-badges { display:inline-flex; flex-wrap:wrap; align-items:center; gap:4px; }
  .outbound-sep { color:var(--muted-foreground); font-size:11px; }
  .outbound-peer-list { display:flex; flex-direction:column; gap:6px; padding:7px 9px 8px 18px; border-top:1px solid var(--border); background:var(--background); }
  .outbound-peer-row { display:flex; flex-direction:column; gap:3px; padding-bottom:6px; border-bottom:1px dashed color-mix(in srgb,var(--border) 75%,transparent); }
  .outbound-peer-row:last-child { padding-bottom:0; border-bottom:0; }
  .outbound-peer-main { display:flex; flex-wrap:wrap; align-items:center; gap:4px 6px; font-size:11.5px; }
  .outbound-peer-name { font-weight:500; color:var(--foreground); overflow-wrap:anywhere; }
  .outbound-peer-state { margin-left:auto; white-space:nowrap; }
  .outbound-peer-meta { font-size:11px; color:var(--muted-foreground); font-variant-numeric:tabular-nums; }
  .outbound-ip-chip { display:inline-flex; align-items:center; padding:0 5px; border-radius:4px; border:1px solid var(--border); background:color-mix(in srgb,var(--muted) 45%,transparent); font-size:10px; line-height:1.65; color:var(--foreground); max-width:100%; overflow-wrap:anywhere; }
  .outbound-ip-toggle { border:0; background:transparent; padding:1px 4px; border-radius:4px; font-size:10.5px; color:var(--primary); cursor:pointer; }
  .outbound-ip-toggle:hover { background:color-mix(in srgb,var(--primary) 10%,transparent); }
  .outbound-ip-toggle:focus-visible { outline:2px solid var(--ring); outline-offset:1px; }
  .outbound-ip-expanded { display:flex; flex-wrap:wrap; gap:4px; padding-top:2px; }
  .dns-history-section { margin-top:12px; }.dns-history-header { display:flex; align-items:center; justify-content:space-between; gap:8px; margin-bottom:6px; }.dns-history-title { font-size:12px; font-weight:500; color:var(--foreground); }.dns-history-list { display:flex; flex-direction:column; gap:6px; max-height:190px; overflow:auto; padding-right:2px; }.dns-history-row { padding:6px 8px; border-radius:6px; background:color-mix(in srgb,var(--muted) 45%,transparent); border:1px solid var(--border); }.dns-history-main { display:flex; flex-wrap:wrap; align-items:center; gap:6px; font-size:11.5px; }.dns-qname { font-weight:500; max-width:210px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }.dns-history-detail { margin-top:3px; font-size:11px; color:var(--muted-foreground); overflow-wrap:anywhere; }
  :global(.inspection-tabs) { flex-wrap:wrap; }
</style>
