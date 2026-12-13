<script lang="ts">
	import { Check, Layers, LoaderCircle, Search, X } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import MobileSubHeader from '$lib/components/mobile-v2/shared/MobileSubHeader.svelte';
	import RegionBadge from '$lib/components/mobile-v2/shared/RegionBadge.svelte';
	import type { MobileNodeItem, MobilePolicyGroup } from '$lib/features/mobile-v2/demo-data';
	import {
		EN_BASE_COLLATOR,
		ZH_CN_COLLATOR,
		cleanNodeDisplayName,
		formatGroupKindLabel,
		formatLatencyText,
		formatProtocolSummary,
		formatRelativeUpdated,
		latencyTone,
	} from '$lib/features/mobile-v2/helpers';
	import { mobileApp, type NodeSortBy } from '$lib/features/mobile-v2/state.svelte';
	import { computeGroupImpactScope } from '$lib/features/mobile-v2/rules-projection';

	let {
		groupName,
	}: {
		groupName?: string;
	} = $props();

	let searchOpen = $state(false);
	let query = $state('');
	let inputRef = $state<HTMLInputElement | null>(null);

	$effect(() => {
		if (searchOpen && inputRef) inputRef.focus();
	});

	function exitSearch() {
		searchOpen = false;
		query = '';
	}

	function handleSearchBlur() {
		// Keep the inline field open while it still filters; collapse only when empty.
		if (!query.trim()) exitSearch();
	}

	type DetailMember =
		| { kind: 'node'; tag: string; node: MobileNodeItem }
		| { kind: 'subgroup'; tag: string; subGroup: MobilePolicyGroup; selectedNode?: MobileNodeItem }
		| { kind: 'builtin'; tag: string };

	const nodesByTag = $derived(new Map(mobileApp.visibleNodes.map((node) => [node.tag, node])));
	const groupsByName = $derived(new Map(mobileApp.groups.map((g) => [g.name, g])));

	const group = $derived(
		(groupName ? mobileApp.groups.find((g) => g.name === groupName) : undefined) ??
			mobileApp.groups[0],
	);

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

	function resolveGroupSelectedNode(
		target: MobilePolicyGroup | undefined,
		visited = new Set<string>(),
	): MobileNodeItem | undefined {
		if (!target || visited.has(target.name)) return undefined;
		visited.add(target.name);
		if (!target.selected) return undefined;
		const direct = nodesByTag.get(target.selected);
		if (direct) return direct;
		const nested = groupsByName.get(target.selected);
		if (nested) return resolveGroupSelectedNode(nested, visited);
		return undefined;
	}

	const memberItems = $derived.by((): DetailMember[] => {
		if (!group) return [];
		const leafNodes: MobileNodeItem[] = [];
		const nonLeaf: DetailMember[] = [];
		const seen = new Set<string>();
		for (const tag of mobileApp.visibleGroupMemberTags(group)) {
			if (seen.has(tag)) continue;
			seen.add(tag);
			const item = nodesByTag.get(tag);
			if (item) {
				leafNodes.push(item);
				continue;
			}
			const subGroup = groupsByName.get(tag);
			if (subGroup) {
				nonLeaf.push({
					kind: 'subgroup',
					tag,
					subGroup,
					selectedNode: resolveGroupSelectedNode(subGroup),
				});
				continue;
			}
			nonLeaf.push({ kind: 'builtin', tag });
		}
		return [
			...nonLeaf,
			...sortNodes(leafNodes, mobileApp.nodeSort).map<DetailMember>((node) => ({
				kind: 'node',
				tag: node.tag,
				node,
			})),
		];
	});

	const filteredMembers = $derived.by((): DetailMember[] => {
		const keyword = query.trim().toLowerCase();
		if (!keyword) return memberItems;
		return memberItems.filter((member) => {
			const displayName =
				member.kind === 'subgroup'
					? member.subGroup.name
					: cleanNodeDisplayName(member.tag);
			return (
				displayName.toLowerCase().includes(keyword) ||
				cleanNodeDisplayName(member.tag).toLowerCase().includes(keyword) ||
				member.tag.toLowerCase().includes(keyword)
			);
		});
	});

	const isProbingGroup = $derived(group ? mobileApp.isGroupProbing(group.name) : false);
	const hasProbeRecord = $derived(group ? group.lastProbeAtMs > 0 : false);
	const selectedNode = $derived(resolveGroupSelectedNode(group));
	const isSelectedNodeProbing = $derived(
		selectedNode ? mobileApp.isNodeProbing(selectedNode.tag) : isProbingGroup,
	);
	const selectedName = $derived(
		group?.selected ? cleanNodeDisplayName(group.selected) : '未选择',
	);
	const isBuiltInStaticSelected = $derived.by(() => {
		const raw = (group?.selected ?? '').trim().toLowerCase();
		return raw === 'direct' || raw === 'reject' || raw === 'block' || raw === '直连' || raw === '拒绝';
	});
	const latencyText = $derived(
		selectedNode
			? formatLatencyText(selectedNode.delayMs, selectedNode.alive, selectedNode.probeErrorKind)
			: '—',
	);
	const groupImpact = $derived(
		group
			? computeGroupImpactScope(group.name, mobileApp.groups, mobileApp.rulesProjection)
			: null,
	);
