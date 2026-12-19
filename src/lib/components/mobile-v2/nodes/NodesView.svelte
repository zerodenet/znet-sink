<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import { onMount } from 'svelte';
	import {
		Check,
		ChevronDown,
		ChevronRight,
		Ellipsis,
		EllipsisVertical,
		Layers,
		Plus,
	} from '@lucide/svelte';
	import NodeDisclosure from './NodeDisclosure.svelte';
	import NodeProbeButton from './NodeProbeButton.svelte';
	import NodesMoreMenu from '$lib/components/mobile-v2/nodes/NodesMoreMenu.svelte';
	import ImportProfileRow from '../shared/ImportProfileRow.svelte';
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
		profileInitial,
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

	const preview = $derived(mobileApp.nodePreview);
	const groups = $derived(preview ? preview.groups : mobileApp.groups);
	const nodesByTag = $derived(new Map((preview ? preview.nodes : mobileApp.visibleNodes).map(node => [node.tag, node])));
	const groupsByName = $derived(new Map(groups.map(group => [group.name, group])));
	const activeProfile = $derived(
		mobileApp.profiles.find((profile) => preview ? profile.id === preview.id : profile.active) ?? null,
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
		return () => mobileApp.closeNodePreview();
	});

	function groupKey(name: string) {
		return JSON.stringify([activeProfile?.id, preview?.revision, name]);
	}

	function isGroupExpanded(name: string, index: number): boolean {
		const targetName = !preview && target?.profileId === activeProfile?.id ? targetGroup?.name : undefined;
		return expandedGroups[groupKey(name)] ?? (targetName ? name === targetName : index === 0);
	}

	function toggleGroup(name: string, index: number) {
		const current = isGroupExpanded(name, index);
		expandedGroups = { ...expandedGroups, [groupKey(name)]: !current };
	}

	// Ensure active profile card & first policy group are expanded during onboarding step 4/7 (node-select)
	$effect(() => {
		if (mobileOnboarding.activeTarget !== 'node-select') return;
		activeTreeCollapsed = false;
		const firstGroup = groups[0];
		if (firstGroup && expandedGroups[groupKey(firstGroup.name)] === false) {
			expandedGroups = { ...expandedGroups, [groupKey(firstGroup.name)]: true };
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
		if (preview) {
			// Preserve saved order, including interleaved subgroup references and relay hops.
			return group.members.map((tag): Level3Member => {
				const subGroup = groupsByName.get(tag);
				if (subGroup) return { kind: 'subgroup', tag, subGroup };
				const node = nodesByTag.get(tag);
				return node ? { kind: 'node', tag, node } : { kind: 'builtin', tag };
			});
		}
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

	async function handleSelectProfile(profile: MobileProfileItem) {
		if (mobileApp.isSwitchingProfile) return;
		if (profile.active) mobileApp.closeNodePreview();
		else if (canPreview(profile)) await mobileApp.previewProfile(profile.id);
		else if (!(await mobileApp.selectProfile(profile.id))) return;
		activeTreeCollapsed = false;
	}

	function canPreview(profile: MobileProfileItem) {
		return !mobileApp.demoMode && profile.kind === 'subscription' && !profile.importFailed && profile.nodeCount > 0;
	}

	function handleHeader(profile: MobileProfileItem) {
		if (!preview) activeTreeCollapsed = !activeTreeCollapsed;
		else if (profile.routingState != null) mobileApp.closeNodePreview();
		else void mobileApp.selectProfile(profile.id);
	}

	async function handleUpdateProfile(profile: MobileProfileItem) {
		if (profile.kind !== 'subscription' || mobileApp.isUpdatingProfile(profile.id)) return;
		await mobileApp.updateProfileSubscription(profile.id);
	}

	const fallbackNodes = $derived(sortNodes(preview ? preview.ungrouped : groups.length ? [] : mobileApp.visibleNodes, mobileApp.nodeSort));
	const sortSubtitleLabel = $derived(
		mobileApp.nodeSort === 'name'
			? '按名称排序'
			: mobileApp.nodeSort === 'protocol'
				? '按协议排序'
				: '',
	);
</script>

{#snippet nodeTile(member: Level3Member, groupName: string, selected: boolean, scope?: { id: string; revision: number })}
	{@const subgroup = member.kind === 'subgroup' ? member.subGroup : null}
	{@const node = member.kind === 'node' ? member.node : member.kind === 'subgroup' ? member.selectedNode : undefined}
	{@const probing = !scope && (subgroup ? mobileApp.isGroupProbing(subgroup.name) : !!node && mobileApp.isNodeProbing(node.tag))}
	{@const name = subgroup?.name ?? cleanNodeDisplayName(member.tag)}
	{@const suffix = name.match(/(?:[ #_-]|(?<=\D))\d{1,4}$/)?.[0] ?? ''}
	{@const detail = subgroup
		? formatGroupKindLabel(subgroup.kind)
		: node ? formatProtocolSummary(node.protocol) : '内置策略'}
	<button
		data-slot="surface-button"
		data-node-tile=""
		data-node-target={!scope && target?.tag === member.tag && (!targetGroup || groupName === targetGroup.name) ? '' : undefined}
		type="button"
		disabled={mobileApp.isSelectingNode || (!!scope && member.kind !== 'node')}
		aria-pressed={selected}
		title={name}
		onclick={() => scope ? mobileApp.preselectNode(scope.id, scope.revision, member.tag) : void mobileApp.selectNodeInGroup(groupName, member.tag)}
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
			<span class="truncate">{!scope && mobileApp.flatPreference === member.tag ? '预选 · ' : ''}{detail}</span>
			{#if subgroup?.selected}
				<span class="sr-only">当前 {cleanNodeDisplayName(subgroup.selected)}</span>
			{:else if node}
				<span class="sr-only">{node.security || node.transport}</span>
			{/if}
			{#if probing}
				<span data-node-probing="true" class="inline-flex flex-none items-center gap-1 text-m-blue-text">
					<span class="m-progress-spin inline-block size-3 flex-none rounded-full border-2 border-current border-t-transparent" aria-hidden="true"></span>测速中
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
			<Card variant="mobile" class="mt-2">
				<ImportProfileRow />
			</Card>
		{:else}
			<div class="flex flex-col gap-3">
				<!-- Profiles stay in persisted order; the active card expands in place. -->
				{#each mobileApp.profiles as profile (profile.id)}
					{#if activeProfile && profile.id === activeProfile.id}
						{@const isSubscription = activeProfile.kind === 'subscription'}
						{@const isUpdating = mobileApp.isUpdatingProfile(activeProfile.id)}
						{@const totalNodes = resolveNodeTotal(activeProfile)}
						{@const traffic = formatSubscriptionTraffic(activeProfile)}
						<section
							data-profile-card={activeProfile.id}
							aria-label={`${preview ? '预选配置' : '当前配置'} ${activeProfile.name}`}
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
										aria-label={preview ? (activeProfile.routingState == null ? '切换到此配置' : '退出节点预选') : activeTreeCollapsed
											? `展开 ${activeProfile.name}`
											: `收起 ${activeProfile.name}`}
										class="flex min-h-[44px] min-w-0 flex-1 items-center gap-2.5 rounded-xl text-left transition-opacity duration-150 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
										onclick={() => handleHeader(activeProfile)}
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
													{preview ? '未启用' : '当前'}
												</span>
												<ChevronDown size={16} strokeWidth={2} aria-hidden="true"
													class="flex-none text-m-muted motion-safe:transition-transform {activeTreeCollapsed ? 'duration-[182ms] ease-in' : 'rotate-180 duration-[280ms] ease-out'}" />
											</span>
											<span class="font-num tnum mt-0.5 block truncate text-[12px] leading-[17px] font-normal text-m-muted">
												{#if preview}
													{activeProfile.routingState === 'pending' ? '规则同步中' : activeProfile.routingState != null ? '路由未就绪' : '再点一次启用'} · {totalNodes} 个节点
												{:else}
													{isSubscription ? '远程' : '本地'} · {totalNodes} 个节点 · {formatProfileTimestamp(activeProfile)}
												{/if}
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
								{#if groups.length > 0}
									<!-- Level 2: Policy Groups (Max 3 Levels Hard Cap) -->
									<div class="m-divider-list m-divider-inset-text">
										{#each groups as group, index (groupKey(group.name))}
											{@const expanded = isGroupExpanded(group.name, index)}
											{@const selectedNode = resolveGroupSelectedNode(group)}
											{@const groupProbing = !preview && mobileApp.groupProbeProgress(group.name)}
											{@const groupMemberCount = preview ? group.members.length : mobileApp.visibleGroupMemberTags(group).length}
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
															class="grid size-2 flex-none place-content-center text-[16px] font-semibold leading-none transition-colors {expanded
																? 'text-m-blue'
																: 'text-m-dim'}"
															aria-hidden="true"
														>{profileInitial(group.name)}</span>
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
																	{formatGroupKindLabel(group.kind)} · {preview ? '预选' : group.selected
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

													{#if !preview}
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
													{/if}
												</div>
												{#if groupProbing}
													<div role="progressbar" aria-label={group.name + ' 测速进度'}
														aria-valuenow={groupProbing.done} aria-valuemin={0} aria-valuemax={groupProbing.total}
														class="mx-4 -mt-1 mb-1 h-[3px] overflow-hidden rounded-full bg-m-fill">
														<div class="h-full origin-left bg-m-blue" style:transform={'scaleX(' + groupProbing.done / groupProbing.total + ')'}></div>
													</div>
												{/if}

												<NodeDisclosure id={panelId} {expanded} {instant} duration={220}>
													{@const allMembers = getLevel3Members(group)}
													<div class="px-2 pb-2">
														{#if allMembers.length === 0}
															<p class="px-4 py-3 text-center text-[12px] leading-[17px] font-normal text-m-muted">
																该策略组暂无可用成员
															</p>
														{:else}
															<div class="grid gap-2 {gridClass}">
																{#each allMembers as member, i (preview ? i : member.tag)}
																	{@render nodeTile(member, group.name, preview ? preview.selected === member.tag : group.selected === member.tag, preview ?? undefined)}
																{/each}
															</div>
														{/if}
													</div>
												</NodeDisclosure>
											</div>
										{/each}
									</div>
								{/if}
								{#if fallbackNodes.length > 0}
									<div class="px-2 py-2" data-tour-target={groups.length ? undefined : 'node-select'}>
										<div class="grid gap-2 {gridClass}">
											{#each fallbackNodes as node (node.tag)}
												{@render nodeTile(
													{ kind: 'node', tag: node.tag, node },
													preview ? '' : node.groups[0] ?? mobileApp.activeGroupName,
													preview ? preview.selected === node.tag : mobileApp.demoMode && mobileApp.currentNode?.tag === node.tag,
													preview ?? undefined,
												)}
											{/each}
										</div>
									</div>
								{:else if !groups.length}
									<p class="px-4 py-4 text-center text-[13px] leading-[18px] font-normal text-m-muted">
										当前配置没有可用节点
									</p>
									<Button variant="link" class="mx-auto flex min-h-11 text-m-blue-text" onclick={() => mobileNav.openProfileAddSheet('remote')}>添加配置</Button>
								{/if}
							</NodeDisclosure>
						</section>
					{:else}
						{@const isSubscription = profile.kind === 'subscription'}
						{@const isUpdating = mobileApp.isUpdatingProfile(profile.id)}
						{@const totalNodes = resolveNodeTotal(profile)}
						{@const traffic = formatSubscriptionTraffic(profile)}
						<div data-profile-card={profile.id} class="overflow-hidden rounded-[var(--m-r-card)] bg-m-card shadow-(--m-card-shadow)">
							<div class="flex items-center gap-2 px-4 py-2.5">
								<button
									data-slot="surface-button"
									type="button"
									disabled={mobileApp.isSwitchingProfile}
									aria-busy={mobileApp.isSwitchingProfile}
									aria-label={`${profile.active ? '返回当前配置' : canPreview(profile) ? '预选节点' : '切换并展开配置'}：${profile.name}`}
									class="flex min-h-[48px] min-w-0 flex-1 items-center gap-2.5 rounded-xl text-left transition-opacity duration-150 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
									onclick={() => void handleSelectProfile(profile)}
								>
									<ProfileAvatar {profile} />
									<span class="min-w-0 flex-1">
										<span class="block truncate text-[16px] leading-[22px] font-medium tracking-[-0.01em] text-m-text">
											{profile.name}
										</span>
										<span class="font-num tnum mt-0.5 block truncate text-[12px] leading-[17px] font-normal text-m-muted">
											{profile.active ? '当前' : isSubscription ? '远程' : '本地'} · {totalNodes} 个节点 · {formatProfileTimestamp(profile)}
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
					{/if}
				{/each}
			</div>
		{/if}
	</div>
</div>
