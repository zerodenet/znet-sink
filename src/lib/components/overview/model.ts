import type {
  ConnectionStatus,
  CoreHealthStatus,
  CoreOverview,
  GuiDeviceLoadSnapshot,
  GuiOutboundDeviceHealth,
  GuiPassiveRelayHealthEvent,
  PolicyGroup,
  PolicyOutbound,
  ProxyModeStatus,
  SelfTestSnapshot,
} from '$lib/types/gui-api';
import type { GuiManagedTunStatus } from '$lib/types/tun';
import {
  configApplyStageLabel,
  degradedReasonLabel,
  effectiveForwardingReady,
  healthProbeErrorSummary,
  resolveHealthStatus,
  rollbackStatusLabel,
} from '$lib/services/kernel-health';

export type Destination = 'core' | 'tun' | 'dns' | 'network' | 'logs' | 'nodes' | 'profiles' | 'connections' | 'endpoints';
export interface Finding { title: string; detail: string; target: Destination; severity: 'error' | 'warning' }
export interface OverviewInput {
  now: number;
  connection: ConnectionStatus | null;
  connectionAt: number;
  connectionError: string | null;
  core: CoreOverview | null;
  tun: GuiManagedTunStatus | null;
  tunError: string | null;
  selfTest: SelfTestSnapshot | null;
  selfTestAt: number;
  mode: ProxyModeStatus | null;
  groups: PolicyGroup[];
  groupsAt?: number;
  groupsError?: string | null;
  deviceLoad?: GuiDeviceLoadSnapshot | null;
  deviceLoadAt?: number;
  passiveRelayAlerts?: GuiPassiveRelayHealthEvent[];
}
export function ageLabel(at: number, now: number): string {
  if (!at) return '尚未取得';
  const seconds = Math.max(0, Math.floor((now - at) / 1000));
  if (seconds < 5) return '刚刚更新';
  if (seconds < 60) return `${seconds} 秒前`;
  const minutes = Math.floor(seconds / 60);
  if (minutes < 60) return `${minutes} 分钟前`;
  const hours = Math.floor(minutes / 60);
  if (hours < 24) return `${hours} 小时前`;
  return `${Math.floor(hours / 24)} 天前`;
}
export function formatUptime(elapsedMs: number): string {
  if (!Number.isFinite(elapsedMs)) return '—';
  const total = Math.max(0, Math.floor(elapsedMs / 1000));
  const days = Math.floor(total / 86400);
  const hours = Math.floor(total / 3600) % 24;
  const minutes = Math.floor(total / 60) % 60;
  const seconds = total % 60;
  return [days ? `${days} 天` : '', days || hours ? `${hours} 小时` : '', total >= 60 ? `${minutes} 分` : '', `${seconds} 秒`].filter(Boolean).join(' ');
}

export function formatTunLifecyclePhase(phase: string | null | undefined): string | null {
  if (!phase) return null;
  switch (phase.toLowerCase()) {
    case 'starting': return '启动中';
    case 'running': return '运行中';
    case 'stopping': return '停止中';
    case 'stopped': return '已停止';
    default: return phase;
  }
}

export function passiveRelayStateLabel(state: string): string {
  switch (state.toLowerCase()) {
    case 'quarantined': return '已隔离';
    case 'half_open': return '半开试探';
    case 'healthy': return '正常';
    default: return state;
  }
}

export function formatBinaryBytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes) || bytes < 0) return '—';
  const mib = bytes / (1024 * 1024);
  if (mib >= 1024) return `${(mib / 1024).toFixed(mib >= 1024 * 10 ? 1 : 2)} GiB`;
  if (mib >= 1) return `${mib.toFixed(mib >= 100 ? 0 : 1)} MiB`;
  const kib = bytes / 1024;
  return kib >= 1 ? `${kib.toFixed(0)} KiB` : `${Math.round(bytes)} B`;
}

function presentHostLoad(
  load: GuiDeviceLoadSnapshot | null | undefined,
  ready: boolean,
  at: number | undefined,
  now: number,
) {
  if (!ready || !load) return null;
  if (at != null && at > 0 && now - at > 20_000) return null;
  const cpuLabel = load.cpuPercent != null && Number.isFinite(load.cpuPercent)
    ? `${load.cpuPercent < 0.1 ? '<0.1' : load.cpuPercent.toFixed(load.cpuPercent >= 10 ? 0 : 1)}%`
    : null;
  const memoryPct = load.memory && load.memory.totalBytes > 0
    ? Math.min(100, Math.max(0, Math.round((load.memory.usedBytes / load.memory.totalBytes) * 100)))
    : null;
  const memoryLabel = load.memory
    ? `${formatBinaryBytes(load.memory.usedBytes)} / ${formatBinaryBytes(load.memory.totalBytes)}${memoryPct != null ? ` (${memoryPct}%)` : ''}`
    : null;
  const processRssLabel = load.process?.rssBytes != null ? formatBinaryBytes(load.process.rssBytes) : null;
  const parts = [
    cpuLabel ? `CPU ${cpuLabel}` : null,
    memoryPct != null ? `内存 ${memoryPct}%` : null,
    !cpuLabel && memoryPct == null && processRssLabel ? `内核 ${processRssLabel}` : null,
  ].filter((part): part is string => part !== null);
  return {
    cpuLabel: cpuLabel ?? '—',
    memoryLabel: memoryLabel ?? '—',
    memoryPct,
    processRssLabel: processRssLabel ?? '—',
    summary: parts.join(' · ') || '负载已采样',
    snapshot: load,
  };
}

