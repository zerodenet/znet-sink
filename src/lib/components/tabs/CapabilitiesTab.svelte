<script lang="ts">
  import { RefreshCw } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { getAppErrorMessage, getGuiCapabilitiesSnapshot, getGuiZeroCapabilities, getGuiCoreHealth } from '$lib/services/core';
  import { configApplyHealthSummary, configApplyStageLabel, controlLinkBackoffLabel, controlLinkPhaseLabel, degradedReasonLabel, healthAgeLabel, outboundDeviceStateLabel, rollbackStatusLabel } from '$lib/services/kernel-health';
  import type { GuiCapabilitySnapshot } from '$lib/types/capability';
  import type { GuiCapabilityState, GuiZeroCapabilities, GuiCoreHealth } from '$lib/types/gui-api';

  let snapshot = $state<GuiCapabilitySnapshot | null>(null);
  let kernelCaps = $state<GuiZeroCapabilities | null>(null);
  let health = $state<GuiCoreHealth | null>(null);
  let healthError = $state<string | null>(null);
  let loading = $state(true);
  let loadError = $state<string | null>(null);
  let partialError = $state<string | null>(null);
  let refreshGeneration = 0;
  const contractRows = $derived(kernelCaps?.contracts
    ? [
        { label: '能力', range: kernelCaps.contracts.capabilities },
        { label: '控制 API', range: kernelCaps.contracts.controlApi },
        { label: '配置', range: kernelCaps.contracts.configSchema },
        { label: '错误码', range: kernelCaps.contracts.errorCodes },
      ]
    : []);

  async function refresh() {
    const generation = ++refreshGeneration;
    loading = true;
    const [capSnap, zeroCaps, coreHealth] = await Promise.allSettled([
      getGuiCapabilitiesSnapshot(),
      getGuiZeroCapabilities(),
      getGuiCoreHealth(),
    ]);
    if (generation !== refreshGeneration) return;

    snapshot = capSnap.status === 'fulfilled' ? capSnap.value : null;
    kernelCaps = zeroCaps.status === 'fulfilled' ? zeroCaps.value : null;
    health = coreHealth.status === 'fulfilled' ? coreHealth.value : null;
    healthError = coreHealth.status === 'rejected' ? getAppErrorMessage(coreHealth.reason, '设备状态查询失败') : null;
    const errors = [capSnap, zeroCaps]
      .filter((result): result is PromiseRejectedResult => result.status === 'rejected')
      .map((result) => getAppErrorMessage(result.reason, '能力查询失败'));
    loadError = errors.length === 2 ? errors.join('；') : null;
    partialError = errors.length === 1 ? `部分能力未能加载：${errors[0]}` : null;
    loading = false;
  }

  function statusColor(status: string): string {
    switch (status) {
      case 'supported': return 'bg-green-500';
      case 'partial': return 'bg-yellow-500';
      case 'experimental': return 'bg-orange-500';
      case 'unsupported': return 'bg-red-500';
      default: return 'bg-muted';
    }
  }

  function statusLabel(status: string): string {
    switch (status) {
      case 'supported': return '支持';
      case 'partial': return '部分';
      case 'experimental': return '实验';
      case 'unsupported': return '不支持';
      default: return status;
    }
  }

  function capabilityStateTitle(state: GuiCapabilityState): string {
    const detail = [statusLabel(state.level), ...state.notes].filter(Boolean);
    return detail.join(' · ');
  }

  $effect(() => {
    refresh();
  });
</script>