</script>

{#snippet searchBtn()}
	{#if !searchOpen}
		<button
			data-slot="surface-button"
			data-mobile-compact=""
			data-group-member-search="closed"
			type="button"
			aria-label="搜索成员"
			class="relative -mr-[1.5px] flex h-8 w-8 flex-none items-center justify-end rounded-full text-m-muted after:absolute after:-inset-1 after:content-[''] active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => {
				searchOpen = true;
			}}
		>
			<Search size={17} strokeWidth={1.9} aria-hidden="true" />
		</button>
	{/if}
{/snippet}

{#snippet searchField()}
	<div
		data-group-member-search="open"
		class="relative flex h-[30px] w-[152px] max-w-[58%] flex-none items-center"
	>
		<Search
			size={13}
			strokeWidth={2}
			class="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-m-muted"
			aria-hidden="true"
		/>
		<Input
			bind:ref={inputRef}
			type="search"
			bind:value={query}
			placeholder="搜索成员"
			aria-label="搜索成员"
			class="h-[30px] w-full rounded-full border-0 bg-m-fill pr-7 pl-7 text-[13px] leading-[18px] font-normal tracking-normal text-m-text shadow-none placeholder:text-m-placeholder focus-visible:border-transparent focus-visible:shadow-none focus-visible:outline-none"
			onblur={handleSearchBlur}
		/>
		{#if query.length > 0}
			<button
				data-slot="surface-button"
				data-mobile-compact=""
				type="button"
				aria-label="清空搜索"
				class="absolute top-1/2 right-0.5 grid size-6 -translate-y-1/2 place-items-center rounded-full text-m-muted active:bg-m-line focus-visible:outline-none"
				onpointerdown={(event) => event.preventDefault()}
				onclick={exitSearch}
			>
				<X size={13} strokeWidth={2} aria-hidden="true" />
			</button>
		{/if}
	</div>
{/snippet}

{#snippet probeBtn()}
	{#if group}
		{@const isProbeDisabled = mobileApp.isProbeBusy}
		<button
			data-slot="surface-button"
			data-group-probe-state={isProbingGroup ? 'probing' : hasProbeRecord ? 'reprobe' : 'idle'}
			type="button"
			disabled={isProbeDisabled}
			aria-busy={isProbeDisabled}
			aria-label={isProbeDisabled ? '测速中' : hasProbeRecord ? `重新测速 ${group.name}` : `测速分组 ${group.name}`}
			class="inline-flex min-h-11 min-w-11 items-center justify-center gap-1 rounded-full px-2.5 text-[16px] leading-[22px] font-normal tracking-normal text-m-blue-text active:opacity-70 disabled:cursor-not-allowed disabled:text-m-disabled-fg disabled:opacity-65 disabled:active:opacity-65 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => {
				if (isProbeDisabled) return;
				mobileApp.startNodeProbe(group.name, undefined, 'toast');
			}}
		>
			{#if isProbingGroup || isProbeDisabled}
				<LoaderCircle size={14} strokeWidth={2.2} class="animate-spin" aria-hidden="true" />
				<span>测速中</span>
			{:else if hasProbeRecord}
				<span>重测</span>
			{:else}
				<span>测速</span>
			{/if}
		</button>
	{/if}
{/snippet}

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<MobileSubHeader title={group?.name ?? '策略组'} right={probeBtn} />

	<div class="min-h-0 flex-1 overflow-y-auto pt-2 [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		{#if !group}
			<Card variant="mobile" class="mx-4 mt-2 px-5 py-8 text-center">
				<p class="text-[16px] leading-[22px] font-medium tracking-normal text-m-text">未找到对应策略组</p>
				<p class="mt-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">请返回节点列表重新选择。</p>
			</Card>
		{:else}
			<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3">
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-3 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">当前节点</span>
					<span class="min-w-0 truncate text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{selectedName}{#if !isBuiltInStaticSelected}{' · '}{#if isSelectedNodeProbing}
								<span class="font-medium text-m-blue-text">测速中</span>
							{:else}
								<span class="font-num tnum font-normal {latencyColorClass(selectedNode?.delayMs, selectedNode?.alive)}">{latencyText}</span>
							{/if}
						{/if}
					</span>
				</div>
				{#if groupImpact}
					<div
						data-group-impact-scope=""
						class="m-divider-row flex flex-col gap-1 px-4 py-3"
					>
						<div class="flex items-center justify-between gap-2">
							<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">影响范围</span>
							{#if groupImpact.isPrimaryExit}
								<span class="inline-flex flex-none items-center rounded-[5px] bg-m-blue-soft px-1.5 py-0.5 text-[11px] leading-[14px] font-semibold text-m-blue-text">
									主出口
								</span>
							{/if}
						</div>
						<p class="text-[13px] leading-[19px] font-normal tracking-normal text-m-sub">
							{groupImpact.summaryText}
						</p>
					</div>
				{/if}
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-3 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">上次测速</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{group.lastProbeAtMs > 0 ? formatRelativeUpdated(group.lastProbeAtMs) : '未测速'}
					</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-3 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">成员</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{memberItems.length} 个节点
					</span>
				</div>
			</Card>

			<Card variant="mobile" class="mx-4 pb-1.5">
				<div class="flex items-center justify-between gap-3 px-4 pt-3 pb-2">
					<div class="min-w-0 flex-1">
						<div class="truncate text-[17px] leading-[22px] font-semibold tracking-normal text-m-text">成员</div>
						<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
							点选即可切换当前出站
						</div>
					</div>
					{#if searchOpen}
						{@render searchField()}
					{:else}
						{@render searchBtn()}
					{/if}
				</div>

				{#if memberItems.length === 0}
					<p class="px-4 py-5 text-center text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						该策略组暂无成员节点
					</p>
				{:else if filteredMembers.length === 0}
					<p class="px-4 py-5 text-center text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						没有匹配的节点
					</p>
				{:else}
					<div class="m-divider-list m-divider-inset-badge">
						{#each filteredMembers as member (member.tag)}
							{@const isSelected = group.selected === member.tag}
							<div class="m-divider-row px-2 py-0.5">
								<button
									data-slot="surface-button"
									type="button"
									disabled={mobileApp.isSelectingNode}
									aria-pressed={isSelected}
									class="flex min-h-[54px] w-full items-center gap-2.5 rounded-[var(--m-r-row)] px-2 py-2 text-left transition-colors active:opacity-75 disabled:cursor-not-allowed disabled:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue {isSelected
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
											<span class="block truncate text-[16px] leading-[22px] font-medium tracking-normal text-m-text">
												{cleanNodeDisplayName(member.node.tag)}
											</span>
											<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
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
												class="font-num tnum flex-none text-[13px] leading-[18px] font-normal tracking-normal {latencyColorClass(member.node.delayMs, member.node.alive)}"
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
											<span class="block truncate text-[16px] leading-[22px] font-medium tracking-normal text-m-text">
												{member.subGroup.name}
											</span>
											<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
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
												class="font-num tnum flex-none text-[13px] leading-[18px] font-normal tracking-normal {latencyColorClass(member.selectedNode.delayMs, member.selectedNode.alive)}"
											>
												{formatLatencyText(member.selectedNode.delayMs, member.selectedNode.alive, member.selectedNode.probeErrorKind)}
											</span>
										{:else}
											<span class="font-num tnum flex-none text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
												—
											</span>
										{/if}
									{:else}
										<RegionBadge name={member.tag} size="sm" />
										<span class="min-w-0 flex-1 truncate text-[16px] leading-[22px] font-medium tracking-normal text-m-text">
											{cleanNodeDisplayName(member.tag)}
										</span>
									{/if}
								</button>
							</div>
						{/each}
					</div>
				{/if}
			</Card>
		{/if}
	</div>
</div>
