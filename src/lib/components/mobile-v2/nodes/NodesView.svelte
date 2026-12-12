<script lang="ts">
	import {
		ArrowUpDown,
		Check,
		ChevronDown,
		ChevronRight,
		ChevronUp,
		Ellipsis,
		Layers,
		LoaderCircle,
		Plus,
		Search,
		Zap,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import ProfileAvatar from '$lib/components/mobile-v2/shared/ProfileAvatar.svelte';
	import RefreshArrowIcon from '$lib/components/mobile-v2/icons/RefreshArrowIcon.svelte';
	import RegionBadge from '$lib/components/mobile-v2/shared/RegionBadge.svelte';
	import type {
		MobileNodeItem,
		MobilePolicyGroup,
		MobileProfileItem,
	} from '$lib/features/mobile-v2/demo-data';
	import {
		EN_BASE_COLLATOR,
		ZH_CN_COLLATOR,
		cleanNodeDisplayName,
		formatGroupKindLabel,
		formatLatencyText,
		formatProtocolSummary,
		formatRelativeUpdated,
		formatSubscriptionTraffic,
		latencyTone,
	} from '$lib/features/mobile-v2/helpers';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { mobileOnboarding } from '$lib/features/mobile-v2/onboarding.svelte';
	import { mobileApp, type NodeSortBy } from '$lib/features/mobile-v2/state.svelte';

	type Level3Member =
		| { kind: 'node'; tag: string; node: MobileNodeItem }
		| { kind: 'subgroup'; tag: string; subGroup: MobilePolicyGroup; selectedNode?: MobileNodeItem }
		| { kind: 'builtin'; tag: string };

	let activeTreeCollapsed = $state(false);
	let expandedGroups = $state<Record<string, boolean>>({});
	let showAllFlatNodes = $state(false);
	let scrolled = $state(false);

	const nodesByTag = $derived(new Map(mobileApp.visibleNodes.map((node) => [node.tag, node])));
	const groupsByName = $derived(new Map(mobileApp.groups.map((group) => [group.name, group])));

	const activeProfile = $derived(
		mobileApp.profiles.find((profile) => profile.active) ?? null,
	);
	const inactiveProfiles = $derived(
		mobileApp.profiles.filter((profile) => profile.id !== activeProfile?.id),
	);

	function isGroupExpanded(name: string, index: number): boolean {
		return expandedGroups[name] ?? index === 0;
	}

	function toggleGroup(name: string, index: number) {
		const current = isGroupExpanded(name, index);
		expandedGroups = { ...expandedGroups, [name]: !current };
	}

	// Ensure active profile card & first policy group are expanded during onboarding step 4/7 (node-select)
	$effect(() => {
		if (mobileOnboarding.activeTarget !== 'node-select') return;
		activeTreeCollapsed = false;
		const firstGroup = mobileApp.groups[0];
		if (firstGroup && expandedGroups[firstGroup.name] === false) {
			expandedGroups = { ...expandedGroups, [firstGroup.name]: true };
		}
	});

	function isReachable(node: MobileNodeItem): boolean {
		return (
			node.alive !== false &&
			typeof node.delayMs === 'number' &&
			Number.isFinite(node.delayMs) &&
			node.delayMs > 0
		);
	}

	function sortNodes(list: MobileNodeItem[], sortBy: NodeSortBy): MobileNodeItem[] {
		if (list.length <= 1) return [...list];
		const keyed = list.map((node) => ({
			node,
			cleanName: cleanNodeDisplayName(node.tag),
			reachable: isReachable(node),
		}));
		if (sortBy === 'name') {
			keyed.sort((a, b) => ZH_CN_COLLATOR.compare(a.cleanName, b.cleanName));
		} else if (sortBy === 'protocol') {
			keyed.sort(
				(a, b) =>
					EN_BASE_COLLATOR.compare(a.node.protocol, b.node.protocol) ||
					ZH_CN_COLLATOR.compare(a.cleanName, b.cleanName),
			);
		} else {
			keyed.sort((a, b) => {
				if (a.reachable && b.reachable) {
					return (
						(a.node.delayMs as number) - (b.node.delayMs as number) ||
						ZH_CN_COLLATOR.compare(a.cleanName, b.cleanName)
					);
				}
				if (a.reachable) return -1;
				if (b.reachable) return 1;
				return ZH_CN_COLLATOR.compare(a.cleanName, b.cleanName);
			});
		}
		return keyed.map((entry) => entry.node);
	}

	function resolveGroupSelectedNode(
		group: MobilePolicyGroup,
		visited = new Set<string>(),
	): MobileNodeItem | undefined {
		if (visited.has(group.name)) return undefined;
		visited.add(group.name);
		if (!group.selected) return undefined;
		const direct = nodesByTag.get(group.selected);
		if (direct) return direct;
		const nested = groupsByName.get(group.selected);
		if (nested) return resolveGroupSelectedNode(nested, visited);
		return undefined;
	}

	function getLevel3Members(group: MobilePolicyGroup): Level3Member[] {
		const leafNodes: MobileNodeItem[] = [];
		const nonLeafMembers: Level3Member[] = [];
		const seen = new Set<string>();

		for (const tag of mobileApp.visibleGroupMemberTags(group)) {
			if (seen.has(tag)) continue;
			seen.add(tag);
			const node = nodesByTag.get(tag);
			if (node) {
				leafNodes.push(node);
				continue;
			}
			const subGroup = groupsByName.get(tag);
			if (subGroup) {
				nonLeafMembers.push({
					kind: 'subgroup',
					tag,
					subGroup,
					selectedNode: resolveGroupSelectedNode(subGroup),
				});
				continue;
			}
			nonLeafMembers.push({ kind: 'builtin', tag });
		}

		const sortedLeafs = sortNodes(leafNodes, mobileApp.nodeSort).map<Level3Member>((node) => ({
			kind: 'node',
			tag: node.tag,
			node,
		}));
		return [...nonLeafMembers, ...sortedLeafs];
	}

	function pickPreviewMembers(members: Level3Member[], selectedTag: string, limit = 6): Level3Member[] {
		if (members.length <= limit) return members;
		const head = members.slice(0, limit);
		if (!selectedTag || head.some((item) => item.tag === selectedTag)) {
			return head;
		}
		const selectedItem = members.find((item) => item.tag === selectedTag);
		if (!selectedItem) return head;
		return [selectedItem, ...head.slice(0, limit - 1)];
	}

	function latencyColorClass(delayMs: number | null | undefined, alive?: boolean): string {
		const tone = latencyTone(delayMs, alive);
		if (tone === 'ok') return 'text-m-green-text';
		if (tone === 'mid') return 'text-m-amber-text';
		if (tone === 'slow') return 'text-m-red-text';
		if (alive === false || (typeof delayMs === 'number' && delayMs < 0)) {
			return 'text-m-red-text';
		}
		return 'text-m-muted';
	}

	function formatProfileTimestamp(profile: MobileProfileItem): string {
		const base = formatRelativeUpdated(profile.updatedAtMs);
		if (profile.kind === 'local') {
			if (base === '未更新') return '本地导入';
			return base.replace(/更新$/, '导入');
		}
		return base;
	}

	function resolveNodeTotal(profile: MobileProfileItem): number {
		if (profile.active && mobileApp.visibleNodes.length > 0) {
			if (mobileApp.autoHideTimeoutNodesActive) return mobileApp.visibleNodes.length;
			return Math.max(profile.nodeCount, mobileApp.visibleNodes.length);
		}
		return profile.nodeCount;
	}

	async function handleSelectProfile(profileId: string) {
		if (mobileApp.isSwitchingProfile) return;
		activeTreeCollapsed = false;
		showAllFlatNodes = false;
		await mobileApp.selectProfile(profileId);
	}

	async function handleUpdateProfile(profile: MobileProfileItem) {
		if (profile.kind !== 'subscription' || mobileApp.isUpdatingProfile(profile.id)) return;
		await mobileApp.updateProfileSubscription(profile.id);
	}

	const fallbackNodes = $derived(sortNodes(mobileApp.visibleNodes, mobileApp.nodeSort));
	const visibleFlatNodes = $derived(
		showAllFlatNodes || fallbackNodes.length <= 6
			? fallbackNodes
			: fallbackNodes.slice(0, 6),
	);
	const sortSubtitleLabel = $derived(
		mobileApp.nodeSort === 'name'
			? '按名称排序'
			: mobileApp.nodeSort === 'protocol'
				? '按协议排序'
				: '',
	);
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<header
		class="relative z-10 shrink-0 bg-m-bg px-4 pt-[env(safe-area-inset-top,0px)] transition-shadow duration-150 {scrolled
			? 'shadow-[0_0.5px_0_var(--m-line)]'
			: ''}"
	>
		<div class="relative flex h-[48px] items-center justify-end">
			<h1 class="pointer-events-none absolute left-1/2 -translate-x-1/2 truncate text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">节点</h1>

			<div class="z-10 flex h-8 shrink-0 items-center">
				<div class="flex h-8 flex-none items-center rounded-full bg-m-card px-0.5 text-m-blue shadow-(--m-chip-shadow)">
					<button
						data-slot="surface-button"
						data-mobile-compact=""
						data-tour-target="node-probe"
						type="button"
						disabled={mobileApp.isProbeBusy}
						aria-busy={mobileApp.isProbeBusy}
						aria-label={mobileApp.isProbeBusy ? '测速中' : '全部测速'}
						class="relative grid h-8 w-8 place-items-center rounded-full text-m-blue after:absolute after:-inset-y-1.5 after:-inset-x-0.5 after:content-[''] active:bg-m-fill disabled:cursor-not-allowed disabled:text-m-disabled-fg disabled:opacity-50 disabled:active:bg-transparent focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => {
							if (mobileApp.isProbeBusy) return;
							mobileApp.startNodeProbe();
						}}
					>
						<span
							class="grid size-[26px] place-items-center rounded-full {mobileApp.isProbeBusy
								? 'bg-m-disabled-bg text-m-disabled-fg'
								: ''}"
							aria-hidden="true"
						>
							<Zap
								size={20}
								strokeWidth={1.75}
							/>
						</span>
					</button>
					<button
						data-slot="surface-button"
						data-mobile-compact=""
						type="button"
						aria-label="节点排序"
						aria-pressed={mobileApp.nodeSort !== 'latency'}
						class="relative grid h-8 w-8 place-items-center rounded-full text-m-blue after:absolute after:-inset-y-1.5 after:-inset-x-0.5 after:content-[''] active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => mobileNav.openSheet({ kind: 'node-sort' })}
					>
						<span
							class="grid size-[26px] place-items-center rounded-full {mobileApp.nodeSort !== 'latency'
								? 'bg-m-blue-soft text-m-blue'
								: ''}"
							aria-hidden="true"
						>
							<ArrowUpDown size={20} strokeWidth={1.75} />
						</span>
					</button>
					<button
						data-slot="surface-button"
						data-mobile-compact=""
						type="button"
						aria-label="搜索节点"
						class="relative grid h-8 w-8 place-items-center rounded-full text-m-blue after:absolute after:-inset-y-1.5 after:-inset-x-0.5 after:content-[''] active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => mobileNav.open('node-search')}
					>
						<Search size={20} strokeWidth={1.75} aria-hidden="true" />
					</button>
					<button
						data-slot="surface-button"
						data-mobile-compact=""
						type="button"
						aria-label="添加配置"
						class="relative grid h-8 w-8 place-items-center rounded-full text-m-blue after:absolute after:-inset-y-1.5 after:-inset-x-0.5 after:content-[''] active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => mobileNav.openProfileAddSheet('remote')}
					>
						<Plus size={20} strokeWidth={1.75} aria-hidden="true" />
					</button>
				</div>
			</div>
		</div>
		{#if sortSubtitleLabel}
			<p class="pb-1.5 text-center text-[12px] leading-[17px] font-normal text-m-sub">
				{sortSubtitleLabel}
			</p>
		{/if}
	</header>

	<div
		onscroll={(e) => {
			scrolled = e.currentTarget.scrollTop > 0;
		}}
		class="min-h-0 flex-1 overflow-y-auto px-4 pt-2 pb-6 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
	>
		{#if mobileApp.profiles.length === 0}
			<!-- Clean Empty State -->
			<Card variant="mobile" class="mt-2 items-center px-6 py-10 text-center">
				<span
					class="grid size-12 place-items-center rounded-2xl bg-m-blue-soft text-m-blue"
					aria-hidden="true"
				>
					<Layers size={22} strokeWidth={1.75} />
				</span>
				<h2 class="mt-3 text-[17px] leading-[22px] font-semibold tracking-normal text-m-text">
					暂无已保存配置
				</h2>
				<p class="mt-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					添加远程订阅链接或本地配置文件后，策略组与节点将显示在这里。
				</p>
				<button
					data-slot="surface-button"
					type="button"
					class="mt-5 inline-flex h-[50px] items-center justify-center gap-1.5 rounded-[var(--m-r-cta)] bg-m-accent-solid px-6 text-[16px] leading-[22px] font-semibold tracking-normal text-white transition-transform duration-150 active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => mobileNav.openProfileAddSheet('remote')}
				>
					<Plus size={18} strokeWidth={1.75} aria-hidden="true" />
					<span>添加配置</span>
				</button>
			</Card>
		{:else}
			<div class="flex flex-col gap-3">
				<!-- Level 1: Active Profile Unified Tree Card -->
				{#if activeProfile}
					{@const isSubscription = activeProfile.kind === 'subscription'}
					{@const isUpdating = mobileApp.isUpdatingProfile(activeProfile.id)}
					{@const totalNodes = resolveNodeTotal(activeProfile)}
					{@const traffic = formatSubscriptionTraffic(activeProfile)}
					<section
						aria-label={`当前配置 ${activeProfile.name}`}
						class="overflow-hidden rounded-[var(--m-r-card)] bg-m-card shadow-(--m-card-current-shadow)"
					>
						<!-- Level 1 Header (faint blue wash + slim rounded accent capsule beside the avatar) -->
						<div class="m-current-head {activeTreeCollapsed ? '' : 'border-b-[0.5px] border-m-line'}">
							<div class="flex items-start gap-2 px-4 pt-3 {traffic ? 'pb-2' : 'pb-3'}">
								<button
									data-slot="surface-button"
									type="button"
									aria-expanded={!activeTreeCollapsed}
									aria-label={activeTreeCollapsed
										? `展开 ${activeProfile.name}`
										: `收起 ${activeProfile.name}`}
									class="flex min-h-[44px] min-w-0 flex-1 items-center gap-2.5 rounded-xl text-left transition-opacity duration-150 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
									onclick={() => (activeTreeCollapsed = !activeTreeCollapsed)}
								>
									<ProfileAvatar
										seed={activeProfile.id}
										siteIconDataUrl={activeProfile.siteIconDataUrl}
										size="md"
										active={true}
									/>
									<span class="min-w-0 flex-1">
										<span class="flex min-w-0 items-center gap-1.5">
											<span class="min-w-0 truncate text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">
												{activeProfile.name}
											</span>
											<span
												class="inline-flex h-[18px] flex-none items-center rounded-full bg-m-blue-soft px-2 text-[11px] leading-[14px] font-medium text-m-blue-text"
											>
												当前
											</span>
											{#if activeTreeCollapsed}
												<ChevronDown size={16} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
											{:else}
												<ChevronUp size={16} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
											{/if}
										</span>
										<span class="font-num tnum mt-0.5 block truncate text-[12px] leading-[17px] font-normal text-m-muted">
											{isSubscription ? '远程' : '本地'} · {totalNodes} 个节点 · {formatProfileTimestamp(activeProfile)}
										</span>
									</span>
								</button>

								<div class="-mt-1 -mr-1.5 flex flex-none items-center">
									{#if isSubscription}
										<button
											data-slot="surface-button"
											type="button"
											disabled={isUpdating}
											aria-busy={isUpdating}
											aria-label={`刷新订阅 ${activeProfile.name}`}
											class="grid size-11 place-items-center rounded-full text-m-blue transition-colors duration-150 active:bg-m-blue-soft/60 active:opacity-75 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg disabled:opacity-75 disabled:active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
											onclick={() => void handleUpdateProfile(activeProfile)}
										>
											<RefreshArrowIcon
												size={18}
												strokeWidth={1.75}
												class={isUpdating ? 'm-progress-spin' : ''}
												aria-hidden="true"
											/>
										</button>
									{/if}
									<button
										data-slot="surface-button"
										type="button"
										aria-label={`更多操作：${activeProfile.name}`}
										class="grid size-11 place-items-center rounded-full text-m-sub transition-opacity duration-150 active:bg-m-blue-soft/60 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
										onclick={() => mobileNav.openProfileMoreSheet(activeProfile.id)}
									>
										<Ellipsis size={20} strokeWidth={1.75} aria-hidden="true" />
									</button>
								</div>
							</div>

							<!-- Level 1 Traffic Progress Bar (strictly omitted if no traffic data) -->
							{#if traffic}
								<div class="px-4 pb-3">
									<div class="font-num tnum mb-1.5 flex items-center justify-between gap-2 text-[11px] leading-[14px] font-normal text-m-sub">
										<span class="truncate">{traffic.usageLabel}</span>
										{#if traffic.expireLabel}
											<span class="flex-none text-m-muted">{traffic.expireLabel}</span>
										{/if}
									</div>
									{#if traffic.clampedPercent !== null}
										<div class="h-[5px] w-full overflow-hidden rounded-full bg-m-fill">
											<div
												class="h-full rounded-full transition-[width] duration-200 {traffic.barColorClass}"
												style="width: {traffic.clampedPercent}%"
											></div>
										</div>
									{/if}
								</div>
							{/if}
						</div>

						<!-- Seamless Body Inside Same Card -->
						{#if !activeTreeCollapsed}
							{#if mobileApp.groups.length > 0}
								<!-- Level 2: Policy Groups (Max 3 Levels Hard Cap) -->
								<div class="m-divider-list m-divider-inset-text">
									{#each mobileApp.groups as group, index (group.name)}
										{@const expanded = isGroupExpanded(group.name, index)}
										{@const selectedNode = resolveGroupSelectedNode(group)}
										{@const groupProbing = mobileApp.isGroupProbing(group.name)}
										{@const groupMemberCount = mobileApp.visibleGroupMemberTags(group).length}
										{@const allMembers = expanded ? getLevel3Members(group) : []}
										{@const previewMembers = expanded ? pickPreviewMembers(allMembers, group.selected, 6) : []}
										<div
											class="m-divider-row"
											data-tour-target={index === 0 ? 'node-select' : undefined}
										>
											<div class="flex items-center justify-between gap-1 px-4 py-2">
												<button
													data-slot="surface-button"
													type="button"
													aria-expanded={expanded}
													aria-label={expanded ? `收起分组 ${group.name}` : `展开分组 ${group.name}`}
													class="flex min-h-[44px] min-w-0 flex-1 items-center gap-2.5 rounded-xl py-0.5 text-left active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
													onclick={() => toggleGroup(group.name, index)}
												>
													<span
														class="size-2 flex-none rounded-full transition-colors {expanded
															? 'bg-m-blue'
															: 'bg-m-dim'}"
														aria-hidden="true"
													></span>
													<span class="min-w-0 flex-1">
														<span class="flex items-center gap-1.5">
															<span class="truncate text-[16px] leading-[22px] font-medium tracking-normal text-m-text">
																{group.name}
															</span>
															<span class="font-num tnum inline-flex h-[18px] flex-none items-center rounded-full bg-m-fill px-2 text-[11px] leading-[14px] font-medium text-m-sub">
																{groupMemberCount} 个节点
															</span>
															<ChevronDown
																size={16}
																strokeWidth={2}
																class="flex-none text-m-muted transition-transform duration-150 {expanded ? 'rotate-180' : 'rotate-0'}"
																aria-hidden="true"
															/>
														</span>
														<span class="mt-0.5 flex items-center gap-1.5 text-[12px] leading-[17px] font-normal text-m-muted">
															<span class="truncate">
																{formatGroupKindLabel(group.kind)} · {group.selected
																	? `当前 ${cleanNodeDisplayName(group.selected)}`
																	: '点按展开选择'}
															</span>
															{#if groupProbing}
																<span class="flex-none text-[12px] leading-[17px] font-medium text-m-blue-text">
																	测速中
																</span>
															{:else if selectedNode}
																<span
																	class="font-num tnum flex-none text-[12px] leading-[17px] font-normal {latencyColorClass(selectedNode.delayMs, selectedNode.alive)}"
																>
																	{formatLatencyText(selectedNode.delayMs, selectedNode.alive, selectedNode.probeErrorKind)}
																</span>
															{/if}
														</span>
													</span>
												</button>

												<button
													data-slot="surface-button"
													type="button"
													aria-label={`查看分组详情 ${group.name}`}
													class="-mr-1.5 grid size-11 flex-none place-items-center rounded-full text-m-muted active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
													onclick={() => mobileNav.open('group-detail', { group: group.name })}
												>
													<ChevronRight size={18} strokeWidth={2} aria-hidden="true" />
												</button>
											</div>

											<!-- Level 3: Direct on White Card (N-01: no gray slot, 24px indent, concentric 12px selected row) -->
											{#if expanded}
												<div class="px-2 pb-2">
													{#if previewMembers.length === 0}
														<p class="px-4 py-3 text-center text-[12px] leading-[17px] font-normal text-m-muted">
															该策略组暂无可用成员
														</p>
													{:else}
														<div class="flex flex-col gap-0.5">
															{#each previewMembers as member (member.tag)}
																{@const isSelected = group.selected === member.tag}
																<button
																	data-slot="surface-button"
																	type="button"
																	disabled={mobileApp.isSelectingNode}
																	aria-pressed={isSelected}
																	class="flex min-h-[54px] w-full items-center gap-2.5 rounded-[var(--m-r-row)] pl-4 pr-3 py-2 text-left transition-colors active:opacity-75 disabled:cursor-not-allowed disabled:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue {isSelected
																		? 'bg-m-fill'
																		: ''}"
																	onclick={() => void mobileApp.selectNodeInGroup(group.name, member.tag)}
																>
																	<span class="grid w-4 flex-none place-items-center text-m-blue" aria-hidden="true">
																		{#if isSelected}
																			<Check size={16} strokeWidth={2} />
																		{/if}
																	</span>

																	{#if member.kind === 'node'}
																		<RegionBadge name={member.node.tag} size="sm" />
																		<span class="min-w-0 flex-1">
																			<span class="block truncate text-[16px] leading-[22px] font-medium text-m-text">
																				{cleanNodeDisplayName(member.node.tag)}
																			</span>
																			<span class="block truncate text-[13px] leading-[18px] font-normal text-m-sub">
																				{formatProtocolSummary(member.node.protocol, member.node.transport, member.node.security)}
																			</span>
																		</span>
																		{#if mobileApp.isNodeProbing(member.node.tag)}
																			<span
																				data-node-probing="true"
																				class="inline-flex flex-none items-center gap-1 text-[12px] leading-[17px] font-medium text-m-blue-text"
																			>
																				<LoaderCircle size={12} strokeWidth={2.2} class="animate-spin" aria-hidden="true" />
																				<span>测速中</span>
																			</span>
																		{:else}
																			<span
																				class="font-num tnum flex-none text-[13px] leading-[18px] font-normal {latencyColorClass(member.node.delayMs, member.node.alive)}"
																			>
																				{formatLatencyText(member.node.delayMs, member.node.alive, member.node.probeErrorKind)}
																			</span>
																		{/if}
																	{:else if member.kind === 'subgroup'}
																		<span
																			class="grid size-[34px] flex-none place-items-center rounded-[10px] bg-m-blue-soft text-m-blue"
																			aria-hidden="true"
																		>
																			<Layers size={16} strokeWidth={2} />
																		</span>
																		<span class="min-w-0 flex-1">
																			<span class="block truncate text-[16px] leading-[22px] font-medium text-m-text">
																				{member.subGroup.name}
																			</span>
																			<span class="block truncate text-[13px] leading-[18px] font-normal text-m-sub">
																				策略组 · {formatGroupKindLabel(member.subGroup.kind)}{member.subGroup.selected
																					? ` · ${cleanNodeDisplayName(member.subGroup.selected)}`
																					: ''}
																			</span>
																		</span>
																		{#if mobileApp.isGroupProbing(member.subGroup.name)}
																			<span
																				data-node-probing="true"
																				class="inline-flex flex-none items-center gap-1 text-[12px] leading-[17px] font-medium text-m-blue-text"
																			>
																				<LoaderCircle size={12} strokeWidth={2.2} class="animate-spin" aria-hidden="true" />
																				<span>测速中</span>
																			</span>
																		{:else if member.selectedNode}
																			<span
																				class="font-num tnum flex-none text-[13px] leading-[18px] font-normal {latencyColorClass(member.selectedNode.delayMs, member.selectedNode.alive)}"
																			>
																				{formatLatencyText(member.selectedNode.delayMs, member.selectedNode.alive, member.selectedNode.probeErrorKind)}
																			</span>
																		{:else}
																			<span class="font-num tnum flex-none text-[13px] leading-[18px] font-normal text-m-muted">
																				—
																			</span>
																		{/if}
																	{:else}
																		<RegionBadge name={member.tag} size="sm" />
																		<span class="min-w-0 flex-1 truncate text-[16px] leading-[22px] font-medium text-m-text">
																			{cleanNodeDisplayName(member.tag)}
																		</span>
																	{/if}
																</button>
															{/each}
														</div>

														{#if allMembers.length > 6}
															<button
																data-slot="surface-button"
																type="button"
																class="mt-1 flex min-h-[44px] w-full items-center justify-center gap-0.5 rounded-[var(--m-r-row)] text-[14px] leading-[20px] font-medium text-m-blue-text active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
																onclick={() => mobileNav.open('group-detail', { group: group.name })}
															>
																<span class="font-num tnum">查看全部 {allMembers.length} 个</span>
																<ChevronRight size={14} strokeWidth={2} aria-hidden="true" />
															</button>
														{/if}
													{/if}
												</div>
											{/if}
										</div>
									{/each}
								</div>
							{:else if fallbackNodes.length > 0}
								<!-- Auto-degraded 2-Level Flat Node List (No Policy Groups, Direct on White Card) -->
								<div class="px-2 py-2" data-tour-target="node-select">
									<div class="flex flex-col gap-0.5">
										{#each visibleFlatNodes as node (node.tag)}
											{@const isSelected = mobileApp.currentNode?.tag === node.tag}
											<button
												data-slot="surface-button"
												type="button"
												disabled={mobileApp.isSelectingNode}
												aria-pressed={isSelected}
												class="flex min-h-[54px] w-full items-center gap-2.5 rounded-[var(--m-r-row)] px-3 py-2 text-left transition-colors active:opacity-75 disabled:cursor-not-allowed disabled:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue {isSelected
													? 'bg-m-fill'
													: ''}"
												onclick={() =>
													void mobileApp.selectNodeInGroup(
														node.groups[0] ?? mobileApp.activeGroupName,
														node.tag,
													)}
											>
												<span class="grid w-4 flex-none place-items-center text-m-blue" aria-hidden="true">
													{#if isSelected}
														<Check size={16} strokeWidth={2} />
													{/if}
												</span>
												<RegionBadge name={node.tag} size="sm" />
												<span class="min-w-0 flex-1">
													<span class="block truncate text-[16px] leading-[22px] font-medium text-m-text">
														{cleanNodeDisplayName(node.tag)}
													</span>
													<span class="block truncate text-[13px] leading-[18px] font-normal text-m-sub">
														{formatProtocolSummary(node.protocol, node.transport, node.security)}
													</span>
												</span>
												{#if mobileApp.isNodeProbing(node.tag)}
													<span
														data-node-probing="true"
														class="inline-flex flex-none items-center gap-1 text-[12px] leading-[17px] font-medium text-m-blue-text"
													>
														<LoaderCircle size={12} strokeWidth={2.2} class="animate-spin" aria-hidden="true" />
														<span>测速中</span>
													</span>
												{:else}
													<span
														class="font-num tnum flex-none text-[13px] leading-[18px] font-normal {latencyColorClass(node.delayMs, node.alive)}"
													>
														{formatLatencyText(node.delayMs, node.alive, node.probeErrorKind)}
													</span>
												{/if}
											</button>
										{/each}
									</div>

									{#if fallbackNodes.length > 6}
										<button
											data-slot="surface-button"
											type="button"
											class="mt-1 flex min-h-[44px] w-full items-center justify-center gap-0.5 rounded-[var(--m-r-row)] text-[14px] leading-[20px] font-medium text-m-blue-text active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
											onclick={() => (showAllFlatNodes = !showAllFlatNodes)}
										>
											<span class="font-num tnum">
												{showAllFlatNodes ? '收起节点列表' : `查看全部 ${fallbackNodes.length} 个`}
											</span>
											{#if showAllFlatNodes}
												<ChevronUp size={14} strokeWidth={2} aria-hidden="true" />
											{:else}
												<ChevronRight size={14} strokeWidth={2} aria-hidden="true" />
											{/if}
										</button>
									{/if}
								</div>
							{:else}
								<p class="px-4 py-4 text-center text-[13px] leading-[18px] font-normal text-m-muted">
									当前配置暂无可用节点，可刷新订阅或添加新配置。
								</p>
							{/if}
						{/if}
					</section>
				{/if}

				<!-- Other Inactive Profiles: Compact Flat White Cards (Tap to Activate & Expand) -->
				{#each inactiveProfiles as profile (profile.id)}
					{@const isSubscription = profile.kind === 'subscription'}
					{@const isUpdating = mobileApp.isUpdatingProfile(profile.id)}
					{@const totalNodes = resolveNodeTotal(profile)}
					{@const traffic = formatSubscriptionTraffic(profile)}
					<div class="overflow-hidden rounded-[var(--m-r-card)] bg-m-card shadow-(--m-card-shadow)">
						<div class="flex items-center gap-2 px-4 py-2.5">
							<button
								data-slot="surface-button"
								type="button"
								disabled={mobileApp.isSwitchingProfile}
								aria-busy={mobileApp.isSwitchingProfile}
								aria-label={`切换并展开配置：${profile.name}`}
								class="flex min-h-[48px] min-w-0 flex-1 items-center gap-2.5 rounded-xl text-left transition-opacity duration-150 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
								onclick={() => void handleSelectProfile(profile.id)}
							>
								<ProfileAvatar
									seed={profile.id}
									siteIconDataUrl={profile.siteIconDataUrl}
									size="md"
									active={false}
								/>
								<span class="min-w-0 flex-1">
									<span class="block truncate text-[16px] leading-[22px] font-medium tracking-[-0.01em] text-m-text">
										{profile.name}
									</span>
									<span class="font-num tnum mt-0.5 block truncate text-[12px] leading-[17px] font-normal text-m-muted">
										{isSubscription ? '远程' : '本地'} · {totalNodes} 个节点 · {formatProfileTimestamp(profile)}
									</span>
								</span>
							</button>

							<div class="-mr-1.5 flex flex-none items-center">
								{#if isSubscription}
									<button
										data-slot="surface-button"
										type="button"
										disabled={isUpdating}
										aria-busy={isUpdating}
										aria-label={`刷新订阅 ${profile.name}`}
										class="grid size-11 place-items-center rounded-full text-m-blue transition-colors duration-150 active:bg-m-blue-soft/60 active:opacity-75 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg disabled:opacity-75 disabled:active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
										onclick={() => void handleUpdateProfile(profile)}
									>
										<RefreshArrowIcon
											size={18}
											strokeWidth={1.75}
											class={isUpdating ? 'm-progress-spin' : ''}
											aria-hidden="true"
										/>
									</button>
								{/if}
								<button
									data-slot="surface-button"
									type="button"
									aria-label={`更多操作：${profile.name}`}
									class="grid size-11 place-items-center rounded-full text-m-sub transition-opacity duration-150 active:bg-m-fill active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
									onclick={() => mobileNav.openProfileMoreSheet(profile.id)}
								>
									<Ellipsis size={20} strokeWidth={1.75} aria-hidden="true" />
								</button>
							</div>
						</div>

						{#if traffic}
							<div class="px-4 pb-3">
								<div class="font-num tnum mb-1.5 flex items-center justify-between gap-2 text-[11px] leading-[14px] font-normal text-m-sub">
									<span class="truncate">{traffic.usageLabel}</span>
									{#if traffic.expireLabel}
										<span class="flex-none text-m-muted">{traffic.expireLabel}</span>
									{/if}
								</div>
								{#if traffic.clampedPercent !== null}
									<div class="h-[5px] w-full overflow-hidden rounded-full bg-m-fill">
										<div
											class="h-full rounded-full transition-[width] duration-200 {traffic.barColorClass}"
											style="width: {traffic.clampedPercent}%"
										></div>
									</div>
								{/if}
							</div>
						{/if}
					</div>
				{/each}
			</div>
		{/if}
	</div>
</div>