function formatDeviceAge(ageMs: number | null | undefined): string {
  if (ageMs == null || !Number.isFinite(ageMs) || ageMs < 0) return '暂无记录';
  if (ageMs < 1_000) return '不足 1 秒前';
  if (ageMs < 60_000) return `${Math.floor(ageMs / 1_000)} 秒前`;
  return `${Math.floor(ageMs / 60_000)} 分钟前`;
}

function outboundDeviceReason(device: GuiOutboundDeviceHealth): string {
  if (device.endpointResolutionFailed) return '端点地址解析失败';
  const details: string[] = [];
  if (device.lastHandshakeAgeMs != null) {
    details.push(`最近握手 ${formatDeviceAge(device.lastHandshakeAgeMs)}`);
  }
  if (device.lastAuthenticatedPacketAgeMs != null) {
    details.push(`认证包 ${formatDeviceAge(device.lastAuthenticatedPacketAgeMs)}`);
  }
  return details.length ? `连接退化（${details.join('，')}）` : '连接退化';
}

function summarizeDegradedOutboundDevices(devices: GuiOutboundDeviceHealth[]): string {
  const byTag = new Map<string, GuiOutboundDeviceHealth[]>();
  for (const device of devices) {
    const group = byTag.get(device.tag);
    if (group) group.push(device);
    else byTag.set(device.tag, [device]);
  }
  const parts: string[] = [];
  for (const [tag, group] of byTag.entries()) {
    const sorted = [...group].sort((a, b) => a.peerIndex - b.peerIndex);
    if (sorted.length === 1) {
      const dev = sorted[0];
      parts.push(`${tag} peer ${dev.peerIndex} ${outboundDeviceReason(dev)}`);
    } else {
      const allDegraded = sorted.every((d) => !d.endpointResolutionFailed);
      const header = allDegraded
        ? `${tag} 有 ${sorted.length} 个 peer 连接退化`
        : `${tag} 有 ${sorted.length} 个 peer 异常`;
      const peerDetails = sorted.map((dev) => {
        if (allDegraded) {
          const details: string[] = [];
          if (dev.lastHandshakeAgeMs != null) {
            details.push(`最近握手 ${formatDeviceAge(dev.lastHandshakeAgeMs)}`);
          }
          if (dev.lastAuthenticatedPacketAgeMs != null) {
            details.push(`认证包 ${formatDeviceAge(dev.lastAuthenticatedPacketAgeMs)}`);
          }
          return details.length
            ? `peer ${dev.peerIndex}（${details.join('，')}）`
            : `peer ${dev.peerIndex}`;
        }
        return `peer ${dev.peerIndex} ${outboundDeviceReason(dev)}`;
      });
      parts.push(`${header}：${peerDetails.join('、')}`);
    }
  }
  return parts.join('；');
}
function effectiveFailureKind(outbound: PolicyOutbound | undefined): import('$lib/types/gui-api').ProbeFailureKind | undefined {
  if (!outbound || outbound.alive !== false) return undefined;
  if (outbound.failureKind) return outbound.failureKind;
  const msg = (outbound.lastError ?? '').toLowerCase();
  if (msg.includes('component was stopped') || msg.includes('no physical egress') || msg.includes('本地组件恢复中') || msg.includes('本地恢复中')) {
    return 'local_recovering';
  }
  if (msg.includes('notsubmitted') || msg.includes('not_submitted') || msg.includes('未提交')) {
    return 'not_submitted';
  }
  if (msg.includes('cancelled') || msg.includes('canceled') || msg.includes('已取消')) {
    return 'cancelled';
  }
  return 'remote_unreachable';
}

function isRemoteProbeFailure(outbound: PolicyOutbound | undefined): boolean {
  const kind = effectiveFailureKind(outbound);
  return kind === 'remote_unreachable' || kind === 'unknown';
}

function failureLabel(kind: import('$lib/types/gui-api').ProbeFailureKind | undefined): string {
  if (kind === 'local_recovering') return '本地恢复中';
  if (kind === 'not_submitted') return '未提交';
  if (kind === 'cancelled') return '已取消';
  return '探测失败';
}

export function policyProbeLabel(outbound: PolicyOutbound, now: number, ready: boolean): string {
  const fresh = ready && outbound.lastCheckedUnixMs != null && now - outbound.lastCheckedUnixMs <= 300_000;
  if (!fresh) return '待探测';
  if (outbound.alive === false) return failureLabel(effectiveFailureKind(outbound));
  return outbound.alive === true && outbound.delayMs != null ? `${outbound.delayMs} ms` : '结果未知';
}


