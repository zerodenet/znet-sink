<script lang="ts">
	import {
		ArrowRight,
		ChevronRight,
		Layers,
		LoaderCircle,
		Plus,
		RefreshCw,
		Search,
		SlidersHorizontal,
		X,
		Zap,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import {
		createRulePolicyResolver,
		filterPolicyGroupCards,
		filterProjectedRules,
		formatRuleTypeLabel,
		projectPolicyGroupCards,
		resolveRuleEffectivePolicy,
		type MobileRulePolicy,
		type PolicyGroupCardProjection,
		type ProjectedRouteRule,
	} from '$lib/features/mobile-v2/rules-projection';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import PolicyGroupIcon from './PolicyGroupIcon.svelte';

	type RulesTabView = 'groups' | 'routes';
	type RulePolicyFilter = 'all' | MobileRulePolicy;

	const RULES_PAGE_SIZE = 100;

	let { routeKey = 0, onPickRule }: { routeKey?: number; onPickRule?: (id: string) => void } = $props();

	let activeView = $state<RulesTabView>('groups');
	let groupQuery = $state('');
	let routeQuery = $state('');
	let policyFilter = $state<RulePolicyFilter>('all');
	let visibleRouteCount = $state(RULES_PAGE_SIZE);
	let savedScrollTop = $state(0);
	let scrolled = $state(false);
	let scrollContainer = $state<HTMLDivElement | null>(null);
	let searchInputRef = $state<HTMLInputElement | null>(null);
	let hydratedRouteKey = $state<number | null>(null);
	let pendingScrollRestore = $state<number | null>(null);

	$effect(() => {
		if (hydratedRouteKey === routeKey) return;
		hydratedRouteKey = routeKey;
		const saved = mobileApp.getRulesViewState(routeKey);
		if (saved) {
			activeView = onPickRule ? 'routes' : saved.activeView;
			groupQuery = saved.groupQuery;
			routeQuery = saved.routeQuery;
			policyFilter = saved.policyFilter;
			visibleRouteCount = saved.visibleRouteCount;
			savedScrollTop = saved.scrollTop;
			scrolled = saved.scrollTop > 0;
			pendingScrollRestore = saved.scrollTop;
		} else {
			activeView = onPickRule ? 'routes' : 'groups';
			groupQuery = '';
			routeQuery = '';
			policyFilter = 'all';
			visibleRouteCount = RULES_PAGE_SIZE;
			savedScrollTop = 0;
			scrolled = false;
			pendingScrollRestore = null;
		}
	});

	$effect(() => {
		if (hydratedRouteKey !== routeKey) return;
		mobileApp.saveRulesViewState(routeKey, {
			activeView,
			groupQuery,
			routeQuery,
			policyFilter,
			visibleRouteCount,
			scrollTop: savedScrollTop,
		});
	});

	$effect(() => {
		if (pendingScrollRestore !== null && scrollContainer) {
			const top = pendingScrollRestore;
			pendingScrollRestore = null;
			scrollContainer.scrollTop = top;
			scrolled = top > 0;
		}
	});

	const projection = $derived(mobileApp.rulesProjection);

	const groupCards = $derived(
		activeView === 'groups'
			? projectPolicyGroupCards({
					groups: mobileApp.groups,
					nodes: mobileApp.visibleNodes,
					rulesProjection: projection,
					visibleMemberTagsForGroup: (group) => mobileApp.visibleGroupMemberTags(group),
					isGroupProbing: (name) => mobileApp.isGroupProbing(name),
					isNodeProbing: (tag) => mobileApp.isNodeProbing(tag),
				})
			: [],
	);

	const filteredGroupCards = $derived(
		activeView === 'groups' ? filterPolicyGroupCards(groupCards, groupQuery) : [],
	);

	const chips = $derived.by(() => {
		if (activeView !== 'routes') return [];
		const list: Array<{ id: RulePolicyFilter; label: string; count: number }> = [
			{ id: 'all', label: '全部', count: mobileApp.ruleCounts.total },
			{ id: 'auto', label: '代理', count: mobileApp.ruleCounts.auto },
			{ id: 'direct', label: '直连', count: mobileApp.ruleCounts.direct },
			{ id: 'reject', label: '拒绝', count: mobileApp.ruleCounts.reject },
		];
		if (mobileApp.ruleCounts.dns > 0) {
			list.push({ id: 'dns', label: 'DNS', count: mobileApp.ruleCounts.dns });
		}
		if (mobileApp.ruleCounts.other > 0) {
			list.push({ id: 'other', label: '其他', count: mobileApp.ruleCounts.other });
		}
		return list;
	});

	const filteredRules = $derived(
		activeView === 'routes'
			? filterProjectedRules(projection.explicitRules, policyFilter, routeQuery, mobileApp.groups)
			: [],
	);

	const visibleRules = $derived(
		activeView === 'routes' ? filteredRules.slice(0, visibleRouteCount) : [],
	);
	const visibleRuleRows = $derived.by(() => {
		if (activeView !== 'routes' || visibleRules.length === 0) return [];
		const resolvePolicy = createRulePolicyResolver(mobileApp.groups);
		return visibleRules.map((rule) => ({
			rule,
			resolved: resolvePolicy(rule),
		}));
	});
	const remainingRuleCount = $derived(Math.max(0, filteredRules.length - visibleRules.length));

	const resolvedFinalRule = $derived(
		activeView === 'routes' && projection.finalRule
			? resolveRuleEffectivePolicy(projection.finalRule, mobileApp.groups)
			: null,
	);

	const showFinalRuleCard = $derived.by(() => {
		if (activeView !== 'routes') return false;
		const finalRule = projection.finalRule;
		if (!finalRule) return false;
		return filterProjectedRules([finalRule], policyFilter, routeQuery, mobileApp.groups).length > 0;
	});

	const activeQuery = $derived(activeView === 'groups' ? groupQuery : routeQuery);
	const hasActiveConfig = $derived(
		mobileApp.demoMode || Boolean(mobileApp.explicitActiveProfile),
	);
	const probeTargetCount = $derived(mobileApp.visibleNodes.length);
	const probeDisabled = $derived(
		mobileApp.isProbeBusy || mobileApp.groups.length === 0 || probeTargetCount === 0,
	);

	function switchView(next: RulesTabView) {
		if (activeView === next) return;
		activeView = next;
		savedScrollTop = 0;
		scrolled = false;
		scrollContainer?.scrollTo({ top: 0 });
	}

	function setActiveQuery(value: string) {
		if (activeView === 'groups') {
			groupQuery = value;
		} else {
			routeQuery = value;
			visibleRouteCount = RULES_PAGE_SIZE;
		}
	}

	function clearActiveQuery() {
		setActiveQuery('');
		searchInputRef?.focus();
	}

	function selectPolicyFilter(next: RulePolicyFilter) {
		policyFilter = next;
		visibleRouteCount = RULES_PAGE_SIZE;
	}

	function policyColorClass(policy: MobileRulePolicy): string {
		if (policy === 'direct') return 'text-m-green-text';
		if (policy === 'reject') return 'text-m-red-text';
		if (policy === 'dns' || policy === 'other') return 'text-m-sub';
		return 'text-m-blue-text';
	}

	function policyBadgeClass(policy: MobileRulePolicy): string {
		if (policy === 'direct') {
			return 'bg-[color-mix(in_srgb,var(--m-green)_12%,var(--m-card))] text-m-green-text';
		}
		if (policy === 'reject') return 'bg-m-red-soft text-m-red-text';
		if (policy === 'dns' || policy === 'other') return 'bg-m-fill text-m-sub';
		return 'bg-m-blue-soft text-m-blue-text';
	}

	function activeChipTextClass(chipId: RulePolicyFilter): string {
		if (chipId === 'direct') return 'text-m-green-text';
		if (chipId === 'reject') return 'text-m-red-text';
		if (chipId === 'dns' || chipId === 'other') return 'text-m-text';
		return 'text-m-blue-text';
	}

	function isMonoRuleMatch(type: string): boolean {
		return type === 'DOMAIN-REGEX' || type === 'IP-CIDR' || type === 'SRC-IP-CIDR';
	}

	function selectedOutboundClass(card: PolicyGroupCardProjection): string {
		if (card.selectedKind === 'direct') return 'text-m-green-text';
		if (card.selectedKind === 'reject') return 'text-m-red-text';
		if (card.selectedKind === 'unset') return 'text-m-muted';
		return 'text-m-body';
	}

	function groupLatencyBadgeClass(card: PolicyGroupCardProjection): string {
		if (card.latencyTone === 'ok') {
			return 'bg-[color-mix(in_srgb,var(--m-green)_14%,var(--m-card))] text-m-green-text';
		}
		if (card.latencyTone === 'mid') {
			return 'bg-[color-mix(in_srgb,var(--m-amber)_16%,var(--m-card))] text-m-amber-text';
		}
		if (card.latencyTone === 'slow' || card.latencyTone === 'bad') {
			return 'bg-m-red-soft text-m-red-text';
		}
		return 'bg-m-fill text-m-muted';
	}

	function handleProbeAll() {
		if (probeDisabled) return;
		mobileApp.startNodeProbe();
	}

	function openRuleDetail(rule: ProjectedRouteRule) {
		if (onPickRule) {
			if (rule.policy !== 'reject') onPickRule(rule.id);
			return;
		}
		mobileNav.open('rule-detail', {
			ruleKey: rule.ruleKey,
			profileId: projection.profileId ?? '',
			snapshotRevision: projection.snapshotRevision,
		});
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<MobileSubHeader title={onPickRule ? '选择规则出口' : '规则'} {scrolled} />
	{#if onPickRule}
		<p class="px-4 pt-2 text-[13px] leading-[18px] text-m-sub">
			选择一条规则以预览其出口，不会修改规则或连接。
		</p>
	{/if}

	<div class="relative z-10 flex-none bg-m-bg transition-shadow duration-150 {scrolled ? 'shadow-[0_0.5px_0_var(--m-line)]' : ''}">
		<!-- Top Segmented View Switch -->
		<div class="px-4 pt-1 pb-2">
		<div
			role="group"
			aria-label="规则视图切换"
			class="grid grid-cols-2 rounded-full bg-m-seg p-1"
			data-rules-view-switch=""
		>
			<button
				data-slot="surface-button"
				data-rules-tab="groups"
				disabled={!!onPickRule}
				type="button"
				aria-pressed={activeView === 'groups'}
				onclick={() => switchView('groups')}
				class="inline-flex min-h-[38px] items-center justify-center gap-1 rounded-full px-3 text-[14px] leading-[20px] tracking-normal transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {activeView === 'groups'
					? 'bg-m-seg-active font-semibold text-m-blue-text shadow-(--m-chip-shadow)'
					: 'font-medium text-m-body active:opacity-75'}"
			>
				<span>分流策略</span>
				<span class="font-num tnum text-[13px] font-normal">({mobileApp.groups.length})</span>
			</button>
			<button
				data-slot="surface-button"
				data-rules-tab="routes"
				type="button"
				aria-pressed={activeView === 'routes'}
				onclick={() => switchView('routes')}
				class="inline-flex min-h-[38px] items-center justify-center gap-1 rounded-full px-3 text-[14px] leading-[20px] tracking-normal transition-colors focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {activeView === 'routes'
					? 'bg-m-seg-active font-semibold text-m-blue-text shadow-(--m-chip-shadow)'
					: 'font-medium text-m-body active:opacity-75'}"
			>
				<span>路由规则</span>
				<span class="font-num tnum text-[13px] font-normal">({projection.explicitRuleCount})</span>
			</button>
		</div>
	</div>

	<!-- Compact Toolbar: Search + (Groups View) One-Tap Probe -->
	<div class="flex flex-none items-center gap-2 px-4 pb-2">
		<div class="relative min-w-0 flex-1">
			<Search
				size={15}
				strokeWidth={2}
				class="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-m-muted"
				aria-hidden="true"
			/>
			<Input
				bind:ref={searchInputRef}
				type="search"
				value={activeQuery}
				oninput={(e) => setActiveQuery(e.currentTarget.value)}
				placeholder={activeView === 'groups'
					? '搜索策略组、当前出站或类型'
					: '搜索域名、IP、规则集或目标策略'}
				aria-label={activeView === 'groups' ? '搜索分流策略组' : '搜索路由规则'}
				class="h-11 rounded-[var(--m-r-inner)] border-0 bg-m-card pl-9 pr-10 text-[15px] leading-[20px] font-normal tracking-normal text-m-text shadow-(--m-card-shadow) placeholder:text-m-placeholder focus-visible:border-transparent focus-visible:shadow-(--m-card-active-ring) focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue"
			/>
			{#if activeQuery.length > 0}
				<button
					data-slot="surface-button"
					type="button"
					aria-label="清空搜索"
					onclick={clearActiveQuery}
					class="absolute top-1/2 right-0 grid size-11 -translate-y-1/2 place-items-center rounded-full text-m-muted focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					<span class="grid size-6 place-items-center rounded-full active:bg-m-fill" aria-hidden="true">
						<X size={15} strokeWidth={2} />
					</span>
				</button>
			{/if}
		</div>

		{#if activeView === 'groups'}
			<button
				data-slot="surface-button"
				data-rules-probe-all=""
				type="button"
				disabled={probeDisabled}
				aria-busy={mobileApp.isProbeBusy}
				aria-label={mobileApp.isProbeBusy
					? '测速中'
					: `测速全部节点（${probeTargetCount} 个）`}
				onclick={handleProbeAll}
				class="grid size-11 flex-none place-items-center rounded-[var(--m-r-inner)] bg-m-card text-m-blue shadow-(--m-card-shadow) transition-colors active:bg-m-fill disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg disabled:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				{#if mobileApp.isProbeBusy}
					<LoaderCircle size={18} strokeWidth={2.1} class="animate-spin" aria-hidden="true" />
				{:else}
					<Zap size={19} strokeWidth={1.9} aria-hidden="true" />
				{/if}
			</button>
		{/if}
	</div>

	<!-- Policy Filter Chips (Routes View) -->
	{#if activeView === 'routes'}
		<div
			role="group"
			aria-label="按分流动作筛选规则"
			class="flex flex-wrap items-center gap-x-1.5 gap-y-3 px-4 pt-0.5 pb-2"
		>
			{#each chips as chip (chip.id)}
				{@const active = policyFilter === chip.id}
				<button
					data-slot="surface-button"
					data-mobile-compact=""
					type="button"
					aria-pressed={active}
					onclick={() => selectPolicyFilter(chip.id)}
					class="relative inline-flex h-[32px] items-center gap-1 rounded-full px-3 text-[14px] leading-[20px] tracking-normal transition-colors after:absolute after:-inset-y-1.5 after:inset-x-0 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {active
						? `bg-m-seg-active font-medium shadow-(--m-chip-shadow) ${activeChipTextClass(chip.id)}`
						: 'bg-m-seg font-normal text-m-body active:opacity-80'}"
				>
					<span>{chip.label}</span>
					<span class="font-num tnum">{chip.count}</span>
				</button>
			{/each}
		</div>
	{/if}
	</div>

	<!-- Scroll Body -->
	<div
		bind:this={scrollContainer}
		onscroll={(e) => {
			savedScrollTop = e.currentTarget.scrollTop;
			scrolled = savedScrollTop > 0;
		}}
		class="min-h-0 flex-1 overflow-y-auto [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]"
	>
		{#if activeView === 'groups'}
			<!-- View 1: Policy Group 2-Column Card Grid -->
			{#if mobileApp.rulesLoadState === 'loading' && mobileApp.profiles.length === 0 && groupCards.length === 0}
				<Card variant="mobile" class="mx-4 mt-1 items-center px-6 py-10 text-center">
					<LoaderCircle size={22} strokeWidth={2} class="animate-spin text-m-blue" aria-hidden="true" />
					<p class="mt-3 text-[14px] leading-[20px] font-medium text-m-sub">
						正在读取分流策略组…
					</p>
				</Card>
			{:else if mobileApp.profiles.length === 0}
				<Card variant="mobile" class="mx-4 mt-1 items-center px-6 py-10 text-center">
					<span
						class="grid size-12 place-items-center rounded-2xl bg-m-blue-soft text-m-blue"
						aria-hidden="true"
					>
						<Layers size={22} strokeWidth={1.75} />
					</span>
					<h2 class="mt-3 text-[16px] leading-[22px] font-semibold tracking-normal text-m-text">
						暂未导入配置
					</h2>
					<p class="mt-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						导入远程订阅或本地配置文件后，配置中的分流策略组将在此展示。
					</p>
					<button
						data-slot="surface-button"
						type="button"
						onclick={() => mobileNav.openProfileAddSheet('remote')}
						class="mt-5 inline-flex h-[46px] items-center justify-center gap-1.5 rounded-[var(--m-r-cta)] bg-m-accent-solid px-5 text-[15px] leading-[20px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						<Plus size={17} strokeWidth={2} aria-hidden="true" />
						<span>添加配置</span>
					</button>
				</Card>
			{:else if !hasActiveConfig}
				<Card variant="mobile" class="mx-4 mt-1 items-center px-6 py-9 text-center">
					<span
						class="grid size-11 place-items-center rounded-2xl bg-m-blue-soft text-m-blue"
						aria-hidden="true"
					>
						<Layers size={20} strokeWidth={1.8} />
					</span>
					<h2 class="mt-3 text-[16px] leading-[22px] font-semibold tracking-normal text-m-text">
						尚无启用配置
					</h2>
					<p class="mt-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						请先在已导入的配置中选择并启用一份配置，再查看其分流策略组。
					</p>
					<button
						data-slot="surface-button"
						type="button"
						onclick={() => mobileNav.openSheet({ kind: 'profile-switch' })}
						class="mt-4 inline-flex min-h-11 items-center justify-center rounded-full bg-m-blue-soft px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						选择配置
					</button>
				</Card>
			{:else if groupCards.length === 0}
				<Card variant="mobile" class="mx-4 mt-1 items-center px-6 py-9 text-center">
					<span
						class="grid size-11 place-items-center rounded-2xl bg-m-fill text-m-sub"
						aria-hidden="true"
					>
						<SlidersHorizontal size={20} strokeWidth={1.8} />
					</span>
					<h2 class="mt-3 text-[16px] leading-[22px] font-semibold tracking-normal text-m-text">
						当前配置不含分流策略组
					</h2>
					<p class="mt-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						当前配置未定义独立策略组，可前往节点页直接切换出站节点。
					</p>
					<button
						data-slot="surface-button"
						type="button"
						onclick={() => mobileNav.selectTab('nodes')}
						class="mt-4 inline-flex min-h-11 items-center justify-center rounded-full bg-m-blue-soft px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						前往节点页
					</button>
				</Card>
			{:else if filteredGroupCards.length === 0}
				<Card variant="mobile" class="mx-4 mt-1 px-5 py-8 text-center">
					<p class="text-[15px] leading-[20px] font-medium text-m-text">未找到匹配的策略组</p>
					<p class="mt-1 text-[13px] leading-[18px] text-m-muted">
						可按策略组名称、当前出站或分组类型筛选。
					</p>
					<button
						data-slot="surface-button"
						type="button"
						onclick={clearActiveQuery}
						class="mt-3 inline-flex min-h-11 items-center justify-center rounded-full bg-m-fill px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						清空搜索
					</button>
				</Card>
			{:else}
				{#if mobileApp.isProbeBusy}
					<div
						role="status"
						class="flex items-center gap-1.5 px-8 pb-2 text-[12px] leading-[17px] font-medium text-m-blue-text"
					>
						<LoaderCircle size={12} strokeWidth={2.2} class="animate-spin" aria-hidden="true" />
						<span>正在测速全部节点（{probeTargetCount} 个）…</span>
					</div>
				{:else if projection.sourceKind === 'demo'}
					<div class="px-8 pb-1.5 text-[12px] leading-[17px] font-normal text-m-muted">
						演示数据 · 当前展示交互示例策略组
					</div>
				{/if}

				<div
					data-rules-policy-grid=""
					class="grid grid-cols-2 gap-2.5 px-4 pt-2"
				>
					{#each filteredGroupCards as card (card.name)}
						<button
							data-slot="surface-button"
							data-policy-group-card={card.name}
							data-primary-exit={card.isPrimaryExit ? 'true' : undefined}
							type="button"
							onclick={() => mobileNav.open('group-detail', { group: card.name })}
							class="flex min-h-[100px] w-full min-w-0 flex-col items-stretch justify-between gap-2.5 overflow-hidden rounded-[var(--m-r-card)] bg-m-card p-3 text-left shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							<!-- Top: Group Title & Kind/Linkage + Right-Pinned Semantic Icon -->
							<div class="flex w-full min-w-0 items-start justify-between gap-2">
								<div class="min-w-0 flex-1">
									<div class="flex min-w-0 items-center gap-1.5">
										<span class="min-w-0 truncate text-[15px] leading-[20px] font-semibold tracking-[-0.01em] text-m-text">
											{card.displayName}
										</span>
										{#if card.isPrimaryExit}
											<span
												data-primary-exit-badge=""
												class="inline-flex flex-none items-center rounded-[5px] bg-m-blue-soft px-1.5 py-0.5 text-[10px] leading-[12px] font-semibold text-m-blue-text"
											>
												主出口
											</span>
										{/if}
									</div>
									<div class="font-num tnum mt-0.5 truncate text-[12px] leading-[16px] font-normal text-m-muted">
										{#if card.isPrimaryExit && card.impact.cardHint}
											{card.kindLabel} · {card.impact.cardHint}
										{:else}
											{card.kindLabel} · {card.memberSummary}
										{/if}
									</div>
								</div>
								<PolicyGroupIcon name={card.name} icon={card.icon} size={34} />
							</div>

							<!-- Bottom: Current Outbound + Right-Pinned Real Latency Badge (hidden when unprobed or direct/reject) -->
							<div class="flex w-full min-w-0 items-center justify-between gap-1.5 pt-0.5">
								<span class="flex min-w-0 flex-1 items-center gap-1">
									<ArrowRight
										size={12}
										strokeWidth={2.1}
										class="flex-none text-m-muted"
										aria-hidden="true"
									/>
									<span class="truncate text-[12px] leading-[16px] font-medium {selectedOutboundClass(card)}">
										{card.selectedLabel}
									</span>
								</span>

								{#if card.probing}
									<span
										data-group-card-probing="true"
										class="inline-flex flex-none items-center gap-1 rounded-[7px] bg-m-blue-soft px-1.5 py-0.5 text-[11px] leading-[14px] font-medium text-m-blue-text"
									>
										<LoaderCircle size={10} strokeWidth={2.2} class="animate-spin" aria-hidden="true" />
										<span>测速中</span>
									</span>
								{:else if card.latencyText}
									<span
										class="font-num tnum inline-flex flex-none items-center rounded-[7px] px-1.5 py-0.5 text-[12px] leading-[15px] font-semibold {groupLatencyBadgeClass(card)}"
									>
										{card.latencyText}
									</span>
								{/if}
							</div>
						</button>
					{/each}
				</div>
			{/if}
		{:else}
			<!-- View 2: Active-Profile Route Rules -->
			{#if mobileApp.rulesLoadState === 'loading' && projection.rules.length === 0}
				<Card variant="mobile" class="mx-4 items-center px-6 py-10 text-center">
					<LoaderCircle size={22} strokeWidth={2} class="animate-spin text-m-blue" aria-hidden="true" />
					<p class="mt-3 text-[14px] leading-[20px] font-medium text-m-sub">
						正在读取当前配置中的规则…
					</p>
				</Card>
			{:else if mobileApp.rulesLoadError}
				<Card variant="mobile" class="mx-4 px-5 py-7 text-center">
					<p class="text-[15px] leading-[20px] font-semibold text-m-text">读取路由规则失败</p>
					<p class="mt-1.5 text-[13px] leading-[18px] text-m-muted">
						{mobileApp.rulesLoadError}
					</p>
					<button
						data-slot="surface-button"
						type="button"
						disabled={mobileApp.loading}
						aria-busy={mobileApp.loading}
						onclick={() => void mobileApp.refreshAll()}
						class="mt-4 inline-flex min-h-11 items-center justify-center gap-1.5 rounded-full bg-m-blue-soft px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg disabled:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						<RefreshCw
							size={15}
							strokeWidth={2}
							class={mobileApp.loading ? 'animate-spin' : ''}
							aria-hidden="true"
						/>
						<span>{mobileApp.loading ? '重试中…' : '重试'}</span>
					</button>
				</Card>
			{:else if projection.sourceKind === 'no-active-profile'}
				<Card variant="mobile" class="mx-4 items-center px-5 py-8 text-center">
					<p class="text-[15px] leading-[20px] font-semibold text-m-text">
						{projection.hasAnyProfile ? '尚无启用配置' : '暂未导入配置'}
					</p>
					<p class="mt-1.5 text-[13px] leading-[18px] text-m-muted">
						{projection.hasAnyProfile
							? '请先选择并启用一份配置，再查看当前配置中的路由规则。'
							: '导入并启用配置后，可在此查看当前配置中的路由规则。'}
					</p>
					{#if projection.hasAnyProfile}
						<button
							data-slot="surface-button"
							type="button"
							onclick={() => mobileNav.openSheet({ kind: 'profile-switch' })}
							class="mt-4 inline-flex min-h-11 items-center justify-center rounded-full bg-m-blue-soft px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							选择配置
						</button>
					{:else}
						<button
							data-slot="surface-button"
							type="button"
							onclick={() => mobileNav.openProfileAddSheet('remote')}
							class="mt-4 inline-flex min-h-11 items-center justify-center gap-1.5 rounded-full bg-m-blue-soft px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							<Plus size={15} strokeWidth={2} aria-hidden="true" />
							<span>添加配置</span>
						</button>
					{/if}
				</Card>
			{:else if projection.sourceKind === 'profile-unreadable'}
				<Card variant="mobile" class="mx-4 px-5 py-7 text-center">
					<p class="text-[15px] leading-[20px] font-semibold text-m-text">
						无法读取当前配置内容
					</p>
					<p class="mt-1.5 text-[13px] leading-[18px] text-m-muted">
						配置「{projection.profileName ?? '当前配置'}」的规则内容缺失或无法解析，请重新加载或更新订阅。
					</p>
					<button
						data-slot="surface-button"
						type="button"
						disabled={mobileApp.loading}
						aria-busy={mobileApp.loading}
						onclick={() => void mobileApp.refreshAll()}
						class="mt-4 inline-flex min-h-11 items-center justify-center gap-1.5 rounded-full bg-m-blue-soft px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg disabled:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						<RefreshCw
							size={15}
							strokeWidth={2}
							class={mobileApp.loading ? 'animate-spin' : ''}
							aria-hidden="true"
						/>
						<span>{mobileApp.loading ? '重新加载中…' : '重新加载'}</span>
					</button>
				</Card>
			{:else if projection.sourceKind === 'preserve-rules-disabled' || projection.sourceKind === 'profile-empty-rules'}
				<Card variant="mobile" class="mx-4 px-5 py-6">
					<p class="text-[16px] leading-[22px] font-semibold text-m-text">
						{projection.sourceKind === 'preserve-rules-disabled'
							? '当前配置未保留订阅规则'
							: '当前配置未包含显式路由规则'}
					</p>
					<p class="mt-1.5 text-[13px] leading-[19px] text-m-muted">
						{#if projection.sourceKind === 'preserve-rules-disabled'}
							配置「{projection.profileName ?? '当前配置'}」已关闭「保留订阅规则」，订阅自带规则未写入该配置{#if projection.finalOutbound}，配置中的默认兜底出站为 {projection.finalOutbound}{/if}。
						{:else}
							配置「{projection.profileName ?? '当前配置'}」中没有显式路由规则条目{#if projection.finalOutbound}，配置中的默认兜底出站为 {projection.finalOutbound}{/if}。
						{/if}
					</p>
					{#if projection.sourceKind === 'preserve-rules-disabled' && projection.profileId}
						<button
							data-slot="surface-button"
							type="button"
							onclick={() =>
								mobileNav.open('profile-detail', { profileId: projection.profileId! })}
							class="mt-4 inline-flex min-h-11 items-center justify-center rounded-full bg-m-blue-soft px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							前往配置详情开启保留规则
						</button>
					{/if}
				</Card>

				{#if projection.finalRule && resolvedFinalRule}
					{@const finalRule = projection.finalRule}
					<div class="px-8 pt-5 pb-2 text-[12px] leading-[17px] font-medium text-m-sub">
						默认兜底
					</div>
					<Card variant="mobile" class="mx-4">
						<button
							data-slot="surface-button"
							type="button"
							disabled={!!onPickRule && finalRule.policy === 'reject'}
							onclick={() => openRuleDetail(finalRule)}
							class="flex min-h-[64px] w-full items-center gap-2.5 px-4 py-3 text-left transition-colors duration-150 active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						>
							<div class="min-w-0 flex-1">
								<div class="truncate text-[15px] leading-[21px] font-medium tracking-normal text-m-text">
									{finalRule.primaryMatch}
								</div>
								<div class="mt-1.5 flex min-w-0 items-center justify-between gap-2">
									<span class="min-w-0 truncate text-[12px] leading-[17px] font-normal text-m-muted">
										默认兜底 · 未命中显式规则时生效
									</span>
									<span
										data-rule-policy={resolvedFinalRule.effectivePolicy}
										class="inline-flex max-w-[54%] flex-none items-center rounded-[6px] px-2 py-[2px] text-[12px] leading-[16px] font-medium {policyBadgeClass(resolvedFinalRule.effectivePolicy)}"
									>
										<span class="truncate">{resolvedFinalRule.listOutboundLabel}</span>
									</span>
								</div>
							</div>
							<ChevronRight size={15} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
						</button>
					</Card>
				{/if}

				{#if projection.clientDefaultRuleSets.length > 0}
					<div class="px-8 pt-5 pb-2 text-[12px] leading-[17px] font-medium text-m-sub">
						客户端本地规则集资产
					</div>
					<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4">
						{#each projection.clientDefaultRuleSets as rs (rs.id)}
							<div class="m-divider-row flex min-h-[54px] items-center justify-between gap-3 px-4 py-2.5">
								<div class="min-w-0 flex-1">
									<div class="truncate text-[15px] leading-[20px] font-medium text-m-text">
										{rs.name}
									</div>
									<div class="font-num tnum mt-0.5 truncate text-[12px] leading-[17px] text-m-muted">
										{#if typeof rs.entryCount === 'number'}
											{rs.entryCount.toLocaleString('zh-CN')} 条目 · {rs.enabled ? '已启用' : '已停用'}
										{:else}
											条目数未知 · {rs.enabled ? '已启用' : '已停用'}
										{/if}
									</div>
								</div>
								<span class="flex-none text-[13px] leading-[18px] font-medium {policyColorClass(rs.policy)}">
									{rs.outbound}
								</span>
							</div>
						{/each}
					</Card>
				{/if}
			{:else if filteredRules.length === 0 && !showFinalRuleCard}
				<Card variant="mobile" class="mx-4 px-4 py-8 text-center">
					<p class="text-[15px] leading-[20px] font-normal tracking-normal text-m-muted">
						当前筛选下没有匹配的路由规则
					</p>
					{#if policyFilter !== 'all' || routeQuery.trim().length > 0}
						<button
							data-slot="surface-button"
							type="button"
							onclick={() => {
								policyFilter = 'all';
								routeQuery = '';
								visibleRouteCount = RULES_PAGE_SIZE;
								searchInputRef?.focus();
							}}
							class="mt-3 inline-flex min-h-11 items-center justify-center rounded-full bg-m-fill px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							重置筛选
						</button>
					{/if}
				</Card>
			{:else}
				{#if projection.profileName}
					<div class="font-num tnum px-8 pt-1.5 pb-2 text-[12px] leading-[17px] font-normal text-m-muted">
						当前配置：{projection.profileName}{#if projection.sourceKind === 'demo'} · 演示数据{/if}{#if visibleRules.length < filteredRules.length} · 已显示 {visibleRules.length} / {filteredRules.length} 条{/if}
					</div>
				{:else}
					<div class="h-1.5" aria-hidden="true"></div>
				{/if}

				{#if mobileApp.rulesLoadWarning}
					<div class="px-8 pb-2 text-[12px] leading-[17px] font-normal text-m-amber-text">
						{mobileApp.rulesLoadWarning}
					</div>
				{/if}

				{#if visibleRuleRows.length > 0}
					<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4" data-rules-route-list="">
						{#each visibleRuleRows as { rule, resolved } (rule.ruleKey)}
							<button
								data-slot="surface-button"
								data-route-rule-row={rule.order}
								type="button"
								disabled={!!onPickRule && rule.policy === 'reject'}
							onclick={() => openRuleDetail(rule)}
								class="m-divider-row flex min-h-[64px] w-full items-center gap-2.5 px-4 py-3 text-left transition-colors duration-150 active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
							>
								<div class="min-w-0 flex-1">
									<div
										class="truncate leading-[21px] font-medium text-m-text {isMonoRuleMatch(rule.type)
											? 'font-mono text-[14px]'
											: 'text-[15px] tracking-[-0.005em]'}"
									>
										{rule.primaryMatch}
									</div>
									<div class="mt-1.5 flex min-w-0 items-center justify-between gap-2">
										<div class="font-num tnum flex min-w-0 items-center gap-1 truncate text-[12px] leading-[17px] font-normal text-m-muted">
											<span class="flex-none">#{rule.order}</span>
											<span aria-hidden="true" class="flex-none opacity-60">·</span>
											<span class="truncate {rule.diagnostic ? 'font-medium text-m-red-text' : ''}">
												{formatRuleTypeLabel(rule.type)}
											</span>
											{#if rule.diagnostic}
												<span aria-hidden="true" class="flex-none opacity-60">·</span>
												<span class="flex-none font-medium text-m-red-text">异常</span>
											{:else if rule.type === 'RULE-SET' && rule.ruleSetRefs && rule.ruleSetRefs.length > 1}
												<span aria-hidden="true" class="flex-none opacity-60">·</span>
												<span class="flex-none">{rule.ruleSetRefs.length} 个规则集</span>
											{:else if rule.type === 'RULE-SET' && typeof rule.ruleSetEntryCount === 'number'}
												<span aria-hidden="true" class="flex-none opacity-60">·</span>
												<span class="flex-none">{rule.ruleSetEntryCount.toLocaleString('zh-CN')} 条目</span>
											{:else if rule.valueCount > 1}
												<span aria-hidden="true" class="flex-none opacity-60">·</span>
												<span class="flex-none">共 {rule.valueCount} 项</span>
											{/if}
										</div>
										<span
											data-rule-policy={resolved.effectivePolicy}
											class="inline-flex max-w-[58%] flex-none items-center rounded-[6px] px-2 py-[2px] text-[12px] leading-[16px] font-medium {policyBadgeClass(resolved.effectivePolicy)}"
										>
											<span class="truncate">{resolved.listOutboundLabel}</span>
										</span>
									</div>
								</div>
								<ChevronRight size={15} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
							</button>
						{/each}
					</Card>
				{/if}

				{#if remainingRuleCount > 0}
					<div class="mx-4 mt-2.5 flex items-center justify-center gap-2">
						<button
							data-slot="surface-button"
							data-rules-load-more=""
							type="button"
							onclick={() => (visibleRouteCount += RULES_PAGE_SIZE)}
							class="font-num tnum inline-flex min-h-11 flex-1 items-center justify-center rounded-[var(--m-r-inner)] bg-m-card px-4 text-[14px] leading-[20px] font-medium text-m-blue-text shadow-(--m-card-shadow) active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							显示更多（剩余 {remainingRuleCount} 条）
						</button>
					</div>
				{/if}

				{#if showFinalRuleCard && projection.finalRule && resolvedFinalRule}
					{@const finalRule = projection.finalRule}
					<div class="px-8 pt-4 pb-1.5 text-[12px] leading-[17px] font-medium text-m-sub">
						默认兜底
					</div>
					<Card variant="mobile" class="mx-4" data-rules-final-card="">
						<button
							data-slot="surface-button"
							type="button"
							disabled={!!onPickRule && finalRule.policy === 'reject'}
							onclick={() => openRuleDetail(finalRule)}
							class="flex min-h-[64px] w-full items-center gap-2.5 px-4 py-3 text-left transition-colors duration-150 active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						>
							<div class="min-w-0 flex-1">
								<div class="truncate text-[15px] leading-[21px] font-medium tracking-normal text-m-text">
									{finalRule.primaryMatch}
								</div>
								<div class="mt-1.5 flex min-w-0 items-center justify-between gap-2">
									<span class="min-w-0 truncate text-[12px] leading-[17px] font-normal text-m-muted">
										默认兜底 · 未命中显式规则时生效
									</span>
									<span
										data-rule-policy={resolvedFinalRule.effectivePolicy}
										class="inline-flex max-w-[54%] flex-none items-center rounded-[6px] px-2 py-[2px] text-[12px] leading-[16px] font-medium {policyBadgeClass(resolvedFinalRule.effectivePolicy)}"
									>
										<span class="truncate">{resolvedFinalRule.listOutboundLabel}</span>
									</span>
								</div>
							</div>
							<ChevronRight size={15} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
						</button>
					</Card>
				{/if}

				<p class="px-8 pt-3 text-[12px] leading-[17px] font-normal tracking-normal text-m-muted">
					以上为当前配置中的路由规则，按序号自上而下匹配。
				</p>
			{/if}
		{/if}
	</div>
</div>
