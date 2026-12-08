<script lang="ts">
	import {
		ArrowUpDown,
		Check,
		ChevronDown,
		ChevronRight,
		ChevronUp,
		EllipsisVertical,
		Layers,
		Plus,
		RotateCw,
		Search,
		Zap,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import ProfileAvatar from '$lib/components/mobile-v2/shared/ProfileAvatar.svelte';
	import RegionBadge from '$lib/components/mobile-v2/shared/RegionBadge.svelte';
	import type {
		MobileNodeItem,
		MobilePolicyGroup,
		MobileProfileItem,
	} from '$lib/features/mobile-v2/demo-data';
	import {
		cleanNodeDisplayName,
		formatGroupKindLabel,
		formatLatencyText,
		formatProtocolSummary,
		formatRelativeUpdated,
		formatSubscriptionTraffic,
		latencyTone,
	} from '$lib/features/mobile-v2/helpers';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { mobileApp, type NodeSortBy } from '$lib/features/mobile-v2/state.svelte';

	type Level3Member =
		| { kind: 'node'; tag: string; node: MobileNodeItem }
		| { kind: 'subgroup'; tag: string; subGroup: MobilePolicyGroup; selectedNode?: MobileNodeItem }
		| { kind: 'builtin'; tag: string };

	let activeTreeCollapsed = $state(false);
	let expandedGroups = $state<Record<string, boolean>>({});
	let showAllFlatNodes = $state(false);
	let updatingProfileId = $state<string | null>(null);

	const nodesByTag = $derived(new Map(mobileApp.nodes.map((node) => [node.tag, node])));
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

	function isReachable(node: MobileNodeItem): boolean {
		return (
			node.alive !== false &&
			typeof node.delayMs === 'number' &&
			Number.isFinite(node.delayMs) &&
			node.delayMs > 0
		);
	}

	function sortNodes(list: MobileNodeItem[], sortBy: NodeSortBy): MobileNodeItem[] {
		const copy = [...list];
		if (sortBy === 'name') {
			return copy.sort((a, b) =>
				cleanNodeDisplayName(a.tag).localeCompare(cleanNodeDisplayName(b.tag), 'zh-CN'),
			);
		}
		if (sortBy === 'protocol') {
			return copy.sort(
				(a, b) =>
					a.protocol.localeCompare(b.protocol, 'en', { sensitivity: 'base' }) ||
					cleanNodeDisplayName(a.tag).localeCompare(cleanNodeDisplayName(b.tag), 'zh-CN'),
			);
		}
		return copy.sort((a, b) => {
			const ra = isReachable(a);
			const rb = isReachable(b);
			if (ra && rb) {
				return (
					(a.delayMs as number) - (b.delayMs as number) ||
					cleanNodeDisplayName(a.tag).localeCompare(cleanNodeDisplayName(b.tag), 'zh-CN')
				);
			}
			if (ra) return -1;
			if (rb) return 1;
			return cleanNodeDisplayName(a.tag).localeCompare(cleanNodeDisplayName(b.tag), 'zh-CN');
		});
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

		for (const tag of group.members) {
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

	function pickPreviewMembers(members: Level3Member[], selectedTag: string, limit = 5): Level3Member[] {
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
		if (tone === 'ok') return 'text-m-green';
		if (tone === 'mid') return 'text-m-amber';
		if (tone === 'slow') return 'text-m-red';
		if (alive === false || (typeof delayMs === 'number' && delayMs < 0)) {
			return 'text-m-red';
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
		if (profile.active && mobileApp.nodes.length > 0) {
			return Math.max(profile.nodeCount, mobileApp.nodes.length);
		}
		return profile.nodeCount;
	}

	async function handleSelectProfile(profileId: string) {
		activeTreeCollapsed = false;
		showAllFlatNodes = false;
		await mobileApp.selectProfile(profileId);
	}

	async function handleUpdateProfile(profile: MobileProfileItem) {
		if (profile.kind !== 'subscription' || updatingProfileId === profile.id) return;
		updatingProfileId = profile.id;
		try {
			await mobileApp.updateProfileSubscription(profile.id);
		} finally {
			updatingProfileId = null;
		}
	}

	const fallbackNodes = $derived(sortNodes(mobileApp.nodes, mobileApp.nodeSort));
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
	<header class="shrink-0 bg-m-bg px-4 pt-[env(safe-area-inset-top,0px)]">
		<div class="relative flex h-[48px] items-center justify-end">
			<h1 class="pointer-events-none absolute left-1/2 -translate-x-1/2 truncate text-center text-[17px] leading-[1.25] font-semibold m-android:font-bold tracking-[-0.015em] text-m-text">节点</h1>

			<div class="z-10 flex h-8 shrink-0 items-center">
				<div class="flex h-8 flex-none items-center rounded-full bg-m-card px-0.5 text-m-blue shadow-[0_1px_2px_rgba(0,0,0,0.04)] m-dark:shadow-none m-dark:ring-1 m-dark:ring-m-edge m-orange:shadow-(--m-card-shadow) m-pink:shadow-(--m-card-shadow) m-lavender:shadow-(--m-card-shadow)">
					<button
						data-slot="surface-button"
						data-mobile-compact=""
						type="button"
						aria-label="全部测速"
						class="relative grid h-8 w-8 place-items-center rounded-full text-m-blue after:absolute after:-inset-y-1.5 after:-inset-x-0.5 after:content-[''] active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => {
							mobileApp.startNodeProbe();
							mobileNav.open('node-probe');
						}}
					>
						<Zap size={16} strokeWidth={1.85} aria-hidden="true" />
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
							class="grid size-[25px] place-items-center rounded-full {mobileApp.nodeSort !== 'latency'
								? 'bg-m-blue-soft text-m-blue'
								: ''}"
							aria-hidden="true"
						>
							<ArrowUpDown size={16} strokeWidth={1.85} />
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
						<Search size={16} strokeWidth={1.85} aria-hidden="true" />
					</button>
					<button
						data-slot="surface-button"
						data-mobile-compact=""
						type="button"
						aria-label="添加配置"
						class="relative grid h-8 w-8 place-items-center rounded-full text-m-blue after:absolute after:-inset-y-1.5 after:-inset-x-0.5 after:content-[''] active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => mobileNav.openProfileAddSheet('remote')}
					>
						<Plus size={17} strokeWidth={2} aria-hidden="true" />
					</button>
				</div>
			</div>
		</div>
		{#if sortSubtitleLabel}
			<p class="pb-1.5 text-center text-[12px] leading-[16px] font-normal text-m-sub">
				{sortSubtitleLabel}
			</p>
		{/if}
	</header>

	<div class="min-h-0 flex-1 overflow-y-auto px-4 pb-6 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		{#if mobileApp.profiles.length === 0}
			<!-- Clean Empty State -->
			<Card variant="mobile" class="mt-2 items-center rounded-[18px] px-6 py-10 text-center">
				<span
					class="grid size-12 place-items-center rounded-2xl bg-m-blue-soft text-m-blue"
					aria-hidden="true"
				>
					<Layers size={22} strokeWidth={1.8} />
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
					class="mt-5 inline-flex h-11 items-center justify-center gap-1.5 rounded-[14px] bg-m-accent-solid px-6 text-[16px] leading-[22px] font-medium tracking-normal text-white transition-transform duration-150 active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => mobileNav.openProfileAddSheet('remote')}
				>
					<Plus size={18} strokeWidth={2} aria-hidden="true" />
					<span>添加配置</span>
				</button>
			</Card>
		{:else}
			<div class="flex flex-col gap-3">
				<!-- Level 1: Active Profile Unified Tree Card -->
				{#if activeProfile}
					{@const isSubscription = activeProfile.kind === 'subscription'}
					{@const isUpdating = updatingProfileId === activeProfile.id}
					{@const totalNodes = resolveNodeTotal(activeProfile)}
					{@const traffic = formatSubscriptionTraffic(activeProfile)}
					<section
						aria-label={`当前配置 ${activeProfile.name}`}
						class="overflow-hidden rounded-[18px] border-[1.25px] border-m-blue/45 bg-m-card shadow-(--m-card-shadow)"
					>
						<!-- Level 1 Header (Subtle tinted band seamlessly attached to content) -->
						<div class="bg-m-blue-soft/35 {activeTreeCollapsed ? '' : 'border-b-[0.5px] border-m-line'}">
							<div class="flex items-start gap-2 px-3.5 pt-3 {traffic ? 'pb-2' : 'pb-3'}">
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
									/>
									<span class="min-w-0 flex-1">
										<span class="flex min-w-0 items-center gap-1.5">
											<span class="min-w-0 truncate text-[16px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">
												{activeProfile.name}
											</span>
											<span
												class="inline-flex h-[18px] flex-none items-center rounded-[5px] bg-m-blue-soft px-1.5 text-[11px] leading-none font-medium text-m-blue"
											>
												当前
											</span>
											{#if activeTreeCollapsed}
												<ChevronDown size={15} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
											{:else}
												<ChevronUp size={15} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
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
											aria-label={`刷新订阅 ${activeProfile.name}`}
											class="grid size-11 place-items-center rounded-full text-m-blue transition-opacity duration-150 active:bg-m-blue-soft/60 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
											onclick={() => void handleUpdateProfile(activeProfile)}
										>
											<RotateCw
												size={17}
												strokeWidth={1.85}
												class={isUpdating ? 'animate-spin' : ''}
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
										<EllipsisVertical size={18} strokeWidth={1.85} aria-hidden="true" />
									</button>
								</div>
							</div>

							<!-- Level 1 Traffic Progress Bar (strictly omitted if no traffic data) -->
							{#if traffic}
								<div class="px-3.5 pb-3">
									<div class="font-num tnum mb-1.5 flex items-center justify-between gap-2 text-[11px] leading-[15px] font-normal text-m-sub">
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
								<div>
									{#each mobileApp.groups as group, index (group.name)}
										{@const expanded = isGroupExpanded(group.name, index)}
										{@const selectedNode = resolveGroupSelectedNode(group)}
										{@const allMembers = expanded ? getLevel3Members(group) : []}
										{@const previewMembers = expanded ? pickPreviewMembers(allMembers, group.selected, 5) : []}
										<div class="border-b-[0.5px] border-m-line last:border-b-0">
											<div class="flex items-center justify-between gap-1 px-3.5 py-2">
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
															<span class="truncate text-[15px] leading-[21px] font-medium tracking-normal text-m-text">
																{group.name}
															</span>
															<span class="font-num tnum inline-flex h-[18px] flex-none items-center rounded-full bg-m-fill px-1.5 text-[11px] leading-none font-medium text-m-sub">
																{group.members.length}
															</span>
															<ChevronDown
																size={14}
																strokeWidth={2.1}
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
															{#if selectedNode}
																<span
																	class="font-num tnum flex-none text-[12px] leading-[17px] font-normal {latencyColorClass(selectedNode.delayMs, selectedNode.alive)}"
																>
																	{formatLatencyText(selectedNode.delayMs, selectedNode.alive)}
																</span>
															{/if}
														</span>
													</span>
												</button>

												<button
													data-slot="surface-button"
													type="button"
													aria-label={`测速分组 ${group.name}`}
													class="-mr-1.5 grid size-11 flex-none place-items-center rounded-full text-m-blue active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
													onclick={() => {
														mobileApp.startNodeProbe(group.name);
														mobileNav.open('node-probe', { group: group.name });
													}}
												>
													<Zap size={16} strokeWidth={1.9} aria-hidden="true" />
												</button>
											</div>

											<!-- Level 3: Inset Node Slot (Flat, Never 4th Level) -->
											{#if expanded}
												<div class="mx-2.5 mb-2.5 rounded-[12px] bg-m-bg p-1">
													{#if previewMembers.length === 0}
														<p class="px-3 py-3 text-center text-[12px] leading-[17px] font-normal text-m-muted">
															该策略组暂无可用成员
														</p>
													{:else}
														<div class="flex flex-col gap-0.5">
															{#each previewMembers as member (member.tag)}
																{@const isSelected = group.selected === member.tag}
																<button
																	data-slot="surface-button"
																	type="button"
																	aria-pressed={isSelected}
																	class="flex min-h-[50px] w-full items-center gap-2 rounded-[10px] px-2.5 py-2 text-left transition-colors active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue {isSelected
																		? 'bg-m-card shadow-[0_1px_2px_rgba(0,0,0,0.05)] m-dark:shadow-none m-dark:ring-1 m-dark:ring-m-edge'
																		: ''}"
																	onclick={() => void mobileApp.selectNodeInGroup(group.name, member.tag)}
																>
																	<span class="grid w-4 flex-none place-items-center text-m-blue" aria-hidden="true">
																		{#if isSelected}
																			<Check size={16} strokeWidth={2.4} />
																		{/if}
																	</span>

																	{#if member.kind === 'node'}
																		<RegionBadge name={member.node.tag} size="sm" />
																		<span class="min-w-0 flex-1">
																			<span class="block truncate text-[15px] leading-[20px] text-m-text {isSelected ? 'font-medium' : 'font-normal'}">
																				{cleanNodeDisplayName(member.node.tag)}
																			</span>
																			<span class="mt-0.5 block truncate text-[12px] leading-[16px] font-normal text-m-muted">
																				{formatProtocolSummary(member.node.protocol, member.node.transport, member.node.security)}
																			</span>
																		</span>
																		<span
																			class="font-num tnum flex-none text-[13px] leading-[18px] font-normal {latencyColorClass(member.node.delayMs, member.node.alive)}"
																		>
																			{formatLatencyText(member.node.delayMs, member.node.alive)}
																		</span>
																	{:else if member.kind === 'subgroup'}
																		<span
																			class="grid size-7 flex-none place-items-center rounded-[8px] bg-m-blue-soft text-m-blue"
																			aria-hidden="true"
																		>
																			<Layers size={14} strokeWidth={1.9} />
																		</span>
																		<span class="min-w-0 flex-1">
																			<span class="block truncate text-[15px] leading-[20px] text-m-text {isSelected ? 'font-medium' : 'font-normal'}">
																				{member.subGroup.name}
																			</span>
																			<span class="mt-0.5 block truncate text-[12px] leading-[16px] font-normal text-m-muted">
																				策略组 · {formatGroupKindLabel(member.subGroup.kind)}{member.subGroup.selected
																					? ` · ${cleanNodeDisplayName(member.subGroup.selected)}`
																					: ''}
																			</span>
																		</span>
																		{#if member.selectedNode}
																			<span
																				class="font-num tnum flex-none text-[13px] leading-[18px] font-normal {latencyColorClass(member.selectedNode.delayMs, member.selectedNode.alive)}"
																			>
																				{formatLatencyText(member.selectedNode.delayMs, member.selectedNode.alive)}
																			</span>
																		{/if}
																	{:else}
																		<RegionBadge name={member.tag} size="sm" />
																		<span class="min-w-0 flex-1 truncate text-[15px] leading-[20px] text-m-text {isSelected ? 'font-medium' : 'font-normal'}">
																			{cleanNodeDisplayName(member.tag)}
																		</span>
																	{/if}
																</button>
															{/each}
														</div>

														{#if allMembers.length > 5}
															<button
																data-slot="surface-button"
																type="button"
																class="mt-1 flex min-h-[40px] w-full items-center justify-center gap-0.5 rounded-[10px] border-t-[0.5px] border-m-line/80 text-[13px] font-medium text-m-blue active:bg-m-card/70 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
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
								<!-- Auto-degraded 2-Level Flat Node List (No Policy Groups) -->
								<div class="mx-2.5 my-2.5 rounded-[12px] bg-m-bg p-1">
									<div class="flex flex-col gap-0.5">
										{#each visibleFlatNodes as node (node.tag)}
											{@const isSelected = mobileApp.currentNode?.tag === node.tag}
											<button
												data-slot="surface-button"
												type="button"
												aria-pressed={isSelected}
												class="flex min-h-[50px] w-full items-center gap-2 rounded-[10px] px-2.5 py-2 text-left transition-colors active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue {isSelected
													? 'bg-m-card shadow-[0_1px_2px_rgba(0,0,0,0.05)] m-dark:shadow-none m-dark:ring-1 m-dark:ring-m-edge'
													: ''}"
												onclick={() =>
													void mobileApp.selectNodeInGroup(
														node.groups[0] ?? mobileApp.activeGroupName,
														node.tag,
													)}
											>
												<span class="grid w-4 flex-none place-items-center text-m-blue" aria-hidden="true">
													{#if isSelected}
														<Check size={16} strokeWidth={2.4} />
													{/if}
												</span>
												<RegionBadge name={node.tag} size="sm" />
												<span class="min-w-0 flex-1">
													<span class="block truncate text-[15px] leading-[20px] text-m-text {isSelected ? 'font-medium' : 'font-normal'}">
														{cleanNodeDisplayName(node.tag)}
													</span>
													<span class="mt-0.5 block truncate text-[12px] leading-[16px] font-normal text-m-muted">
														{formatProtocolSummary(node.protocol, node.transport, node.security)}
													</span>
												</span>
												<span
													class="font-num tnum flex-none text-[13px] leading-[18px] font-normal {latencyColorClass(node.delayMs, node.alive)}"
												>
													{formatLatencyText(node.delayMs, node.alive)}
												</span>
											</button>
										{/each}
									</div>

									{#if fallbackNodes.length > 6}
										<button
											data-slot="surface-button"
											type="button"
											class="mt-1 flex min-h-[40px] w-full items-center justify-center gap-0.5 rounded-[10px] border-t-[0.5px] border-m-line/80 text-[13px] font-medium text-m-blue active:bg-m-card/70 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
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
					{@const isUpdating = updatingProfileId === profile.id}
					{@const totalNodes = resolveNodeTotal(profile)}
					{@const traffic = formatSubscriptionTraffic(profile)}
					<div class="overflow-hidden rounded-[18px] bg-m-card shadow-(--m-card-shadow)">
						<div class="flex items-center gap-2 px-3.5 py-2.5">
							<button
								data-slot="surface-button"
								type="button"
								aria-label={`切换并展开配置：${profile.name}`}
								class="flex min-h-[48px] min-w-0 flex-1 items-center gap-2.5 rounded-xl text-left transition-opacity duration-150 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
								onclick={() => void handleSelectProfile(profile.id)}
							>
								<ProfileAvatar
									seed={profile.id}
									siteIconDataUrl={profile.siteIconDataUrl}
									size="md"
								/>
								<span class="min-w-0 flex-1">
									<span class="flex min-w-0 items-center gap-1.5">
										<span class="min-w-0 truncate text-[15px] leading-[21px] font-medium tracking-[-0.01em] text-m-text">
											{profile.name}
										</span>
										<ChevronDown size={14} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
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
										aria-label={`刷新订阅 ${profile.name}`}
										class="grid size-11 place-items-center rounded-full text-m-blue transition-opacity duration-150 active:bg-m-blue-soft/60 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
										onclick={() => void handleUpdateProfile(profile)}
									>
										<RotateCw
											size={17}
											strokeWidth={1.85}
											class={isUpdating ? 'animate-spin' : ''}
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
									<EllipsisVertical size={18} strokeWidth={1.85} aria-hidden="true" />
								</button>
							</div>
						</div>

						{#if traffic}
							<div class="px-3.5 pb-3">
								<div class="font-num tnum mb-1.5 flex items-center justify-between gap-2 text-[11px] leading-[15px] font-normal text-m-sub">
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