interface PolicyGroupIndex {
  byName: Map<string, PolicyGroup>;
  outboundsByGroup: Map<string, Map<string, PolicyOutbound>>;
}

function indexPolicyGroups(groups: PolicyGroup[]): PolicyGroupIndex {
  const byName = new Map<string, PolicyGroup>();
  const outboundsByGroup = new Map<string, Map<string, PolicyOutbound>>();
  for (const group of groups) {
    if (!byName.has(group.name)) byName.set(group.name, group);
    let memberMap = outboundsByGroup.get(group.name);
    if (!memberMap) {
      memberMap = new Map<string, PolicyOutbound>();
      outboundsByGroup.set(group.name, memberMap);
    }
    for (const member of group.outbounds) {
      if (!memberMap.has(member.tag)) memberMap.set(member.tag, member);
    }
  }
  return { byName, outboundsByGroup };
}

/** Reuse observations of the same leaf, never a policy's aggregate latency. */
function latestLeafProbes(groups: PolicyGroup[], groupIndex?: PolicyGroupIndex): Map<string, PolicyOutbound> {
  const policyTags = groupIndex ? groupIndex.byName : new Set(groups.map((group) => group.name));
  const probes = new Map<string, PolicyOutbound>();
  for (const group of groups) for (const member of group.outbounds) {
    const checked = member.lastCheckedUnixMs;
    if (policyTags.has(member.tag) || checked == null || !Number.isFinite(checked) || checked <= 0) continue;
    const previous = probes.get(member.tag);
    if (!previous || checked > previous.lastCheckedUnixMs!
      || checked === previous.lastCheckedUnixMs && member.alive === false && previous.alive !== false) {
      // Keep the entire newest observation together: an old successful latency
      // must not survive a later failure or an unknown result.
      probes.set(member.tag, member);
    }
  }
  return probes;
}

// Follow only confirmed single selections. A relay/load-balancer cannot be
// represented by one member's latency, and a cycle must not invent an exit.
export function selectedPolicyPath(
  group: PolicyGroup,
  groups: PolicyGroup[],
  probes = latestLeafProbes(groups),
  groupIndex?: PolicyGroupIndex,
  initialTag?: string,
): { path: string[]; probe?: PolicyOutbound } {
  const path: string[] = [];
  const seen = new Set<string>();
  let current = group;
  let nextTag = initialTag !== undefined ? initialTag : group.selected;
  while (!seen.has(current.name)) {
    seen.add(current.name);
    if (current.kind && !['selector', 'urltest', 'url_test'].includes(current.kind.toLowerCase())) return { path };
    if (!nextTag) return { path };
    path.push(nextTag);
    const member = groupIndex
      ? groupIndex.outboundsByGroup.get(current.name)?.get(nextTag)
      : current.outbounds.find((outbound) => outbound.tag === nextTag);
    if (!member) return { path };
    const child = groupIndex
      ? groupIndex.byName.get(member.tag)
      : groups.find((candidate) => candidate.name === member.tag);
    if (!child) return { path, probe: probes.get(member.tag) ?? member };
    if (!['selector', 'urltest', 'url_test'].includes(child.kind?.toLowerCase() ?? '')) return { path };
    current = child;
    nextTag = child.selected;
  }
  return { path };
}