<div class="flex-1 w-full bg-card border border-card-border rounded-xl p-4 flex flex-col gap-4 animate-fade-in overflow-hidden">
  <div class="flex items-center justify-between flex-shrink-0">
    <h3 class="text-sm font-bold text-foreground">能力快照</h3>
    <Button
      variant="outline"
      onclick={refresh}
      disabled={loading}
      size="sm"
    >
      <RefreshCw class={loading ? 'animate-spin' : undefined} />
      {loading ? '刷新中...' : '刷新'}
    </Button>
  </div>

  {#if partialError}
    <div class="capability-warning" role="status">{partialError}</div>
  {/if}
  {#if loadError && (snapshot || kernelCaps)}
    <div class="capability-warning error" role="alert">刷新失败，当前仍显示上一批能力：{loadError}</div>
  {/if}

  {#if loading && !snapshot && !kernelCaps}
    <div class="flex-1 flex items-center justify-center text-xs text-muted-foreground">加载中...</div>
  {:else if loadError && !snapshot && !kernelCaps}
    <div class="flex-1 flex flex-col gap-2 items-center justify-center text-xs text-destructive" role="alert">
      <span>能力快照加载失败：{loadError}</span>
      <Button variant="outline" size="sm" onclick={refresh}>重试</Button>
    </div>
  {:else}
    <div class="flex-1 overflow-y-auto min-h-0 space-y-4">
      <!-- 内核协议能力矩阵 -->
      {#if kernelCaps && kernelCaps.protocols.length > 0}
        <div>
          <h4 class="text-xs font-medium text-foreground mb-2">协议能力矩阵</h4>
          <div class="overflow-x-auto">
            <table class="w-full text-[10px]" aria-label="协议能力矩阵">
              <thead>
                <tr class="text-muted-foreground border-b border-card-border">
                  <th class="text-left py-1.5 pr-3 whitespace-nowrap">协议</th>
                  <th class="text-center py-1.5 px-2 whitespace-nowrap">状态</th>
                  <th class="text-center py-1.5 px-2 whitespace-nowrap">已编译</th>
                  <th class="text-center py-1.5 px-2 whitespace-nowrap">入站TCP</th>
                  <th class="text-center py-1.5 px-2 whitespace-nowrap">入站UDP</th>
                  <th class="text-center py-1.5 px-2 whitespace-nowrap">出站TCP</th>
                  <th class="text-center py-1.5 px-2 whitespace-nowrap">出站UDP</th>
                  <th class="text-center py-1.5 px-2 whitespace-nowrap">MUX</th>
                  <th class="text-left py-1.5 pl-3 whitespace-nowrap">限制</th>
                </tr>
              </thead>
              <tbody>
                {#each kernelCaps.protocols as proto (proto.name)}
                  <tr class="border-b border-card-border/50">
                    <td class="py-1.5 pr-3 font-medium text-foreground whitespace-nowrap" title={proto.compatibilityBaseline ?? ''}>{proto.name}</td>
                    <td class="py-1.5 px-2 text-center whitespace-nowrap">
                      <span class="status-badge inline-flex items-center gap-1.5 whitespace-nowrap">
                        <span class="status-dot w-1.5 h-1.5 rounded-full shrink-0 {statusColor(proto.status)}"></span>
                        <span>{statusLabel(proto.status)}</span>
                      </span>
                    </td>
                    <td class="py-1.5 px-2 text-center whitespace-nowrap">{proto.compiled == null ? '未知' : proto.compiled ? '是' : '否'}</td>
                    <td class="py-1.5 px-2 text-center whitespace-nowrap" title={capabilityStateTitle(proto.inboundTcpState)}>{proto.inboundTcp ? '✓' : '—'}</td>
                    <td class="py-1.5 px-2 text-center whitespace-nowrap" title={capabilityStateTitle(proto.inboundUdpState)}>{proto.inboundUdp ? '✓' : '—'}</td>
                    <td class="py-1.5 px-2 text-center whitespace-nowrap" title={capabilityStateTitle(proto.outboundTcpState)}>{proto.outboundTcp ? '✓' : '—'}</td>
                    <td class="py-1.5 px-2 text-center whitespace-nowrap" title={capabilityStateTitle(proto.outboundUdpState)}>{proto.outboundUdp ? '✓' : '—'}</td>
                    <td class="py-1.5 px-2 text-center whitespace-nowrap" title={capabilityStateTitle(proto.muxState)}>{proto.mux ? '✓' : '—'}</td>
                    <td class="py-1.5 pl-3 text-muted-foreground min-w-[180px] [overflow-wrap:anywhere]">
                      {#if proto.limitations.length > 0}
                        {proto.limitations.join(', ')}
                      {:else}
                        —
                      {/if}
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </div>
      {/if}

      {#if health && (!health.healthy || health.forwardingReady === false || health.healthStatus === 'unknown' || (health.degradedReasons?.length ?? 0) > 0 || health.lastConfigApply || health.pendingCleanup || (health.isolatedComponents ?? 0) > 0 || (health.isolatedInbounds ?? 0) > 0)}
        <div>
          <h4 class="text-xs font-medium text-foreground mb-2">内核运行健康与配置应用</h4>
          <div class="grid grid-cols-2 sm:grid-cols-4 gap-2 text-[10px]">
            <div class="rounded-md border border-card-border px-2.5 py-1.5">
              <div class="text-muted-foreground">运行健康 / 转发</div>
              <div class="font-medium {health.forwardingReady === false ? 'text-destructive' : (!health.healthy || health.healthStatus === 'unknown') ? 'text-warning' : 'text-foreground'}">
                {health.healthStatus === 'unknown' ? '待确认' : health.healthy ? '健康' : '降级'} · {health.forwardingReady === true ? '转发就绪' : health.forwardingReady === false ? '转发受限' : '转发待确认'}
              </div>
            </div>
            {#if health.lastConfigApply}
              <div class="rounded-md border border-card-border px-2.5 py-1.5">
                <div class="text-muted-foreground">最近应用结果</div>
                <div class="font-medium {health.lastConfigApply.succeeded ? 'text-foreground' : 'text-destructive'}">
                  {health.lastConfigApply.succeeded ? '已生效' : `未成功 · ${rollbackStatusLabel(health.lastConfigApply.rollbackStatus)}`}
                </div>
              </div>
              <div class="rounded-md border border-card-border px-2.5 py-1.5">
                <div class="text-muted-foreground">阶段 / 可重试</div>
                <div class="font-medium text-foreground">
                  {configApplyStageLabel(health.lastConfigApply.stage)} · {health.lastConfigApply.retryable ? '可重试' : '暂不可重试'}
                </div>
              </div>
            {/if}
            {#if (health.isolatedComponents ?? 0) > 0 || (health.isolatedInbounds ?? 0) > 0}
              <div class="rounded-md border border-card-border px-2.5 py-1.5">
                <div class="text-muted-foreground">已隔离组件 / 入站</div>
                <div class="font-mono text-warning">{health.isolatedComponents ?? 0} / {health.isolatedInbounds ?? 0}</div>
              </div>
            {/if}
            {#if health.pendingCleanup}
              <div class="rounded-md border border-card-border px-2.5 py-1.5">
                <div class="text-muted-foreground">资源清理</div>
                <div class="font-medium text-warning">旧资源清理中</div>
              </div>
            {/if}
            {#if health.degradedReasons?.length}
              <div class="col-span-full rounded-md border border-card-border bg-muted/20 px-2.5 py-1.5 text-foreground">
                降级原因：{health.degradedReasons.map(degradedReasonLabel).join('；')}
              </div>
            {/if}
            {#if health.lastConfigApply && !health.lastConfigApply.succeeded && health.lastConfigApply.error}
              <div class="col-span-full rounded-md border border-destructive/30 bg-destructive/5 px-2.5 py-1.5 text-destructive">
                {configApplyHealthSummary(health.lastConfigApply)}：{health.lastConfigApply.error}
              </div>
            {/if}
          </div>
        </div>
      {/if}

      {#if health?.controlLink && health.controlLink.phase !== 'disabled'}
        {@const link = health.controlLink}
        <div>
          <h4 class="text-xs font-medium text-foreground mb-2">远控连接状态</h4>
          <div class="grid grid-cols-2 sm:grid-cols-4 gap-2 text-[10px]">
            <div class="rounded-md border border-card-border px-2.5 py-1.5">
              <div class="text-muted-foreground">阶段</div>
              <div class="font-medium text-foreground">{controlLinkPhaseLabel(link.phase)}</div>
            </div>
            {#if link.connectedUrl}
              <div class="rounded-md border border-card-border px-2.5 py-1.5">
                <div class="text-muted-foreground">远控地址</div>
                <div class="font-mono text-foreground truncate" title={link.connectedUrl}>{link.connectedUrl}</div>
              </div>
            {/if}
            {#if link.activeSubscription}
              <div class="rounded-md border border-card-border px-2.5 py-1.5">
                <div class="text-muted-foreground">活动订阅</div>
                <div class="font-mono text-foreground truncate" title={link.activeSubscription}>{link.activeSubscription}</div>
              </div>
            {/if}
            <div class="rounded-md border border-card-border px-2.5 py-1.5">
              <div class="text-muted-foreground">连续失败 / 退避</div>
              <div class="font-mono text-foreground">{link.consecutiveFailures}{link.nextBackoffMs !== undefined ? ` · ${controlLinkBackoffLabel(link.nextBackoffMs)}` : ''}</div>
            </div>
            {#if link.lastError}
              <div class="col-span-full rounded-md border border-destructive/30 bg-destructive/5 px-2.5 py-1.5 text-destructive">
                {link.lastError}
              </div>
            {/if}
          </div>
        </div>
      {/if}

      {#if health?.outboundDevices?.length}
        <div>
          <h4 class="text-xs font-medium text-foreground mb-2">隧道设备状态</h4>
          <p class="text-[10px] text-muted-foreground mb-2">握手和认证数据记录用于排查隧道状态；应用是否可访问仍需实际验证。</p>
          <div class="overflow-x-auto">
            <table class="w-full text-[10px]" aria-label="隧道设备状态">
              <thead>
                <tr class="text-muted-foreground border-b border-card-border">
                  <th class="text-left py-1.5 pr-3 whitespace-nowrap">出站 / Peer</th>
                  <th class="text-left py-1.5 px-2 whitespace-nowrap">状态</th>
                  <th class="text-left py-1.5 px-2 whitespace-nowrap">最近握手</th>
                  <th class="text-left py-1.5 px-2 whitespace-nowrap">最近认证数据</th>
                </tr>
              </thead>
              <tbody>
                {#each health.outboundDevices as device, index (index)}
                  <tr class="border-b border-card-border/50">
                    <td class="py-1.5 pr-3 whitespace-nowrap">{device.tag} / {device.peerIndex + 1}</td>
                    <td class="py-1.5 px-2">
                      {outboundDeviceStateLabel(device)}
                      {#if device.endpointResolutionFailed}<span class="text-destructive">；最近端点解析失败</span>{/if}
                    </td>
                    <td class="py-1.5 px-2 whitespace-nowrap">{healthAgeLabel(device.lastHandshakeAgeMs)}</td>
                    <td class="py-1.5 px-2 whitespace-nowrap">{healthAgeLabel(device.lastAuthenticatedPacketAgeMs)}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        </div>
      {:else if healthError}
        <div class="capability-warning" role="status">隧道设备状态暂不可用：{healthError}</div>
      {/if}

      {#if kernelCaps?.contracts}
        <div>
          <h4 class="text-xs font-medium text-foreground mb-2">稳定契约</h4>
          <div class="grid grid-cols-2 sm:grid-cols-4 gap-2">
            {#each contractRows as contract (contract.label)}
              <div class="bg-muted/30 border border-card-border rounded-lg p-2">
                <div class="text-[10px] text-muted-foreground">{contract.label}</div>
                <div class="text-xs font-mono text-foreground">v{contract.range.current} <span class="text-[10.5px] text-muted-foreground">最低 v{contract.range.minimumSupported}</span></div>
              </div>
            {/each}
          </div>
        </div>
      {:else if kernelCaps?.available}
        <div class="capability-warning" role="status">当前内核未发布稳定契约版本，客户端会使用保守的旧版兼容路径。</div>
      {/if}

      {#if kernelCaps && kernelCaps.globalLimitations.length > 0}
        <div>
          <h4 class="text-xs font-medium text-foreground mb-2">全局限制</h4>
          <div class="flex flex-wrap gap-1.5">
            {#each kernelCaps.globalLimitations as limitation (limitation)}
              <span class="px-2 py-0.5 rounded-md bg-yellow-500/10 text-[10px] text-yellow-700 dark:text-yellow-300 font-mono">{limitation}</span>
            {/each}
          </div>
        </div>
      {/if}

      {#if kernelCaps && kernelCaps.errorCodes.length > 0}
        <details class="bg-muted/20 border border-card-border rounded-lg p-2">
          <summary class="text-xs font-medium text-foreground cursor-pointer">稳定错误码目录（{kernelCaps.errorCodes.length}）</summary>
          <div class="flex flex-wrap gap-1.5 mt-2">
            {#each kernelCaps.errorCodes as code (code)}
              <span class="px-2 py-0.5 rounded-md bg-muted/50 text-[10px] text-foreground font-mono">{code}</span>
            {/each}
          </div>
        </details>
      {/if}

      <!-- 内核构建特性 -->
      {#if kernelCaps && kernelCaps.buildFeatures.length > 0}
        <div>
          <h4 class="text-xs font-medium text-foreground mb-2">内核构建特性</h4>
          <div class="flex flex-wrap gap-1.5">
            {#each kernelCaps.buildFeatures as feat (feat)}
              <span class="px-2 py-0.5 rounded-md bg-muted/50 text-[10px] text-foreground font-mono">{feat}</span>
            {/each}
          </div>
        </div>
      {/if}

      {#if snapshot}
        <!-- 管理能力 -->
        {#if snapshot.management.length > 0}
          <div>
            <h4 class="text-xs font-medium text-foreground mb-2">管理能力</h4>
            <div class="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 gap-2">
              {#each snapshot.management as item (item.key)}
                <div class="bg-muted/30 border border-card-border rounded-lg p-2 flex flex-col gap-1">
                  <div class="flex items-center justify-between">
                    <span class="text-[11px] font-medium text-foreground">{item.key}</span>
                    <div class="w-1.5 h-1.5 rounded-full shrink-0 {item.enabled ? 'bg-green-500' : 'bg-muted'}"></div>
                  </div>
                </div>
              {/each}
            </div>
          </div>
        {/if}

        <!-- 代理特性 -->
        {#if snapshot.proxyFeatures.length > 0}
          <div>
            <h4 class="text-xs font-medium text-foreground mb-2">代理特性</h4>
            <div class="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 gap-2">
              {#each snapshot.proxyFeatures as item (item.key)}
                <div class="bg-muted/30 border border-card-border rounded-lg p-2 flex flex-col gap-1">
                  <div class="flex items-center justify-between">
                    <span class="text-[11px] font-medium text-foreground">{item.key}</span>
                    <div class="w-1.5 h-1.5 rounded-full shrink-0 {item.enabled ? 'bg-green-500' : 'bg-yellow-500'}"></div>
                  </div>
                  {#if item.reason}
                    <span class="text-[10.5px] text-muted-foreground">{item.reason}</span>
                  {/if}
                </div>
              {/each}
            </div>
          </div>
        {/if}

        {#if snapshot.activeProxyConfigId}
          <div class="text-[10px] text-muted-foreground">
            活跃配置: <span class="font-mono">{snapshot.activeProxyConfigId}</span>
          </div>
        {/if}
      {/if}

      {#if !snapshot && !kernelCaps}
        <div class="flex-1 flex items-center justify-center text-xs text-muted-foreground">暂无可用能力</div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .capability-warning {
    padding: 7px 9px;
    border: 1px solid color-mix(in srgb, var(--warning) 22%, var(--border));
    border-radius: 7px;
    background: color-mix(in srgb, var(--warning) 7%, transparent);
    color: var(--warning);
    font-size: 10.5px;
  }

  .capability-warning.error {
    border-color: color-mix(in srgb, var(--destructive) 22%, var(--border));
    background: color-mix(in srgb, var(--destructive) 7%, transparent);
    color: var(--destructive);
  }
</style>
