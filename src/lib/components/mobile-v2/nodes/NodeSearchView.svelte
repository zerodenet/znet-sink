<script lang="ts">
	import { onMount } from 'svelte';
	import { Check, Search, X } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import RegionBadge from '$lib/components/mobile-v2/shared/RegionBadge.svelte';
	import type { MobileNodeItem } from '$lib/features/mobile-v2/demo-data';
	import {
		EN_BASE_COLLATOR,
		ZH_CN_COLLATOR,
		cleanNodeDisplayName,
		extractNodeRegion,
		formatLatencyText,
		formatProtocolSummary,
		latencyTone,
	} from '$lib/features/mobile-v2/helpers';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { mobileApp, type NodeSortBy } from '$lib/features/mobile-v2/state.svelte';

	let query = $state('');
	let inputRef = $state<HTMLInputElement | null>(null);
	let scrolled = $state(false);

	onMount(() => {
		inputRef?.focus();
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

	const filtered = $derived.by(() => {
		const visibleNodes = mobileApp.visibleNodes;
		const keyword = query.trim().toLowerCase();
		const matched = keyword
			? visibleNodes.filter((node) => {
					const displayName = cleanNodeDisplayName(node.tag).toLowerCase();
					const regionCode = (extractNodeRegion(node.tag).code ?? '').toLowerCase();
					const protocolSummary = formatProtocolSummary(
						node.protocol,
						node.transport,
						node.security,
					).toLowerCase();
					return (
						node.tag.toLowerCase().includes(keyword) ||
						displayName.includes(keyword) ||
						regionCode.includes(keyword) ||
						node.protocol.toLowerCase().includes(keyword) ||
						node.transport.toLowerCase().includes(keyword) ||
						node.security.toLowerCase().includes(keyword) ||
						protocolSummary.includes(keyword) ||
						node.groups.some((groupName) => groupName.toLowerCase().includes(keyword))
					);
				})
			: visibleNodes;
		return sortNodes(matched, mobileApp.nodeSort);
	});

	const currentSelectedTag = $derived(mobileApp.currentNode?.tag ?? '');

	async function handleSelectNode(node: MobileNodeItem) {
		if (mobileApp.isSelectingNode) return;
		const primaryGroup =
			mobileApp.groups.find((g) => g.members.includes(node.tag))?.name ??
			node.groups[0] ??
			mobileApp.activeGroupName;
		await mobileApp.selectNodeInGroup(primaryGroup, node.tag);
		mobileNav.back();
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<header
		class="relative z-10 flex flex-none items-center gap-2 bg-m-bg px-4 pt-[calc(env(safe-area-inset-top,0px)+8px)] pb-2.5 transition-shadow duration-150 {scrolled
			? 'shadow-[0_0.5px_0_var(--m-line)]'
			: ''}"
	>
		<div class="relative min-w-0 flex-1">
			<Search
				size={16}
				strokeWidth={2}
				class="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-m-muted"
				aria-hidden="true"
			/>
			<Input
				bind:ref={inputRef}
				type="search"
				bind:value={query}
				placeholder="搜索节点、地区或协议"
				aria-label="搜索节点"
				class="h-11 rounded-[var(--m-r-inner)] border-0 bg-m-card pl-9 pr-11 text-[16px] leading-[22px] font-normal tracking-normal text-m-text shadow-(--m-card-shadow) placeholder:text-m-placeholder focus-visible:border-transparent focus-visible:shadow-(--m-card-active-ring) focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue"
			/>
			{#if query.length > 0}
				<button
					data-slot="surface-button"
					type="button"
					aria-label="清空搜索"
					class="absolute top-1/2 right-0 grid size-11 -translate-y-1/2 place-items-center rounded-full text-m-muted focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => {
						query = '';
						inputRef?.focus();
					}}
				>
					<span class="grid size-7 place-items-center rounded-full active:bg-m-fill" aria-hidden="true">
						<X size={16} strokeWidth={2} />
					</span>
				</button>
			{/if}
		</div>

		<button
			data-slot="surface-button"
			type="button"
			class="-mr-1 inline-flex min-h-11 min-w-11 flex-none items-center justify-center rounded-full px-2 text-[16px] leading-[22px] font-normal tracking-normal text-m-blue-text active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => mobileNav.back()}
		>
			取消
		</button>
	</header>

	<div
		onscroll={(e) => {
			scrolled = e.currentTarget.scrollTop > 0;
		}}
		class="min-h-0 flex-1 overflow-y-auto [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]"
	>
		<div class="font-num tnum shrink-0 px-8 pt-2 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
			{filtered.length} 个结果
		</div>

		{#if filtered.length === 0}
			<Card variant="mobile" class="mx-4 px-5 py-8 text-center">
				<p class="text-[16px] leading-[22px] font-medium tracking-normal text-m-text">未找到匹配的节点</p>
				<p class="mt-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					可按地区名称、协议类型或策略组关键词搜索。
				</p>
			</Card>
		{:else}
			<Card variant="mobile" class="m-divider-list m-divider-inset-badge mx-4 py-1">
				{#each filtered as node (node.tag)}
					{@const isSelected = currentSelectedTag === node.tag}
					<div class="m-divider-row px-2 py-0.5">
						<button
							data-slot="surface-button"
							type="button"
							disabled={mobileApp.isSelectingNode}
							aria-pressed={isSelected}
							class="flex min-h-[54px] w-full items-center gap-2.5 rounded-[var(--m-r-row)] px-2 py-2 text-left transition-colors active:opacity-75 disabled:cursor-not-allowed disabled:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue {isSelected
								? 'bg-m-fill'
								: ''}"
							onclick={() => void handleSelectNode(node)}
						>
							<span class="grid w-4 flex-none place-items-center text-m-blue" aria-hidden="true">
								{#if isSelected}
									<Check size={16} strokeWidth={2} />
								{/if}
							</span>
							<RegionBadge name={node.tag} size="sm" />
							<span class="min-w-0 flex-1">
								<span class="block truncate text-[16px] leading-[22px] font-medium tracking-normal text-m-text">
									{cleanNodeDisplayName(node.tag)}
								</span>
								<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
									{formatProtocolSummary(node.protocol, node.transport, node.security)}
								</span>
							</span>
							<span
								class="font-num tnum flex-none text-[13px] leading-[18px] font-normal tracking-normal {latencyColorClass(node.delayMs, node.alive)}"
							>
								{formatLatencyText(node.delayMs, node.alive, node.probeErrorKind)}
							</span>
						</button>
					</div>
				{/each}
			</Card>
		{/if}
	</div>
</div>