export function buildOverview(input: OverviewInput) {
  const { connection: c, tun, now } = input;
  const proxyEnabled = c?.systemProxyActualEnabled ?? c?.systemProxyEnabled;
  const stale = !input.connectionAt || now - input.connectionAt > 15_000 || !!input.connectionError;
  const running = c?.processState === 'running';
  const ready = !stale && c?.coreAvailable === true;
  const groupsReady = ready && !input.groupsError && (input.groupsAt === undefined || (input.groupsAt > 0 && now - input.groupsAt <= 15_000));
  const groupsPending = ready && !groupsReady && !input.groupsError && input.groups.length > 0;
  const egress = presentEgress(tun);
  const findings: Finding[] = [];
  const add = (title: string, detail: string, target: Destination, severity: Finding['severity'] = 'warning') => {
    if (!findings.some((f) => f.detail === detail)) findings.push({ title, detail, target, severity });
  };
  if (input.connectionError) add('运行状态更新失败', input.connectionError, 'logs');
  else if (stale) add('运行状态尚未确认', '等待新的状态响应，保留的信息不能证明当前网络可用。', 'core');
  if (c?.processState === 'failed') add('内核进程异常退出', c.processExitReason || c.message || '查看退出原因和内核日志。', 'logs', 'error');
  else if (running && !c?.coreAvailable) {
    const probe = healthProbeErrorSummary(c?.healthProbeErrorCode, c?.healthProbeError);
    add(probe.title, probe.detail, 'logs', 'error');
  }
  if (!stale && proxyEnabled && c?.systemProxyEnabled === false) add('系统代理仍在开启', '此代理未由本应用接管，仍可能改变出口 IP。点击“处理系统代理”可接管或清除。', 'network');
  if (!stale && !c?.coreAvailable && c?.systemProxyEnabled) add('系统代理已开启但内核未就绪', '代理请求可能无法转发；请启动内核或在代理设置中关闭系统代理。', 'network', 'error');
  if (input.tunError) add('TUN 状态无法确认', input.tunError, 'tun');
  else if (tun?.enabled && !tun.healthy) add('TUN 已开启但不健康', tun.lastError || '检查路由、权限和实际出口。', 'tun', 'error');
  else if (tun && !tun.enabled && tun.lastError) add('TUN 停止后仍有错误', tun.lastError, 'tun', 'error');
  else if (ready && tun?.desiredEnabled && !tun.enabled) add('TUN 已停止', '已保存开启设置，当前未接管流量。可重新开启或取消自动恢复。', 'tun', 'error');
  if (ready && tun?.enabled && !input.tunError) {
    if (egress.issue && tun.healthy) add(egress.issue.title, egress.issue.detail, 'tun');
  }
  const tunReconciling = ready
    && !input.tunError
    && tun?.enabled === true
    && tun.reconciledNetworkGeneration != null
    && tun.networkGeneration > 0
    && tun.reconciledNetworkGeneration < tun.networkGeneration;
  if (tunReconciling && tun?.healthy) {
    add(
      'TUN 网络代次正在收敛',
      `当前网络代次 ${tun.networkGeneration}，已收敛至 ${tun.reconciledNetworkGeneration}，正在等待出口与路由同步。`,
      'tun',
      'warning',
    );
  }
  if (ready && !input.tunError && tun?.hostDns?.state === 'error') add(tun.enabled ? '系统 DNS 尚未接管' : '系统 DNS 恢复未完成', tun.hostDns.error || '查看 DNS 设置和接管错误。', 'dns', 'error');
  const outboundDevices = ready ? (input.core?.outboundDevices ?? []) : [];
  const degradedDevices = outboundDevices.filter(
    (device) => device.state === 'degraded' || device.endpointResolutionFailed,
  );
  if (degradedDevices.length) {
    add(
      '出站设备健康异常',
      summarizeDegradedOutboundDevices(degradedDevices),
      'endpoints',
      'warning',
    );
  }
  const passiveRelayAlerts = ready
    ? (input.passiveRelayAlerts ?? []).filter(
        (alert) => alert.state === 'quarantined' || alert.state === 'half_open',
      )
    : [];
  if (passiveRelayAlerts.length) {
    add(
      '节点触发被动隔离',
      passiveRelayAlerts
        .map((alert) => `${alert.policyTag} → ${alert.memberTag}（${passiveRelayStateLabel(alert.state)}）`)
        .join('；'),
      'nodes',
      'warning',
    );
  }
  // Preserve kernel health/isolation/apply diagnostics whenever the snapshot
  // is fresh and either control IPC responded OR a health payload is present.
  // Never drop degraded diagnostics just because `healthy === false`.
  const hasCoreDiagnostics = !stale && (
    ready
    || (!!input.core && (
      input.core.isolatedComponents != null
      || input.core.isolatedInbounds != null
      || input.core.pendingCleanup === true
      || input.core.lastConfigApply != null
      || (input.core.degradedReasons?.length ?? 0) > 0
      || input.core.forwardingReady !== undefined
      || input.core.healthy !== undefined
      || input.core.healthStatus !== undefined
    ))
  );
  const healthStatus: CoreHealthStatus = ready
    ? resolveHealthStatus(input.core, c)
    : hasCoreDiagnostics
      ? resolveHealthStatus(input.core, c)
      : 'unknown';
  const forwardingReady = hasCoreDiagnostics
    ? effectiveForwardingReady(input.core, c)
    : undefined;
  const degradedReasons = hasCoreDiagnostics ? (input.core?.degradedReasons ?? []) : [];
  const isolatedComponents = hasCoreDiagnostics ? (input.core?.isolatedComponents ?? 0) : 0;
  const isolatedInbounds = hasCoreDiagnostics ? (input.core?.isolatedInbounds ?? 0) : 0;
  const pendingCleanup = hasCoreDiagnostics && input.core?.pendingCleanup === true;
  const lastConfigApply = hasCoreDiagnostics ? input.core?.lastConfigApply : undefined;
  const probeSource = hasCoreDiagnostics ? input.core?.probeSource : undefined;
  const coreInstanceId = hasCoreDiagnostics ? (input.core?.coreInstanceId ?? c?.coreInstanceId) : undefined;
  const configGeneration = hasCoreDiagnostics ? (input.core?.configGeneration ?? c?.configGeneration) : undefined;
  const kernelDegraded = hasCoreDiagnostics && (
    healthStatus === 'degraded'
    || forwardingReady === false
    || isolatedComponents > 0
    || isolatedInbounds > 0
    || pendingCleanup
    || degradedReasons.length > 0
  );
  if (ready && forwardingReady === false) {
    const reasonSummary = degradedReasons.length
      ? `（${degradedReasons.map(degradedReasonLabel).join('；')}）`
      : '';
    if (c?.systemProxyEnabled) {
      add(
        '系统代理已开启，但内核转发未就绪',
        `控制接口仍可操作，但当前转发能力受限${reasonSummary}；请查看诊断详情或重新应用有效配置。`,
        'logs',
        'error',
      );
    } else {
      add(
        '内核转发能力未就绪',
        `控制接口可通信，仍可管理 TUN 与配置${reasonSummary}；请检查降级原因或重新应用配置。`,
        'logs',
        'error',
      );
    }
  }
  if (pendingCleanup) {
    add(
      '内核正在清理旧资源',
      '旧组件或入站资源尚未完成释放，清理完成前请稍候再变更配置。',
      'logs',
      'warning',
    );
  }
  if (isolatedComponents > 0 || isolatedInbounds > 0) {
    const parts = [
      isolatedComponents > 0 ? `${isolatedComponents} 个组件` : '',
      isolatedInbounds > 0 ? `${isolatedInbounds} 个入站` : '',
    ].filter(Boolean);
    add(
      '部分内核组件已隔离',
      `内核已隔离 ${parts.join('、')}，${forwardingReady === false ? '当前转发能力受限' : '其余流量不受影响'}；可查看日志或重新应用配置恢复。`,
      'logs',
      forwardingReady === false ? 'error' : 'warning',
    );
  }
  if (lastConfigApply && !lastConfigApply.succeeded) {
    const stageText = configApplyStageLabel(lastConfigApply.stage);
    const rollback = lastConfigApply.rollbackStatus;
    const retryText = lastConfigApply.retryable ? '可安全重试' : '请等待清理完成后再重试';
    if (rollback === 'restored') {
      add(
        '新配置未能应用，已恢复原配置',
        `阶段：${stageText} · 已确认恢复原运行配置，${lastConfigApply.retryable ? '可修改后安全重新提交' : '请等待清理完成后再重试'}。`,
        'profiles',
        lastConfigApply.retryable && forwardingReady !== false ? 'warning' : 'error',
      );
    } else if (rollback === 'not_needed') {
      add(
        '新配置未生效，原运行状态未受影响',
        `阶段：${stageText} · 原运行配置保持不变，${lastConfigApply.retryable ? '可修改后安全重新提交' : '请等待清理完成后再重试'}。`,
        'profiles',
        lastConfigApply.retryable && forwardingReady !== false ? 'warning' : 'error',
      );
    } else if (rollback === 'failed') {
      add(
        '配置应用与回滚均未成功',
        `阶段：${stageText} · 回滚失败，不建议重复提交配置；请查看日志或重启内核恢复。`,
        'logs',
        'error',
      );
    } else if (rollback === 'unconfirmed') {
      add(
        '配置应用失败，恢复结果待确认',
        `阶段：${stageText} · 回滚结果尚无法确认，暂不建议重复提交；请重新检查运行状态或重启内核。`,
        'logs',
        'error',
      );
    } else {
      add(
        '最近一次配置应用未成功',
        `阶段：${stageText} · ${rollbackStatusLabel(rollback)} · ${retryText}。`,
        'profiles',
        lastConfigApply.retryable ? 'warning' : 'error',
      );
    }
  }
  if (
    ready
    && healthStatus === 'degraded'
    && forwardingReady !== false
    && !pendingCleanup
    && isolatedComponents === 0
    && isolatedInbounds === 0
    && !(lastConfigApply && !lastConfigApply.succeeded)
  ) {
    const reasonSummary = degradedReasons.length
      ? degradedReasons.map(degradedReasonLabel).join('；')
      : '旧版内核未上报详细降级原因，控制接口仍可管理，请查看日志确认状态。';
    add('内核局部运行降级', reasonSummary, 'logs', 'warning');
  } else if (ready && healthStatus === 'unknown') {
    add(
      '内核健康状态待确认',
      probeSource === 'ping_fallback'
        ? '控制接口可通信，但旧版内核不支持健康详情查询，转发与组件健康待确认。'
        : '控制接口可通信，但内核未上报完整健康状态。',
      'logs',
      'warning',
    );
  }
  // Self-test is a separate observation: only fresh failures affect the header.
  if (input.selfTestAt && now - input.selfTestAt <= 60_000) {
    for (const detail of input.selfTest?.blockingIssues ?? []) add('就绪检查未通过', detail, input.selfTest?.activeProxyConfigId ? 'logs' : 'profiles', 'error');
    for (const check of input.selfTest?.checks ?? []) {
      if (check.key === 'systemProxy' && check.status === 'warn' && !c?.systemProxyEnabled
        && ready && !input.tunError && tun?.enabled && tun.healthy && tun.autoRoute
        && check.message === 'system proxy is disabled; call gui_connect during self-test') continue;
      if (check.status === 'warn') add('就绪检查提醒', check.message || check.key, check.key === 'internetSharing' ? 'network' : check.key === 'hostDns' ? 'dns' : 'logs');
    }
  }
  // A paused background poll makes the last policy snapshot old without
  // proving a fault. Keep old selections unconfirmed, but only surface an
  // actionable warning when the policy read itself failed.
  if (ready && input.groupsError) add('策略状态更新失败', input.groupsError, 'nodes');
  const groupIndex = indexPolicyGroups(input.groups);
  const probes = latestLeafProbes(input.groups, groupIndex);
  const groups = input.groups.map((g) => {
    const resolved = selectedPolicyPath(g, input.groups, probes, groupIndex);
    const selected = resolved.probe;
    const fresh = groupsReady && selected?.lastCheckedUnixMs != null && now - selected.lastCheckedUnixMs <= 5 * 60_000;
    const failureKind = fresh ? effectiveFailureKind(selected) : undefined;
    const remoteFailed = fresh && isRemoteProbeFailure(selected);
    const health = !fresh
      ? '未取得近期探测'
      : selected?.alive === false
        ? (failureKind === 'local_recovering'
          ? '本地恢复中'
          : failureKind === 'not_submitted'
            ? '测速未提交'
            : failureKind === 'cancelled'
              ? '测速已取消'
              : '最近探测失败')
        : selected?.alive === true
          ? '最近探测成功'
          : '探测结果未知';
    let cachedOptions: { value: string; label: string }[] | null = null;
    return {
      name: g.name, kind: g.kind ?? '策略组', selected: groupsReady ? g.selected ?? '等待选择' : '待内核确认',
      health,
      delay: fresh && selected?.alive === true && selected.delayMs != null ? `${selected.delayMs} ms` : '—',
      failed: remoteFailed,
      selectionLabel: groupsReady ? resolved.path.join(' → ') || '等待选择' : '待内核确认',
      selectedTag: groupsReady ? g.selected ?? '' : '',
      switchable: g.kind?.toLowerCase() === 'selector',
      // Lazily materialize full member option labels on demand (only when the
      // policy selector dialog opens) instead of walking thousands of members
      // on every overview recomputation.
      get options(): { value: string; label: string }[] {
        if (cachedOptions === null) {
          cachedOptions = g.outbounds.map((outbound) => {
            const optionResolved = selectedPolicyPath(g, input.groups, probes, groupIndex, outbound.tag);
            return {
              value: outbound.tag,
              label: `${optionResolved.path.join(' → ') || outbound.tag} · ${optionResolved.probe ? policyProbeLabel(optionResolved.probe, now, groupsReady) : '待探测'}`,
            };
          });
        }
        return cachedOptions;
      },
    };
  }).sort((a, b) => Number(b.failed) - Number(a.failed));
  const globalTarget = input.mode?.globalOutbound;
  const globalGroup = groups.find(group => group.name === globalTarget);
  const globalSelection = !ready ? '待内核确认' : !globalTarget ? '全局出口未确认'
    : globalGroup ? `${globalTarget} → ${globalGroup.selectionLabel}` : globalTarget;
  const failed = groups.filter(g => g.failed && (input.mode?.currentMode !== 'global' || g.name === globalTarget));
  if (failed.length) add('已选出口最近探测失败', failed.map((g) => `${g.name} → ${g.selected}`).join('；'), 'nodes');
  const tone = findings.some((f) => f.severity === 'error') ? 'error' : findings.length ? 'warning' : groupsPending ? 'neutral' : ready ? 'good' : 'neutral';
  const title = tone === 'error' ? '需要处理运行异常' : tone === 'warning' ? '有待确认的运行状态' : groupsPending ? '策略状态正在更新' : ready ? '内核控制面就绪' : c?.processState === 'starting' ? '内核正在启动' : '内核已停止';
  const proxy = stale ? '状态待确认' : proxyEnabled ? '已开启' : '未开启';
  const tunLabel = input.tunError || stale ? '状态待确认' : !ready ? '内核未就绪' : !tun ? '尚未取得' : !tun.supported ? '不支持' : tun.enabled ? tun.healthy && !egress.issue ? tun.hostDns?.state === 'error' ? '已开启 · DNS 异常' : '已开启 · 健康' : '已开启 · 异常' : tun.lastError || tun.hostDns?.state === 'error' ? '已停止 · 待处理' : tun.desiredEnabled ? '已停止' : '未开启';
  const endpoint = c?.localProxyHost && c.localProxyPort ? `${c.localProxyHost.includes(':') ? `[${c.localProxyHost}]` : c.localProxyHost}:${c.localProxyPort}` : '尚未取得';
  const family = (key: 'ipv4Egress' | 'ipv6Egress') => {
    if (!ready || input.tunError || !tun?.enabled) return '—';
    const egress = tun[key];
    return egress?.availability === 'available' ? egress.interface ?? '可用' : egress?.availability === 'unavailable' ? '不可用' : '尚未确认';
  };
  return {
    now,
    ready, running, stale, title, tone, findings, groups, groupsReady, groupsPending, egress,
    globalTarget, globalSelection, globalDelay: globalGroup?.delay ?? '—',
    tunSnapshot: tun,
    tunConfirmed: ready && !!tun && !input.tunError,
    availableModes: input.mode?.availableModes ?? [],
    freshness: ageLabel(input.connectionAt, now),
    source: input.selfTest?.activeProxyConfigName ? `${input.selfTest.activeProxyConfigName}${!input.selfTestAt || now - input.selfTestAt > 60_000 ? '（上次检查）' : ''}` : '尚未确认活动配置',
    mode: input.mode?.currentMode ?? '',
    version: input.core?.version ?? '—', pid: c?.processPid == null ? '—' : String(c.processPid),
    startedAtUnixMs: c?.startedAtUnixMs ?? null,
    uptime: !stale && running && c?.startedAtUnixMs != null ? formatUptime(now - c.startedAtUnixMs) : '—',
    proxy, endpoint, tunLabel,
    tunDetails: tun?.enabled && ready && !input.tunError ? [tun.name, `MTU ${tun.mtu ?? '—'}`, tun.autoRoute ? '自动路由' : '手动路由', tun.strictRoute ? '严格路由' : null].filter(Boolean).join(' · ') : '接管状态由内核确认',
    dns: !ready || input.tunError || !tun?.enabled ? 'TUN 未确认接管' : !tun.dnsHijack ? '不拦截 · 跟随系统 DNS' : tun.hostDns?.state === 'error' ? '系统 DNS 接管失败' : tun.hostDns?.state === 'pending' ? '系统 DNS 接管中' : tun.fakeIpEnabled ? 'Fake-IP 拦截' : 'Real DNS 拦截',
    ipv4: family('ipv4Egress'), ipv6: family('ipv6Egress'),
    tunLifecyclePhase: ready && !input.tunError && tun ? formatTunLifecyclePhase(tun.lifecyclePhase) : null,
    tunReconciling,
    networkGeneration: !ready || input.tunError || !tun?.enabled
      ? '—'
      : tun.reconciledNetworkGeneration != null
        ? tun.reconciledNetworkGeneration >= tun.networkGeneration
          ? `${tun.networkGeneration}（已收敛）`
          : `${tun.networkGeneration}（收敛中，已收敛 ${tun.reconciledNetworkGeneration}）`
        : String(tun.networkGeneration),
    outboundDevices,
    controlLink: ready ? input.core?.controlLink : undefined,
    healthStatus,
    forwardingReady,
    degradedReasons,
    kernelDegraded,
    probeSource,
    coreInstanceId,
    configGeneration,
    isolatedComponents,
    isolatedInbounds,
    pendingCleanup,
    lastConfigApply,
    passiveRelayAlerts,
    hostLoad: presentHostLoad(input.deviceLoad, ready, input.deviceLoadAt, now),
    selfTest: input.selfTest,
    selfTestAge: ageLabel(input.selfTestAt, now),
    selfTestStale: !input.selfTestAt || now - input.selfTestAt > 60_000,
    selfTestPassed: ready && groupsReady && !!input.selfTest?.ready && !!input.selfTestAt && now - input.selfTestAt <= 60_000 && !findings.length && input.selfTest.checks.every((check) => check.status === 'pass'),
  };
}
export type OverviewModel = ReturnType<typeof buildOverview>;

