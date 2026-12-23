<script lang="ts">
  import MobileNodesList from '$lib/components/mobile/MobileNodesList.svelte';
  import { failedProbeTargets, sameProbeScope, controlScope, latestProbeJob } from '$lib/features/nodes/mobile-view';
  let { mobile = false, locationTarget }: { mobile?: boolean; locationTarget?: MobileLocationTarget } = $props();
  import { optionalMobileNavigation, optionalMobileRoute } from '$lib/features/mobile/context';
  import { getMobileLocationSnapshot } from '$lib/features/mobile/location-client';
  import { locateNodeChain, locationScopeMatches, locationSnapshotMatches, sameLocationRead, type MobileLocationTarget } from '$lib/features/mobile/location';
  let lastProbeJob = $state<ProbeJobSnapshot | null>(null);
  import { createProbeJobs } from 'virtual:znet-node-probes';
  import { NodeScreenState } from '$lib/features/nodes/screen.svelte';
  import { Button } from '$lib/components/ui/button';
  import { LoaderCircle, Square } from '@lucide/svelte';
  import { onDestroy, onMount, untrack } from 'svelte';
  import { guiState } from '$lib/services/gui-state.svelte';
  import { store } from '$lib/services/store.svelte';
  import { appendLog, getNodeScreenSnapshot, guiSelectPolicy } from '$lib/services/core';
  import { listen } from '@tauri-apps/api/event';
  import { getGroupKindStyle, parseNodeName } from '$lib/services/node-utils';
  import type { ProxyNode } from '$lib/types/protocol';
  import type { NodeScreenSnapshot, PolicyGroup, ProbeJobSnapshot } from '$lib/types/gui-api';
  import { decisionText, exclusionText } from '$lib/features/probes/decision';
  import NodesDelayPopover from '$lib/components/tabs/NodesDelayPopover.svelte';
  import NodesGridCard from '$lib/components/tabs/NodesGridCard.svelte';
  import NodesGroupSidebar from '$lib/components/tabs/NodesGroupSidebar.svelte';
  import NodesListRow from '$lib/components/tabs/NodesListRow.svelte';
  import NodesToolbar from '$lib/components/tabs/NodesToolbar.svelte';
  import { nodeInventory, globalTargetReason } from './nodes-inventory';
  import { nodesDisplayPreferences } from '$lib/components/tabs/nodes-display-preferences.svelte';
  import { error as toastError } from '$lib/services/toast.svelte';
  import {
    collectProbingPolicyNodeTags,
    filterNodes,
    getActiveNodeTag,
    planProbeTargets,
    summarizeProbeProgress,
  } from '$lib/components/tabs/nodes-view-model';
  import {
    mergeActiveProbeJobs,
  } from '$lib/components/tabs/nodes-probe-state';

  // View state
  type ViewMode = 'list' | 'grid';
  const VIEW_MODE_KEY = 'znet-nodes-view-mode';
  let viewMode = $state<ViewMode>('grid');
  let hideTimer: ReturnType<typeof setTimeout> | null = null;
  let searchQuery = $state('');
  let selectedGroup = $state<string | null>(null);
  let nodeView = $state<'groups' | 'all' | 'wireguard'>('groups');
  let observationNow = $state(Date.now());
  const viewingWireguard = $derived(nodeView === 'wireguard');

  function loadViewMode(): ViewMode {
    try {
      return localStorage.getItem(VIEW_MODE_KEY) === 'list' ? 'list' : 'grid';
    } catch {
      return 'grid';
    }
  }

  function setViewMode(mode: ViewMode) {
    viewMode = mode;
    try {
      localStorage.setItem(VIEW_MODE_KEY, mode);
    } catch {
      // View preference persistence is best effort.
    }
  }

  const mobileNavigation=untrack(()=>optionalMobileNavigation());
  const routeOwner=untrack(()=>optionalMobileRoute());
  let locationReleased=$state(false),locationConfirmed=$state(false),locationChecking=$state(false),locationError=$state<string|null>(null);
  let locationAlive=true,locationReadSequence=0,locationActionSequence=0;
  let wasLocationActive=false;
  const nodeLocation=$derived(!locationReleased && locationTarget?.kind==='nodes' ? locationTarget : null);
  const ownPageActive=()=>!!mobileNavigation && mobileNavigation.activeTab===(routeOwner?.tab??'nodes') && (routeOwner ? mobileNavigation.current?.key===routeOwner.key : !mobileNavigation.current);
  async function readNodeScreen(reason:string) {
    const target=nodeLocation,sequence=++locationReadSequence;
    if(!target)return getNodeScreenSnapshot(reason);
    locationChecking=true;
    try {
      const before=await getMobileLocationSnapshot();
      const next=await getNodeScreenSnapshot(reason);
      const after=await getMobileLocationSnapshot();
      if(locationAlive && sequence===locationReadSequence){
        locationConfirmed=sameLocationRead(before,after) && locationSnapshotMatches(target,before) && locationSnapshotMatches(target,after) && locationScopeMatches(target.binding,next.scope);
        locationError=locationConfirmed?null:'定位身份已变化；原目标仅供历史核对，请浏览最新列表。';
      }
      return next;
    } catch(error){if(locationAlive && sequence===locationReadSequence){locationConfirmed=false;locationError='定位读取失败；原目标不可执行，请浏览当前配置节点。';}throw error;}
    finally{if(locationAlive && sequence===locationReadSequence)locationChecking=false;}
  }
  const probeJobs = createProbeJobs?.(readNodeScreen);
  const screen = probeJobs ?? new NodeScreenState(readNodeScreen);
  const locationChain=$derived(nodeLocation?.selection.kind==='global' && locationConfirmed && screen.nodeScreen ? locateNodeChain(screen.nodeScreen,nodeLocation.binding,nodeLocation.selection.rootTag):null);
  async function ensureLocated() {
    const target=nodeLocation;if(!target)return true;
    if(!locationConfirmed || locationChecking || !ownPageActive())return false;
    const sequence=++locationActionSequence;
    locationChecking=true;
    try {const fresh=await getMobileLocationSnapshot();if(!locationAlive || sequence!==locationActionSequence || !ownPageActive())return false;
      if(!locationSnapshotMatches(target,fresh)){locationConfirmed=false;locationError='定位身份已变化；原目标仅供历史核对，请浏览最新列表。';return false;}return true;
    }catch{if(locationAlive){locationConfirmed=false;locationError='定位读取失败；原目标不可执行，请浏览当前配置节点。';}return false;}
    finally{if(locationAlive)locationChecking=false;}
  }

  // Action state
  let switching = $state<string | null>(null);
  let lastError = $state<string | null>(null);
  type DelayEntry = { delay: number; at: number; selectedTag?: string };

  function reportActionError(message: string) {
    lastError = message;
    toastError(message, 8_000);
  }

  interface ProbeFailureLog {
    message: string;
    scope: 'single' | 'batch' | 'policy';
    targetTag?: string;
    policyTag?: string;
    failedTargets?: string[];
    outcome?: 'failed' | 'timeout';
  }

  function recordProbeFailure(failure: ProbeFailureLog) {
    const target = failure.targetTag ?? failure.policyTag;
    const timedOut = failure.outcome === 'timeout';
    const message = target
      ? `${timedOut ? '节点测速超时' : '节点测速失败'}（${target}）：${failure.message}`
      : `${timedOut ? '节点测速超时' : '节点测速失败'}：${failure.message}`;
    void appendLog({
      source: 'app',
      level: timedOut ? 'info' : 'warn',
      message,
      fields: {
        schema: 'znet.node-probe.v1',
        area: 'nodes',
        operation: 'probe',
        scope: failure.scope,
        targetTag: failure.targetTag,
        policyTag: failure.policyTag,
        failedTargets: failure.failedTargets,
        outcome: failure.outcome ?? 'failed',
      },
    }).catch((logError) => {
      console.error('[nodes] failed to persist probe failure', logError);
    });
  }

  // Kernel connection state
  const isCoreAvailable = $derived(
    !screen.error && (!nodeLocation || (locationConfirmed && !locationChecking)) && (screen.nodeScreen?.sourceStatus === 'ready' || screen.nodeScreen?.sourceStatus === 'degraded'),
  );
  const probeDisabledReason = $derived(
    !isCoreAvailable ? '内核未就绪，无法测速' : null,
  );
  async function refreshNodeScreen(reason: string) {
    await screen.refresh(reason);
    // Use one render clock after the read, including the initial mount. A
    // pre-request clock can round a two-minute sample down to one minute.
    if (!screen.disposed) observationNow = Date.now();
  }
  $effect(()=>{const active=!!nodeLocation && ownPageActive();if(active && !wasLocationActive && screen.nodeScreen)untrack(()=>void refreshNodeScreen('location_resume'));wasLocationActive=active;});
  function applyProbeJob(job: ProbeJobSnapshot) { probeJobs?.apply(job); }

  function probeScope(job: ProbeJobSnapshot): 'single' | 'batch' | 'policy' {
    if (job.kind === 'manual_policy') return 'policy';
    return job.targetTags.length > 1 ? 'batch' : 'single';
  }

  function handleProbeJobUpdate(job: ProbeJobSnapshot) {
    if (!probeJobs || probeJobs.disposed) return;
    if (!job.scope || (screen.nodeScreen && !sameProbeScope(job.scope, screen.nodeScreen.scope))) return;
    applyProbeJob(job);
    lastProbeJob = latestProbeJob(lastProbeJob,job);
    if (job.state === 'running') return;
    if (job.sharedProgress && job.state === 'failed' && !job.failed) {
      lastError = '未能取得测速结果，请确认内核运行正常后重试。';
    }

    // Always reconcile on completion, even if the last invalidation was missed.
    void refreshNodeScreen('probe_terminal');
    if (probeJobs.reportedProbeJobs.has(job.id)) return;
    probeJobs.reportedProbeJobs.add(job.id);
    if (job.state === 'failed' || job.state === 'partially_failed' || job.state === 'timed_out') {
      recordProbeFailure({
        message: job.state === 'timed_out'
          ? `probe job ${job.id} timed out with ${job.completed}/${job.targetTags.length} completed`
          : `${job.failed}/${job.targetTags.length} targets failed`,
        scope: probeScope(job),
        policyTag: job.kind === 'manual_policy' && job.targetTags.length === 1 ? job.targetTags[0] : undefined,
        targetTag: job.kind === 'outbound' && job.targetTags.length === 1 ? job.targetTags[0] : undefined,
        failedTargets: job.results.filter((result) => !result.reachable).map((result) => result.targetTag),
        outcome: job.state === 'timed_out' ? 'timeout' : 'failed',
      });
    }
  }

  onMount(() => {
    viewMode = loadViewMode();
    void refreshNodeScreen('mount');
    if (probeJobs) void probeJobs.attach(listen<ProbeJobSnapshot>('client-core:probe-job-updated', (event) => {
      handleProbeJobUpdate(event.payload);
    }));
    void screen.attach(listen('client-core:updated', () => {
      void refreshNodeScreen('client_core_updated');
    }));
    const unregister=mobileNavigation?.guardBeforeLeave(()=>{if(ownPageActive())locationActionSequence++;return true;});
    const pageVisible = () => !document.hidden && (mobile ? ownPageActive() : store.activeTab === 'nodes');
    let reconciling = false;
    const reconcile = async (reason: string) => {
      if (!pageVisible() || reconciling) return;
      observationNow = Date.now();
      reconciling = true;
      try { await refreshNodeScreen(reason); } finally { reconciling = false; }
    };
    let invalidation: ReturnType<typeof setTimeout> | undefined;
    void screen.attach(listen('client-core:probe-invalidated', () => {
      if (invalidation || !pageVisible()) return;
      invalidation = setTimeout(() => {
        invalidation = undefined;
        void reconcile('shared_probe');
      }, 120);
    }));
    const resume=()=>{void reconcile('foreground');};
    // One page-owned timer advances relative time and repairs missed events.
    // This reads observations only; it never starts another network probe.
    let ticks = 0;
    const timer = setInterval(() => {
      if (!pageVisible()) return;
      observationNow = Date.now();
      if (++ticks % 3 === 0) void reconcile('visible_reconcile');
    }, 5_000);
    document.addEventListener('visibilitychange',resume);
    window.addEventListener('focus', resume);
    return()=>{clearTimeout(invalidation);clearInterval(timer);unregister?.();document.removeEventListener('visibilitychange',resume);window.removeEventListener('focus',resume);};
  });

  onMount(() => {
    if (!mobile || !probeJobs) return;
    void refreshMobileProbeRuntime();
    const timer=setInterval(() => {
      if (!document.hidden && (drainRecheck || (probeJobs.runtime?.draining ?? 0)>0)) void refreshMobileProbeRuntime();
    },5000);
    return () => clearInterval(timer);
  });

  onDestroy(() => {
    locationAlive=false;locationReadSequence++;locationActionSequence++;
    keepPopover();
    screen.dispose();
  });

  // Presentation adapters over the single authoritative Rust snapshot.
  const groups = $derived.by<PolicyGroup[]>(() =>
    (screen.nodeScreen?.groups ?? []).map((group) => ({
      name: group.tag,
      kind: group.kind,
      selected: group.selected,
      available: group.available,
      reason: group.reason,
      outbounds: group.memberTags.map((tag) => {
        const node = screen.nodeScreen?.nodes.find((candidate) => candidate.tag === tag);
        return {
          tag,
          type: node?.protocol ?? 'unknown',
          delayMs: node?.latencyMs,
          alive: node?.alive,
          lastCheckedUnixMs: node?.lastObservedAtUnixMs,
        };
      }),
    })),
  );

  const shared = $derived(screen.nodeScreen?.sharedProbes);
  const decision = $derived(shared?.decisions.find(d => d.policyTag === selectedGroup));
  const canSortByDelay = true;

  const activeProbeJobs = $derived.by(() => mergeActiveProbeJobs(
    screen.nodeScreen?.activeProbeJobs ?? [],
    probeJobs?.directProbeJobs ?? new Map(),
    probeJobs?.terminalProbeJobIds ?? new Set(),
  ).filter(job => job.scope && screen.nodeScreen?.scope && sameProbeScope(job.scope, screen.nodeScreen.scope)));

  const inFlightProbeResults = $derived.by(() => {
    const map = new Map<string, { reachable: boolean; latencyMs?: number; observedAtUnixMs: number }>();
    for (const job of activeProbeJobs) {
      if (shared || job.kind !== 'outbound' || !Array.isArray(job.results)) continue;
      for (const result of job.results) {
        const prev = map.get(result.targetTag);
        if (!prev || result.observedAtUnixMs >= prev.observedAtUnixMs) {
          map.set(result.targetTag, {
            reachable: result.reachable,
            latencyMs: result.latencyMs,
            observedAtUnixMs: result.observedAtUnixMs,
          });
        }
      }
    }
    return map;
  });

  const allNodes = $derived.by<ProxyNode[]>(() => {
    const liveResults = inFlightProbeResults;
    return (screen.nodeScreen?.nodes ?? []).map((node) => {
      const parsed = parseNodeName(node.tag);
      const live = liveResults.get(node.tag);
      const useLive = live != null && live.observedAtUnixMs >= (node.lastObservedAtUnixMs ?? 0);
      return {
        id: `${node.id.profileId}:${node.id.configRevision}:${node.id.tag}`,
        tag: node.tag,
        actualTarget: shared?.actualTargets[node.tag],
        name: node.tag,
        emoji: parsed.emoji,
        flagCode: parsed.flagCode,
        cleanName: parsed.cleanName,
        protocol: node.protocol !== 'unknown' ? node.protocol : 'proxy',
        delay: useLive ? (live.reachable ? (live.latencyMs ?? 0) : 0) : (node.latencyMs ?? 0),
        lastProbeAt: useLive ? live.observedAtUnixMs : node.lastObservedAtUnixMs,
        lastObservationSource: node.lastObservationSource,
        domain: node.groupTags[0] ?? 'default',
        server: node.server,
        port: node.port,
        localAddresses: node.localAddresses,
        udp: node.udp,
        network: node.network,
        tls: node.tls,
        sni: node.sni,
        cipher: node.cipher,
        selected: node.selectedIn.length > 0,
        alive: useLive ? live.reachable : node.alive,
        failureKind: useLive && live.reachable ? undefined : node.lastFailureKind,
      };
    });
  });

  const probingNodeTags = $derived.by(() => new Set(
    activeProbeJobs
      .filter((job) => job.kind === 'outbound')
      .flatMap((job) => {
        const done = new Set((job.results ?? []).map((result) => result.targetTag));
        return job.targetTags.filter((tag) => !done.has(tag));
      }),
  ));
  const probingPolicyTags = $derived.by(() => new Set(
    activeProbeJobs
      .filter((job) => job.kind === 'manual_policy')
      .flatMap((job) => job.targetTags),
  ));
  const probingNodeIds = $derived.by(() => new Set(
    inventory.filter((node) => probingNodeTags.has(node.tag)).map((node) => node.id),
  ));
  let toolbarProbe = $state<Pick<ProbeJobSnapshot, 'id' | 'scope'> | null>(null);
  const batchProbeJobs = $derived(activeProbeJobs.filter(job =>
    job.kind === 'outbound' && (job.targetTags.length > 1
      || (toolbarProbe?.id === job.id && sameProbeScope(toolbarProbe.scope, job.scope))),
  ));
  const probingAll = $derived(batchProbeJobs.length > 0);
  const probingRequested = $derived(activeProbeJobs.length > 0);
  const probeProgress = $derived(summarizeProbeProgress(groups, batchProbeJobs));

  const inventory = $derived(nodeInventory(allNodes, groups));
  const isGlobalMode = $derived(guiState.proxyMode?.currentMode === 'global');
  const leafInventory = $derived(inventory.filter(node => !groups.some(group => group.name === node.tag)));
  const filteredNodes = $derived.by(() => {
    return filterNodes({
      allNodes: selectedGroup || isGlobalMode ? inventory : leafInventory,
      groups,
      query: searchQuery.trim().toLowerCase(),
      selectedGroup,
    }).filter((node) => !viewingWireguard || node.protocol.toLowerCase() === 'wireguard');
  });
  const wireguardCount = $derived(allNodes.filter((node) => node.protocol.toLowerCase() === 'wireguard').length);

  const viewingGlobal = $derived(isGlobalMode && nodeView === 'all');
  const activeNodeId = $derived(viewingGlobal ? guiState.proxyMode?.globalOutbound ?? null
    : selectedGroup ? getActiveNodeTag(groups, selectedGroup) : null);
  function selectionHint(node: ProxyNode): string | undefined {
    if (viewingGlobal) return globalTargetReason(node.tag, allNodes, groups) ?? '设为全局出口';
    if (nodeView === 'all') return '查看和测速；请选择左侧策略组后切换节点';
    return undefined;
  }
  const selectionOperable = $derived(viewingGlobal
    ? !guiState.isSwitchingMode && !guiState.isSelectingPolicy
    : store.isActionOperable('policies.select'));

  const plannedProbeTargets = $derived.by(() =>
    planProbeTargets({ groups, selectedGroup, visibleNodes: filteredNodes }),
  );

  const probingPolicyNodeTags = $derived.by(() =>
    collectProbingPolicyNodeTags(groups, probingPolicyTags),
  );

  function isNodeProbing(node: ProxyNode): boolean {
    return probingNodeIds.has(node.id) || probingPolicyNodeTags.has(node.tag);
  }

  function nodeRenderKey(node: ProxyNode): string {
    return `${screen.nodeScreen?.scope.profileId ?? ''}:${node.tag}`;
  }

  // Actions
  /** Check if a node is a direct member of a selector group.
   *  A nested group (e.g. urltest) inside a selector is selectable —
   *  policies.select sends the direct member tag, and the kernel resolves
   *  it recursively during engine resolve. */
  function isNodeSelectable(node: ProxyNode): boolean {
    if (viewingWireguard) return false;
    // If user is browsing a specific group, check if that group is a selector
    if (selectedGroup) {
      const browsingGroup = groups.find((g) => g.name === selectedGroup);
      if (browsingGroup && browsingGroup.kind?.toLowerCase() === 'selector') {
        // Node is a direct member of this selector → selectable
        return browsingGroup.outbounds.some((o) => o.tag === node.tag);
      }
      // Browsing a non-selector group → not selectable
      return false;
    }

    // Inventory browsing never guesses a policy group to mutate.
    return viewingGlobal && globalTargetReason(node.tag, allNodes, groups) === null;
  }

  async function handleSelect(node: ProxyNode) {
    if (switching || !selectionOperable) return;
    if (!isCoreAvailable) {
      reportActionError('内核未就绪，无法切换节点');
      return;
    }
    if (!isNodeSelectable(node)) {
      reportActionError(selectionHint(node) ?? '当前策略组不支持手动切换节点');
      return;
    }
    switching = node.id;
    lastError = null;
    try {
      if (viewingGlobal) {
        const result = await guiState.setProxyMode('global', { globalOutbound: node.tag, notify: false });
        if (!result.ok) reportActionError(result.message ?? '全局出口尚未确认生效');
      } else {
        // Only the explicitly opened selector receives a membership change.
        const policyTag = selectedGroup!;
        const result = await guiSelectPolicy(policyTag, node.tag);
        if (!result.accepted) reportActionError(result.message ?? '内核未接受此选择');
      }
      await refreshNodeScreen('policy_select');
    } catch (e) {
      reportActionError((e as { message?: string }).message ?? '切换节点失败');
    } finally {
      switching = null;
    }
  }

  function isUrlTestPolicyNode(node: ProxyNode): boolean {
    const protocol = (node.protocol ?? '').toLowerCase().replaceAll('-', '_');
    return protocol === 'url_test' || protocol === 'urltest';
  }

  async function handleProbe(node: ProxyNode) {
    if (!probeJobs || !await ensureLocated()) return;
    const policyProbe = isUrlTestPolicyNode(node);
    if (!isCoreAvailable) {
      recordProbeFailure({
        message: '内核未就绪',
        scope: policyProbe ? 'policy' : 'single',
        policyTag: policyProbe ? node.tag : undefined,
        targetTag: policyProbe ? undefined : node.tag,
      });
      return;
    }

    try {
      const job = await probeJobs.start({
        kind: policyProbe ? 'manual_policy' : 'outbound',
        targetTags: [node.tag],
        expectedScope: screen.nodeScreen?.scope,
        timeoutMs: 30_000,
      });
      applyProbeJob(job);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      recordProbeFailure({
        message,
        scope: policyProbe ? 'policy' : 'single',
        policyTag: policyProbe ? node.tag : undefined,
        targetTag: policyProbe ? undefined : node.tag,
      });
      reportActionError(message);
    }
  }

  let stoppingProbes = $state(false);
  let probeStopPending = $state(false);
  let drainRecheck = $state(false);
  async function refreshMobileProbeRuntime() {
    await probeJobs?.refreshRuntime();
    if (probeJobs?.runtime?.draining===0) drainRecheck=false;
  }
  async function handleStopProbes(jobs: ProbeJobSnapshot[]) {
    if (!probeJobs || stoppingProbes) return;
    stoppingProbes = true;
    if (mobile) { probeStopPending=true; drainRecheck=true; }
    try {
      const results = await Promise.allSettled(jobs.map(async job => {
        handleProbeJobUpdate(await probeJobs.cancel(job.id));
      }));
      const failed = results.find(result => result.status === 'rejected');
      if (failed?.status === 'rejected') reportActionError(failed.reason);
    } finally { stoppingProbes = false; if (mobile) await refreshMobileProbeRuntime(); }
  }

  async function handleProbeAll() {
    if (!probeJobs) return;
    if (!isCoreAvailable) {
      recordProbeFailure({ message: '内核未就绪', scope: 'batch' });
      return;
    }
    if (probingRequested || probingAll || probingNodeIds.size > 0 || probingPolicyTags.size > 0) {
      return;
    }
    const targets = plannedProbeTargets;
    if (targets.nodes.length === 0) return;

    lastError = null;
    try {
      const waves = Math.max(1, Math.ceil(targets.nodes.length / 8));
      const job = await probeJobs.start({
        kind: 'outbound',
        expectedScope: screen.nodeScreen?.scope,
        targetTags: targets.nodes.map((node) => node.tag),
        timeoutMs: Math.min(300_000, Math.max(30_000, 15_000 + waves * 15_000)),
      });
      toolbarProbe = { id: job.id, scope: job.scope };
      applyProbeJob(job);
    } catch (error) {
      const message = error instanceof Error ? error.message : String(error);
      recordProbeFailure({
        message,
        scope: 'batch',
        outcome: 'failed',
      });
      reportActionError(message);
    }
  }

  const mobileScopeKey = $derived(JSON.stringify([screen.nodeScreen?.scope ?? null,nodeLocation?.binding.binding,locationConfirmed]));
  const retryTargets = $derived(lastProbeJob && screen.nodeScreen ? failedProbeTargets(lastProbeJob, screen.nodeScreen.scope) : []);
  async function handleMobileSelect(node: ProxyNode, policyTag: string) {
    if(!await ensureLocated())return;
    const group = groups.find(candidate => candidate.name === policyTag);
    if (switching || !isCoreAvailable || !store.isActionOperable('policies.select')) return;
    if (group?.available===false || group?.kind?.toLowerCase() !== 'selector' || !group.outbounds.some(member => member.tag === node.tag)) {
      reportActionError('当前组或直接成员已变化，请刷新后重选'); return;
    }
    switching=node.id; lastError=null;
    try {
      const result=await guiSelectPolicy(policyTag,node.tag,screen.nodeScreen ? controlScope(screen.nodeScreen.scope) : undefined);
      if (!result.accepted) reportActionError(result.message ?? '此组选择尚未确认');
      await refreshNodeScreen('mobile_policy_select');
    } catch (error) { reportActionError(error instanceof Error ? error.message : String(error)); }
    finally { switching=null; }
  }
  async function handleMobileGroupProbe(group: PolicyGroup) {
    if (!probeJobs || !isCoreAvailable) return;
    // Snapshot every direct effective outbound, independent of search/filter.
    const tags=[...new Set(group.outbounds.map(member => member.tag))];
    if (!tags.length || !groups.some(candidate => candidate.name === group.name)) return;
    await startMobileProbe('outbound', tags);
  }
  async function startMobileProbe(kind: ProbeJobSnapshot['kind'], targetTags: string[]) {
    if (!probeJobs || !isCoreAvailable || !targetTags.length || !await ensureLocated()) return;
    lastError=null;
    try {
      const job=await probeJobs.start({kind,targetTags,expectedScope:screen.nodeScreen ? controlScope(screen.nodeScreen.scope) : undefined,timeoutMs:Math.min(300_000,Math.max(30_000,15_000+Math.ceil(targetTags.length/8)*15_000))});
      handleProbeJobUpdate(job);
    } catch (error) { reportActionError(error instanceof Error ? error.message : String(error)); }
  }
  async function handleRetryFailed() {
    if (!lastProbeJob || !screen.nodeScreen || !sameProbeScope(lastProbeJob.scope, screen.nodeScreen.scope)) {
      reportActionError('测速所属配置或内核已变化，请在当前配置重新发起'); return;
    }
    const targets=failedProbeTargets(lastProbeJob,screen.nodeScreen.scope);
    await startMobileProbe(lastProbeJob.kind, targets);
  }

  let previousMode: string | undefined;
  $effect(() => {
    const mode = guiState.proxyMode?.currentMode;
    if (mode !== previousMode) {
      const wasGlobal = previousMode === 'global';
      previousMode = mode;
      if (mode === 'global' && (nodeView === 'groups' || nodeView === 'all')) {
        selectedGroup = null; nodeView = 'all';
      } else if (wasGlobal && nodeView === 'all') {
        nodeView = 'groups'; selectedGroup = groups[0]?.name ?? null;
      }
    }
    if (nodeView !== 'groups' || mode === 'global' || groups.length === 0) return;
    if (!groups.some(group => group.name === selectedGroup)) selectedGroup = groups[0].name;
  });

  // Render the popover in document.body. Merely placing it after .nodes-root
  // is not enough: the tab transition viewport has overflow:hidden and a
  // transformed containing block, which clips even position:fixed children.
  function portal(node: HTMLElement) {
    document.body.appendChild(node);
    return {
      destroy() {
        node.remove();
      },
    };
  }

  interface PopoverState {
    view: ViewMode;
    placement: PopoverPlacement;
    anchor: HTMLElement;
    node: ProxyNode;
  }
  type PopoverPlacement = 'above' | 'below';
  const POPOVER_MAX_INTERACTIVE_HEIGHT = 236;
  let popover = $state.raw<PopoverState | null>(null);
  let popoverElement = $state<HTMLDivElement | null>(null);
  let popoverPositionVersion = $state(0);
  function historyForNode(card: ProxyNode): DelayEntry[] {
    const tag = card.historyTag ?? card.tag;
    return (screen.nodeScreen?.nodes.find((node) => node.tag === tag)?.history ?? []).flatMap((entry) => {
      if (entry.latencyMs != null) {
        return [{
          delay: entry.latencyMs,
          at: entry.observedAtUnixMs,
          selectedTag: card.historyTag ?? entry.selectedTag,
        }];
      }
      if (entry.reachable) {
        // A reachable observation without a measured latency is incomplete,
        // not a real 0 ms result. Skip it rather than fabricating a datapoint.
        return [];
      }
      return [{
        delay: -1,
        at: entry.observedAtUnixMs,
        selectedTag: entry.selectedTag,
      }];
    });
  }
  const liveCard = $derived(popover ? filteredNodes.find(item => item.id === popover?.node.id) : undefined);
  const popoverHistory = $derived.by<DelayEntry[]>(() =>
    liveCard ? historyForNode(liveCard) : [],
  );

  function choosePopoverPlacement(anchor: HTMLElement): PopoverPlacement {
    const r = anchor.getBoundingClientRect();
    const gap = 6;
    const edgePadding = 8;
    const viewportHeight = window.innerHeight;
    const spaceAbove = r.top - gap - edgePadding;
    const spaceBelow = viewportHeight - r.bottom - gap - edgePadding;

    // Choose against the largest interactive view, not the initial chart.
    // The placement is then locked for this hover session so chart/list
    // resizing cannot flip the popover across the anchor under the pointer.
    if (spaceAbove >= POPOVER_MAX_INTERACTIVE_HEIGHT) return 'above';
    if (spaceBelow >= POPOVER_MAX_INTERACTIVE_HEIGHT) return 'below';
    return spaceAbove >= spaceBelow ? 'above' : 'below';
  }

  function keepPopover() {
    if (hideTimer !== null) clearTimeout(hideTimer);
    hideTimer = null;
  }

  function closePopover() {
    keepPopover();
    popover = null;
  }

  function showPopover(e: MouseEvent, node: ProxyNode) {
    const anchor = e.currentTarget;
    if (!(anchor instanceof HTMLElement) || !anchor.isConnected || !historyForNode(node).length) {
      closePopover();
      return;
    }
    keepPopover();
    popover = { view: viewMode, anchor, node, placement: choosePopoverPlacement(anchor) };
  }

  function hidePopover(delay = 300) {
    keepPopover();
    if (delay === 0) closePopover();
    else hideTimer = setTimeout(closePopover, delay);
  }

  $effect(() => {
    if (!popover) return;
    const { anchor, node } = popover;
    // Run after DOM reconciliation, including filters, view switches and profile changes.
    if (!popoverHistory.length || !filteredNodes.some(item => item.id === node.id)
        || !anchor.isConnected || popover.view !== viewMode) {
      closePopover();
    }
  });

  $effect(() => {
    const element = popoverElement;
    const anchor = popover?.anchor;
    if (!element || !anchor) return;

    // Never resize the observed box in the ResizeObserver delivery cycle.
    let frame: number | null = null;
    const refreshPosition = () => {
      if (frame !== null) return;
      frame = requestAnimationFrame(() => {
        frame = null;
        if (popover?.anchor !== anchor || popoverElement !== element) return;
        if (!anchor.isConnected) closePopover();
        else popoverPositionVersion += 1;
      });
    };
    const resizeObserver = typeof ResizeObserver === 'undefined'
      ? null
      : new ResizeObserver(refreshPosition);
    resizeObserver?.observe(element);
    window.addEventListener('resize', refreshPosition);
    window.addEventListener('scroll', refreshPosition, true);
    return () => {
      resizeObserver?.disconnect();
      if (frame !== null) cancelAnimationFrame(frame);
      window.removeEventListener('resize', refreshPosition);
      window.removeEventListener('scroll', refreshPosition, true);
    };
  });

  function popoverStyle(): string {
    void popoverPositionVersion;
    if (!popover) return '';
    const r = popover.anchor.getBoundingClientRect();
    const gap = 6;
    const edgePadding = 8;
    const popoverHeight = popoverElement?.offsetHeight ?? 112;
    const popoverWidth = popoverElement?.offsetWidth ?? 220;
    const viewportHeight = typeof window === 'undefined' ? 800 : window.innerHeight;
    const viewportWidth = typeof window === 'undefined' ? 1200 : window.innerWidth;
    const left = Math.max(
      edgePadding,
      Math.min(viewportWidth - popoverWidth - edgePadding, r.left + (r.width - popoverWidth) / 2),
    );
    const placement = popover.placement;
    const preferredTop = placement === 'above' ? r.top - gap - popoverHeight : r.bottom + gap;
    const top = Math.max(
      edgePadding,
      Math.min(viewportHeight - popoverHeight - edgePadding, preferredTop),
    );

    return `position:fixed; left:${Math.round(left)}px; top:${Math.round(top)}px; z-index:9999;`;
  }
