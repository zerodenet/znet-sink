<script lang="ts">
	import { onMount } from 'svelte';
	import {
		Check,
		ChevronDown,
		ChevronRight,
		Ellipsis,
		EllipsisVertical,
		Layers,
		LoaderCircle,
		Plus,
	} from '@lucide/svelte';
	import NodeDisclosure from './NodeDisclosure.svelte';
	import NodeProbeButton from './NodeProbeButton.svelte';
	import NodesMoreMenu from '$lib/components/mobile-v2/nodes/NodesMoreMenu.svelte';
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

	const treeId = $props.id();
	const instant = $derived(mobileOnboarding.activeTarget === 'node-select' || mobileApp.isSwitchingProfile);
	let activeTreeCollapsed = $state(false);
	let expandedGroups = $state<Record<string, boolean>>({});
	const gridClass = $derived(mobileApp.nodeLayout === 'list' ? 'grid-cols-1' : 'grid-cols-2');
	const tileSizes = {
		compact: { box: 'min-h-[52px] gap-1 px-2 py-1.5 text-[13px]', badge: 'mini' },
		standard: { box: 'min-h-[64px] gap-1.5 px-2.5 py-2 text-[14px]', badge: 'relay' },
		large: { box: 'min-h-[76px] gap-2 px-2.5 py-2.5 text-[16px]', badge: 'xs' },
	} as const;
	const tileSize = $derived(tileSizes[mobileApp.nodeSize]);
	let scrolled = $state(false);
	let moreMenuOpen = $state(false);

	$effect(() => {
		if (moreMenuOpen && (mobileNav.activeTab !== 'nodes' || mobileNav.sheet !== null)) {
			moreMenuOpen = false;
		}
	});

	const nodesByTag = $derived(new Map(mobileApp.visibleNodes.map((node) => [node.tag, node])));
	const groupsByName = $derived(new Map(mobileApp.groups.map((group) => [group.name, group])));

	const activeProfile = $derived(
		mobileApp.profiles.find((profile) => profile.active) ?? null,
	);
	const inactiveProfiles = $derived(
		mobileApp.profiles.filter((profile) => profile.id !== activeProfile?.id),
	);

	// A home shortcut can point through a nested selector. Reveal the group
	// containing the leaf, without changing the selected policy or node.
	const target = mobileNav.takeNodeTarget();
	const targetGroup = target && target.profileId === mobileApp.explicitActiveProfile?.id
		? mobileApp.groups.find(g => g.name === mobileApp.activeGroupName && g.members.includes(target.tag))
			?? mobileApp.groups.find(g => g.selected === target.tag)
			?? mobileApp.groups.find(g => g.members.includes(target.tag))
		: undefined;

	onMount(() => {
		if (target) {
			document.getElementById(treeId)?.querySelector('[data-node-target]')
				?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
		}
	});

	function isGroupExpanded(name: string, index: number): boolean {
		return expandedGroups[name] ?? (targetGroup ? name === targetGroup.name : index === 0);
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
		await mobileApp.selectProfile(profileId);
	}

	async function handleUpdateProfile(profile: MobileProfileItem) {
		if (profile.kind !== 'subscription' || mobileApp.isUpdatingProfile(profile.id)) return;
		await mobileApp.updateProfileSubscription(profile.id);
	}

	const fallbackNodes = $derived(sortNodes(mobileApp.visibleNodes, mobileApp.nodeSort));
	const sortSubtitleLabel = $derived(
		mobileApp.nodeSort === 'name'
			? '按名称排序'
			: mobileApp.nodeSort === 'protocol'
				? '按协议排序'
				: '',
	);
</script>