export const TRAFFIC_SAMPLE_TTL_MS = 10_000;

export function trafficUnavailableReason(model: OverviewModel, supported: boolean, sampledAt: number, live: boolean, now: number): string | null {
  return !supported ? '内核不支持流量查询' : !model.ready ? '内核未就绪，暂停展示实时速率'
    : !sampledAt ? '等待第一份流量采样' : now - sampledAt > TRAFFIC_SAMPLE_TTL_MS ? '流量采样已过期，等待恢复'
    : !live ? '正在建立流量采样基线' : null;
}

export type TrafficObservationStatus = 'live' | 'recovering' | 'unavailable';

export interface TrafficObservationPresentation {
  status: TrafficObservationStatus;
  unavailableReason: string | null;
  statusLabel: string;
  retainCounters: boolean;
}

/**
 * Separate active foreground observation recovery from genuinely interrupted
 * sampling and control-plane/network unavailability without relaxing the 10s
 * freshness threshold or fabricating sample timestamps.
 */
export function presentTrafficObservation(
  model: OverviewModel,
  supported: boolean,
  sampledAt: number,
  live: boolean,
  now: number,
  recovering = false,
  recoveryError: string | null = null,
): TrafficObservationPresentation {
  const rawReason = trafficUnavailableReason(model, supported, sampledAt, live, now);
  if (!supported) {
    return { status: 'unavailable', unavailableReason: rawReason, statusLabel: '不支持', retainCounters: false };
  }
  if (!model.ready) {
    return { status: 'unavailable', unavailableReason: rawReason, statusLabel: '未就绪', retainCounters: false };
  }
  if (rawReason === null) {
    return { status: 'live', unavailableReason: null, statusLabel: '实时', retainCounters: true };
  }
  if (recovering && !recoveryError) {
    return sampledAt > 0
      ? { status: 'recovering', unavailableReason: null, statusLabel: '同步中', retainCounters: true }
      : { status: 'recovering', unavailableReason: '正在恢复流量观测…', statusLabel: '恢复中', retainCounters: false };
  }
  if (recoveryError) {
    return {
      status: 'unavailable',
      unavailableReason: `流量采样恢复失败：${recoveryError}`,
      statusLabel: '采样异常',
      retainCounters: false,
    };
  }
  return { status: 'unavailable', unavailableReason: rawReason, statusLabel: '待采样', retainCounters: false };
}