</script>

{#if mobile}
  {#if nodeLocation}<section class="location-notice" aria-label="概览出口定位"><strong>{nodeLocation.selection.kind==='global' ? `定位出口 ${nodeLocation.selection.rootTag}` : nodeLocation.selection.kind==='direct' ? '直连模式' : nodeLocation.selection.kind==='rule' ? '按规则选择出口' : '出口未确认'}</strong><p role="status">{locationError ?? (locationChecking ? '正在核对原出口身份…' : nodeLocation.selection.kind==='unconfirmed' ? '运行态未确认，显示当前配置目录，不指定唯一出口。' : nodeLocation.selection.kind==='rule' ? '不同连接按规则选择；没有唯一全局最终节点。' : nodeLocation.selection.kind==='direct' ? '直连是模式，不会创建或选择一个虚构的 direct 节点。' : locationChain?.reason ?? `已定位实际选择链：${locationChain?.tags.join(' → ')??'未提供'}`)}</p><Button variant="outline" onclick={()=>{locationReleased=true;locationConfirmed=false;locationError=null;void refreshNodeScreen('location_release');}}>浏览当前配置节点</Button></section>{/if}
  <MobileNodesList {groups} decisions={shared?.decisions} probeMode={screen.nodeScreen?.probeMode} nodes={inventory} bind:query={searchQuery} scopeKey={mobileScopeKey} locationTags={locationConfirmed ? locationChain?.tags??[] : []} ready={isCoreAvailable} busy={switching!==null || locationChecking} probingTags={new Set([...probingNodeTags,...probingPolicyTags])} jobs={activeProbeJobs} error={lastError ?? screen.error} loading={!screen.nodeScreen} onSelect={handleMobileSelect} onProbe={probeJobs ? handleProbe : undefined} onProbeGroup={probeJobs ? handleMobileGroupProbe : undefined} onStop={probeJobs && activeProbeJobs.length ? () => handleStopProbes(activeProbeJobs) : undefined} onRetry={probeJobs && retryTargets.length ? handleRetryFailed : undefined} stopping={stoppingProbes} stopRequested={probeStopPending} draining={probeJobs?.runtime?.draining ?? null} drainingError={probeJobs?.runtimeError ?? null} lastJob={lastProbeJob && screen.nodeScreen && sameProbeScope(lastProbeJob.scope,screen.nodeScreen.scope) ? lastProbeJob : null} historyForTag={tag=>screen.nodeScreen?.nodes.find(node=>node.tag===tag)?.history ?? []}/>
{:else}
<div
  class="nodes-root animate-fade-in"
  data-nodes-view={viewMode}
  data-nodes-history={popover ? 'open' : 'closed'}
  data-nodes-probing={probingRequested}
>
  <NodesGroupSidebar
    {groups}
    allNodesCount={isGlobalMode ? inventory.length : leafInventory.length}
    allNodesLabel={isGlobalMode ? '全局出口' : '全部节点'}
    {selectedGroup}
    {wireguardCount}
    {viewingWireguard}
    onSelectWireguard={() => { selectedGroup = null; nodeView = 'wireguard'; }}
    onSelectGroup={(groupName) => { selectedGroup = groupName; nodeView = groupName === null ? 'all' : 'groups'; lastError = null; }}
  />

  <!-- Right: Node panel -->
  <div class="node-panel">
    <NodesToolbar
      selectedGroup={viewingWireguard ? 'WireGuard 端点' : viewingGlobal ? '全局出口' : selectedGroup}
      filteredCount={filteredNodes.length}
      isCoreAvailable={isCoreAvailable}
      {searchQuery}
      {viewMode}
      probing={probingAll}
      {canSortByDelay}
      canProbeAll={isCoreAvailable && !probingRequested && !probingAll && probingNodeIds.size === 0 && probingPolicyTags.size === 0 && plannedProbeTargets.nodes.length > 0}
      {probeDisabledReason}
      onSearchQueryChange={(value) => { searchQuery = value; lastError = null; }}
      onViewModeChange={setViewMode}
      onProbeAll={probeJobs ? handleProbeAll : undefined}
      onStopProbes={probeJobs && probingAll ? () => handleStopProbes(batchProbeJobs) : undefined}
      {stoppingProbes}
    />
    {#if lastError ?? screen.error}
      <div role="alert" class="node-action-error">
        <span>{lastError ?? screen.error}</span>
        {#if screen.error && !lastError}
          <Button variant="link" size="sm" onclick={() => void refreshNodeScreen('manual')}>重试</Button>
        {:else if lastError}
          <Button variant="ghost" size="xs" onclick={() => (lastError = null)} aria-label="关闭错误提示">关闭</Button>
        {/if}
      </div>
    {/if}
    {#if screen.nodeScreen?.probeMode === 'diagnostic' && probeJobs}
      <p class="endpoint-note">普通测速只显示延迟，不会自动切换出口。要重新选择，请刷新整个自动组。</p>
    {:else if screen.nodeScreen?.probeMode === 'offline'}
      <p class="endpoint-note">暂时连不上内核，以下为历史记录。时间表示上次测量完成的时间。</p>
    {/if}
    {#if decision && isCoreAvailable}
      <div class="endpoint-note decision-note">
        <span>{decisionText(decision)}</span>
        {#if decision.excluded.length}
          <details><summary>未参与比较的节点（{decision.excluded.length}）</summary>{exclusionText(decision)}</details>
        {/if}
      </div>
    {/if}
    {#if viewingGlobal}
      <p class="endpoint-note">当前全局出口：{guiState.proxyMode?.globalOutbound ?? '未确认'}。选择节点或非 selector 组作为统一出口；手动选择组在左侧管理，循环引用的组不可选。</p>
    {:else if nodeView === 'all'}
      <p class="endpoint-note">全部出站节点的去重列表，节点组在左侧独立展示。此处用于查看和测速；切换节点请先选择左侧策略组。</p>
    {/if}
    {#if viewingWireguard}
      <p class="endpoint-note">端点来自当前配置，可独立用于路由和 DNS。节点选择仍由策略组成员决定；手动选择的出口保持不变。</p>
    {/if}

    <!-- Node content -->
    {#if filteredNodes.length === 0}
      <div class="node-empty">
        <div class="empty-icon">
          <svg width="32" height="32" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round">
            <circle cx="12" cy="12" r="10"/>
            <line x1="12" y1="8" x2="12" y2="12"/>
            <line x1="12" y1="16" x2="12.01" y2="16"/>
          </svg>
        </div>
        {#if searchQuery}
          <span class="empty-text">无匹配节点</span>
          <Button variant="link" size="sm"  onclick={() => (searchQuery = '')}>清除搜索</Button>
        {:else if allNodes.length === 0}
          <span class="empty-text">暂无节点数据</span>
          <span class="empty-hint">
            {#if !isCoreAvailable}
              内核未连接，且当前没有生效的代理配置。请先在“配置”页导入并启用一份配置。
            {:else}
              当前配置不包含节点。请在“配置”页导入一份包含 outbounds 的代理配置。
            {/if}
          </span>
          <Button variant="link" size="sm" onclick={() => store.openTab('profiles')}>前往代理配置页</Button>
        {:else}
          <span class="empty-text">当前筛选隐藏了全部节点</span>
          <span class="empty-hint">
            {nodesDisplayPreferences.hideTimeout
              ? '当前已开启「隐藏超时节点」，可恢复显示全部节点。'
              : '当前分组暂无可用节点。'}
          </span>
          {#if nodesDisplayPreferences.hideTimeout}
            <Button variant="outline" size="sm" onclick={() => nodesDisplayPreferences.setHideTimeout(false)}>
              显示超时节点
            </Button>
          {/if}
        {/if}
      </div>
    {:else}
      <!-- A flat inventory or the direct members of an explicit group. -->
      {#if viewMode === 'list'}
        <div class="node-list node-list-scroll" class:has-floating-probe={probingAll}>
          {#each filteredNodes as node (nodeRenderKey(node))}
            <NodesListRow
              {node}
              now={observationNow}
              isActive={activeNodeId === node.tag}
              isSwitching={switching === node.id}
              isProbing={isNodeProbing(node)}
              probingAll={probingAll}
              probeDisabled={!isCoreAvailable}
              selectDisabled={!isCoreAvailable || switching !== null || !selectionOperable || !isNodeSelectable(node)}
              selectionHint={selectionHint(node)}
              readOnly={nodeView === 'all' && !viewingGlobal}
              onSelectNode={handleSelect}
              onProbeNode={probeJobs ? handleProbe : undefined}
              onShowPopover={showPopover}
              onHidePopover={hidePopover}
            />
          {/each}
        </div>
      {:else}
        <div class="node-grid" class:has-floating-probe={probingAll}>
          {#each filteredNodes as node (nodeRenderKey(node))}
            <NodesGridCard
              {node}
              now={observationNow}
              isActive={activeNodeId === node.tag}
              isSwitching={switching === node.id}
              isProbing={isNodeProbing(node)}
              probingAll={probingAll}
              probeDisabled={!isCoreAvailable}
              selectDisabled={!isCoreAvailable || switching !== null || !selectionOperable || !isNodeSelectable(node)}
              selectionHint={selectionHint(node)}
              readOnly={nodeView === 'all' && !viewingGlobal}
              onSelectNode={handleSelect}
              onProbeNode={probeJobs ? handleProbe : undefined}
              onShowPopover={showPopover}
              onHidePopover={hidePopover}
            />
          {/each}
        </div>
      {/if}
    {/if}

    {#if probingAll}
      <div
        class="probe-floating-pill"
        role="status"
        aria-live="polite"
        aria-label={probeProgress.total > 0
          ? `节点测速进度 ${probeProgress.done}/${probeProgress.total}`
          : '节点测速进行中'}
      >
        <LoaderCircle class="probe-floating-spinner animate-spin" />
        <span class="probe-floating-text">
          {probeProgress.total > 0 ? `测速 ${probeProgress.done}/${probeProgress.total}` : '测速中'}
        </span>
        {#if probeJobs}
          <Button
            variant="ghost"
            size="icon-xs"
            class="probe-floating-stop"
            onclick={() => handleStopProbes(batchProbeJobs)}
            disabled={stoppingProbes}
            aria-label={stoppingProbes ? '正在停止节点测速' : '停止批量测速'}
            title="停止测速"
          >
            {#if stoppingProbes}
              <LoaderCircle class="size-3 animate-spin" />
            {:else}
              <Square class="size-3" />
            {/if}
          </Button>
        {/if}
      </div>
    {/if}

  </div>
</div>

{/if}

{#if popover}
  <div
    bind:this={popoverElement}
    use:portal
    class="popover-anchor"
    style={popoverStyle()}
    onmouseenter={keepPopover}
    onmouseleave={() => hidePopover()}
    role="tooltip"
  >
    {#key popover.node.id}
      <NodesDelayPopover node={liveCard ?? popover.node} hist={popoverHistory} now={observationNow} />
    {/key}
  </div>
{/if}

<style>
  .location-notice { flex-shrink:0; padding:12px; margin:8px 12px; border:1px solid var(--border); border-radius:9px; overflow-wrap:anywhere; }
  .location-notice p { font-size:.875rem; color:var(--muted-foreground); }
  /* Root layout */
  .nodes-root {
    flex: 1;
    display: flex;
    gap: 0;
    background: var(--card);
    border: 1px solid var(--border);
    border-radius: 10px;
    overflow: hidden;
    min-height: 0;
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.04);
  }

  /* Node panel */
  .node-panel {
    container-type: inline-size;
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    position: relative;
  }

  .endpoint-note.decision-note { font-size: 12px; color: var(--foreground); overflow-wrap: anywhere; max-height: 8rem; overflow: auto; flex-shrink: 0; }
  .decision-note summary { cursor: pointer; }
  .has-floating-probe {
    padding-bottom: 58px !important;
  }

  .probe-floating-pill {
    position: absolute;
    right: 16px;
    bottom: 14px;
    z-index: 20;
    display: inline-flex;
    align-items: center;
    gap: 7px;
    height: 32px;
    padding: 0 6px 0 11px;
    border-radius: 999px;
    border: 1px solid color-mix(in srgb, var(--ring) 28%, var(--border));
    background: color-mix(in srgb, var(--popover) 94%, transparent);
    backdrop-filter: blur(10px);
    box-shadow: 0 4px 14px rgba(15, 23, 42, 0.12);
    color: var(--foreground);
  }

  :global(.dark) .probe-floating-pill {
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.42);
  }

  :global(.probe-floating-spinner) {
    width: 13px;
    height: 13px;
    color: var(--primary);
    flex: none;
  }

  .probe-floating-text {
    font-family: var(--font-mono);
    font-size: 11.5px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  :global(.probe-floating-stop) {
    border-radius: 999px;
    color: var(--muted-foreground);
  }

  :global(.probe-floating-stop:hover:not(:disabled)) {
    color: var(--destructive);
  }
  .endpoint-note {
    padding: 8px 12px;
    font-size: 11px;
    line-height: 1.5;
    color: var(--muted-foreground);
    border-bottom: 1px solid var(--border);
  }

  /* Empty state */
  .node-empty {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 24px;
  }

  .empty-icon {
    color: var(--muted-foreground);
    opacity: 0.65;
  }

  .empty-text {
    font-size: 13px;
    font-weight: 500;
    color: var(--foreground);
  }

  .empty-hint {
    font-size: 12px;
    line-height: 1.5;
    color: var(--muted-foreground);
    max-width: 300px;
    text-align: center;
  }

  .node-action-error { color:var(--destructive); padding:8px 12px; font-size:12px; }

  /* List view */
  .node-list {
    padding: 4px 6px;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .node-list-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  /* Grid view */
  .node-grid {
    flex: 1;
    overflow-y: auto;
    min-height: 0;
    padding: 10px;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(168px, 1fr));
    gap: 10px;
    align-content: start;
  }

  /* Error bar */
  /* Popover anchor */
  .popover-anchor {
    position: fixed;
    width: max-content;
    max-width: calc(100vw - 16px);
    z-index: 9999;
    pointer-events: auto;
  }

  /* Responsive layout */
  @media (max-width: 700px) {
    .node-grid {
      grid-template-columns: repeat(auto-fill, minmax(min(100%, 168px), 1fr));
    }
  }

</style>