{#snippet nodeTile(member: Level3Member, groupName: string, selected: boolean)}
	{@const subgroup = member.kind === 'subgroup' ? member.subGroup : null}
	{@const node = member.kind === 'node' ? member.node : member.kind === 'subgroup' ? member.selectedNode : undefined}
	{@const probing = subgroup ? mobileApp.isGroupProbing(subgroup.name) : !!node && mobileApp.isNodeProbing(node.tag)}
	{@const name = subgroup?.name ?? cleanNodeDisplayName(member.tag)}
	{@const suffix = name.match(/(?:[ #_-]|(?<=\D))\d{1,4}$/)?.[0] ?? ''}
	{@const detail = subgroup
		? formatGroupKindLabel(subgroup.kind)
		: node ? formatProtocolSummary(node.protocol) : '内置策略'}
	<button
		data-slot="surface-button"
		data-node-tile=""
		data-node-target={target?.tag === member.tag && (!targetGroup || groupName === targetGroup.name) ? '' : undefined}
		type="button"
		disabled={mobileApp.isSelectingNode}
		aria-pressed={selected}
		title={name}
		onclick={() => void mobileApp.selectNodeInGroup(groupName, member.tag)}
		class="flex {tileSize.box} min-w-0 flex-col justify-center rounded-[var(--m-r-row)] text-left transition-colors active:opacity-75 disabled:cursor-not-allowed disabled:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue {selected
			? 'bg-m-blue-soft ring-1 ring-inset ring-m-blue/40'
			: 'bg-m-fill/55'}"
	>
		<span class="flex w-full items-center gap-1.5">
			{#if subgroup}
				<Layers size={18} strokeWidth={1.8} class="flex-none text-m-blue-text" aria-hidden="true" />
			{:else}
				<RegionBadge name={member.tag} size={tileSize.badge} />
			{/if}
			<span class="flex min-w-0 flex-1 items-baseline leading-5 font-medium text-m-text">
				<span class="truncate">{name.slice(0, name.length - suffix.length)}</span>
				{#if suffix}<span class="tnum flex-none whitespace-pre">{suffix}</span>{/if}
			</span>
			{#if selected}
				<Check size={15} strokeWidth={2.5} class="flex-none text-m-blue-text" aria-hidden="true" />
			{/if}
		</span>
		<span class="flex w-full items-center justify-between gap-1.5 text-[12px] leading-4 text-m-sub">
			<span class="truncate">{detail}</span>
			{#if subgroup?.selected}
				<span class="sr-only">当前 {cleanNodeDisplayName(subgroup.selected)}</span>
			{:else if node}
				<span class="sr-only">{node.security || node.transport}</span>
			{/if}
			{#if probing}
				<span data-node-probing="true" class="inline-flex flex-none items-center gap-1 text-m-blue-text">
					<LoaderCircle size={12} strokeWidth={2.2} class="animate-spin" aria-hidden="true" />测速中
				</span>
			{:else if node}
				<span class="font-num tnum flex-none {latencyColorClass(node.delayMs, node.alive)}">
					{formatLatencyText(node.delayMs, node.alive, node.probeErrorKind)}
				</span>
			{:else if subgroup}
				<span class="text-m-muted">—</span>
			{/if}
		</span>
	</button>
{/snippet}

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<header
		class="relative shrink-0 bg-m-bg px-4 pt-[env(safe-area-inset-top,0px)] transition-shadow duration-150 {moreMenuOpen
			? 'z-30'
			: 'z-10'} {scrolled
			? 'shadow-[0_0.5px_0_var(--m-line)]'
			: ''}"
	>
		<div class="relative flex h-[48px] items-center justify-end">
			<h1 class="pointer-events-none absolute left-1/2 -translate-x-1/2 truncate text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">节点</h1>

			<div class="-mt-[1.5px] -mr-[7px] flex h-[30px] shrink-0 items-center gap-[14px]">
				<NodeProbeButton />

				<button
					data-slot="surface-button"
					data-mobile-compact=""
					type="button"
					aria-label="导入订阅"
					class="m-node-header-btn relative grid size-[30px] place-items-center rounded-full"
					onclick={() => mobileNav.openProfileAddSheet('remote')}
				>
					<Plus size={22} strokeWidth={1.75} aria-hidden="true" />
				</button>

				<div class="relative">
					<button
						data-slot="surface-button"
						data-mobile-compact=""
						data-node-more=""
						type="button"
						aria-label="更多"
						aria-haspopup="menu"
						aria-expanded={moreMenuOpen}
						aria-controls={moreMenuOpen ? 'nodes-more-menu' : undefined}
						class="m-node-header-btn m-node-more-btn relative z-40 grid size-[30px] place-items-center rounded-full"
						onclick={() => {
							moreMenuOpen = !moreMenuOpen;
						}}
					>
						<EllipsisVertical
							size={21}
							strokeWidth={2}
							fill="currentColor"
							aria-hidden="true"
						/>
					</button>

					<NodesMoreMenu
						open={moreMenuOpen}
						onClose={() => {
							moreMenuOpen = false;
						}}
					/>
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
						<div class="m-current-head">
							<div class="flex items-start gap-2 px-4 pt-3 {traffic ? 'pb-2' : 'pb-3'}">
								<button
									data-slot="surface-button"
									type="button"
									aria-expanded={!activeTreeCollapsed}
									aria-controls={treeId}
									aria-label={activeTreeCollapsed
										? `展开 ${activeProfile.name}`
										: `收起 ${activeProfile.name}`}
									class="flex min-h-[44px] min-w-0 flex-1 items-center gap-2.5 rounded-xl text-left transition-opacity duration-150 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
									onclick={() => (activeTreeCollapsed = !activeTreeCollapsed)}
								>
									<ProfileAvatar profile={activeProfile} />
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
											<ChevronDown size={16} strokeWidth={2} aria-hidden="true"
												class="flex-none text-m-muted motion-safe:transition-transform {activeTreeCollapsed ? 'duration-[182ms] ease-in' : 'rotate-180 duration-[280ms] ease-out'}" />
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
											disabled={isUpdating || mobileApp.subscriptionLocked(activeProfile)}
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
						<NodeDisclosure id={treeId} expanded={!activeTreeCollapsed} {instant} duration={280}>
							<div class="border-t-[0.5px] border-m-line"></div>
							{#if mobileApp.groups.length > 0}
								<!-- Level 2: Policy Groups (Max 3 Levels Hard Cap) -->
								<div class="m-divider-list m-divider-inset-text">
									{#each mobileApp.groups as group, index (group.name)}
										{@const expanded = isGroupExpanded(group.name, index)}
										{@const selectedNode = resolveGroupSelectedNode(group)}
										{@const groupProbing = mobileApp.isGroupProbing(group.name)}
										{@const groupMemberCount = mobileApp.visibleGroupMemberTags(group).length}
										{@const panelId = treeId + '-group-' + index}
										<div
											class="m-divider-row"
											data-tour-target={index === 0 ? 'node-select' : undefined}
										>
											<div class="flex items-center justify-between gap-1 px-4 py-2">
												<button
													data-slot="surface-button"
													type="button"
													aria-expanded={expanded}
													aria-controls={panelId}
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
																class="flex-none text-m-muted motion-safe:transition-transform {expanded ? 'rotate-180 duration-[220ms] ease-out' : 'duration-[143ms] ease-in'}"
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

												<NodeProbeButton {group} />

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

											<NodeDisclosure id={panelId} {expanded} {instant} duration={220}>
												{@const allMembers = getLevel3Members(group)}
												<div class="px-2 pb-2">
													{#if allMembers.length === 0}
														<p class="px-4 py-3 text-center text-[12px] leading-[17px] font-normal text-m-muted">
															该策略组暂无可用成员
														</p>
													{:else}
														<div class="grid gap-2 {gridClass}">
															{#each allMembers as member (member.tag)}
																{@render nodeTile(member, group.name, group.selected === member.tag)}
															{/each}
														</div>
													{/if}
												</div>
											</NodeDisclosure>
										</div>
									{/each}
								</div>
							{:else if fallbackNodes.length > 0}
								<div class="px-2 py-2" data-tour-target="node-select">
									<div class="grid gap-2 {gridClass}">
										{#each fallbackNodes as node (node.tag)}
											{@render nodeTile(
												{ kind: 'node', tag: node.tag, node },
												node.groups[0] ?? mobileApp.activeGroupName,
												mobileApp.currentNode?.tag === node.tag,
											)}
										{/each}
									</div>
								</div>
							{:else}
								<p class="px-4 py-4 text-center text-[13px] leading-[18px] font-normal text-m-muted">
									当前配置暂无可用节点，可刷新订阅或添加新配置。
								</p>
							{/if}
						</NodeDisclosure>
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
								<ProfileAvatar {profile} />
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
										disabled={isUpdating || mobileApp.subscriptionLocked(profile)}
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