export function capturePresentation(model: OverviewModel, systemProxy: boolean, tunEnabled: boolean, tunDesired: boolean, busy: boolean) {
  const powerOn = systemProxy || tunEnabled || tunDesired;
  const stopError = model.tunConfirmed && !tunEnabled && !!model.tunSnapshot?.lastError;
  const tunFailed = model.tunSnapshot?.healthy === false || !!model.egress.issue || model.tunSnapshot?.hostDns?.state === 'error';
  const forwardingBlocked = model.ready && model.forwardingReady === false;
  const healthUnknown = model.ready && (model.healthStatus === 'unknown' || model.forwardingReady === undefined);
  const captureActive = model.ready && !forwardingBlocked && model.tunConfirmed && (!tunDesired || tunEnabled) && (systemProxy || tunEnabled && model.tunSnapshot?.autoRoute === true) && (!tunEnabled || model.tunSnapshot?.healthy === true && !tunFailed);
  const healthy = captureActive && !healthUnknown;
  const unconfirmed = !busy && captureActive && healthUnknown;
  const label = busy ? '正在更新代理状态'
    : model.stale || (model.ready && !model.tunConfirmed) ? '运行状态待确认'
    : stopError ? 'TUN 停止后仍有错误'
    : powerOn && !model.ready ? '内核未就绪'
    : forwardingBlocked ? '内核转发受限'
    : tunEnabled && (model.tunSnapshot?.healthy !== true || tunFailed) ? 'TUN 运行异常'
    : unconfirmed && systemProxy && tunEnabled ? '系统代理与 TUN 已开启 · 健康待确认'
    : unconfirmed && systemProxy ? '仅系统代理已开启 · 健康待确认'
    : unconfirmed && tunEnabled ? '仅 TUN 已开启 · 健康待确认'
    : healthy && systemProxy && tunEnabled ? '系统代理与 TUN 已开启'
    : systemProxy && tunDesired ? '系统代理已开启 · TUN 已停止'
    : systemProxy ? '仅系统代理已开启'
    : tunEnabled ? '仅 TUN 已开启'
    : tunDesired ? 'TUN 等待恢复' : '代理已关闭';
  return { powerOn, healthy, unconfirmed, label, warning: !busy && (model.stale || stopError || forwardingBlocked || powerOn && !healthy), failed: stopError || forwardingBlocked || model.tunConfirmed && tunEnabled && tunFailed };
}


/** Address preference permits fallback; a missing optional family is information. */
export function presentEgress(tun: GuiManagedTunStatus | null) {
  const v4 = tun?.ipv4Egress?.availability;
  const v6 = tun?.dualStack ? tun.ipv6Egress?.availability : 'unavailable';
  const policy = tun?.addressFamilyPolicy;
  const allowed4 = policy !== 'ipv6_only';
  const allowed6 = policy !== 'ipv4_only';
  const available = [allowed4 && v4 === 'available' ? 'IPv4' : '', allowed6 && v6 === 'available' ? 'IPv6' : ''].filter(Boolean);
  const unavailable = tun?.enabled && (!allowed4 || v4 === 'unavailable') && (!allowed6 || v6 === 'unavailable');
  const required = policy === 'ipv4_only' ? 'IPv4' : policy === 'ipv6_only' ? 'IPv6' : null;
  const issue = unavailable ? {
    title: required ? `${required} 出口不可用` : 'TUN 没有可用出口',
    detail: required === 'IPv4' ? tun.ipv4Egress?.reason || '当前策略仅使用 IPv4，但没有可用 IPv4 出口。'
      : required === 'IPv6' ? !tun.dualStack ? '当前策略仅使用 IPv6，但 TUN 未启用双栈。' : tun.ipv6Egress?.reason || '当前策略仅使用 IPv6，但没有可用 IPv6 出口。'
      : '当前没有可用出口，请检查本地网络、路由与地址族策略。',
  } : null;
  return { issue, summary: available.length ? `${available.join(' / ')} 出口可用` : unavailable ? '没有可用出口' : '出口状态待确认' };
}
