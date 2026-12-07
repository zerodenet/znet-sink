<script lang="ts">
	import { onMount } from 'svelte';
	import { Check, Search, X } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import RegionBadge from '$lib/components/mobile-v2/shared/RegionBadge.svelte';
	import type { MobileNodeItem } from '$lib/features/mobile-v2/demo-data';
	import {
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

	const filtered = $derived.by(() => {
		const keyword = query.trim().toLowerCase();
		const matched = keyword
			? mobileApp.nodes.filter((node) => {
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
			: mobileApp.nodes;
		return sortNodes(matched, mobileApp.nodeSort);
	});

	const currentSelectedTag = $derived(mobileApp.currentNode?.tag ?? '');

	async function handleSelectNode(node: MobileNodeItem) {
		const primaryGroup =
			mobileApp.groups.find((g) => g.members.includes(node.tag))?.name ??
			node.groups[0] ??
			mobileApp.activeGroupName;
		await mobileApp.selectNodeInGroup(primaryGroup, node.tag);
		mobileNav.back();
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<header class="flex flex-none items-center gap-2 px-4 pt-3 pb-2.5">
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
				class="h-11 rounded-[12px] border-0 bg-m-card pl-9 pr-11 text-[15px] leading-[20px] font-normal tracking-normal text-m-text shadow-[0_0_0_2px_rgba(0,122,255,0.18)] placeholder:text-m-muted focus-visible:border-transparent focus-visible:shadow-[0_0_0_2px_rgba(0,122,255,0.32)] m-dark:shadow-[0_0_0_2px_rgba(61,155,255,0.28)] m-dark:focus-visible:shadow-[0_0_0_2px_rgba(61,155,255,0.45)] m-orange:shadow-[0_0_0_2px_rgba(191,63,10,0.18)] m-orange:focus-visible:shadow-[0_0_0_2px_rgba(191,63,10,0.32)] m-pink:shadow-[0_0_0_2px_rgba(176,36,90,0.18)] m-pink:focus-visible:shadow-[0_0_0_2px_rgba(176,36,90,0.32)] m-lavender:shadow-[0_0_0_2px_rgba(82,66,184,0.18)] m-lavender:focus-visible:shadow-[0_0_0_2px_rgba(82,66,184,0.32)]"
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
						<X size={15} strokeWidth={2.2} />
					</span>
				</button>
			{/if}
		</div>

		<button
			data-slot="surface-button"
			type="button"
			class="-mr-1 inline-flex min-h-11 min-w-11 flex-none items-center justify-center rounded-full px-2 text-[16px] leading-[20px] font-normal tracking-normal text-m-blue active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => mobileNav.back()}
		>
			取消
		</button>
	</header>

	<div class="min-h-0 flex-1 overflow-y-auto [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		<div class="font-num tnum shrink-0 px-7 pt-2 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			{filtered.length} 个结果
		</div>

		{#if filtered.length === 0}
			<Card variant="mobile" class="mx-4 px-5 py-8 text-center">
				<p class="text-[17px] leading-[22px] font-semibold tracking-normal text-m-text">未找到匹配的节点</p>
				<p class="mt-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					可按地区名称、协议类型或策略组关键词搜索。
				</p>
			</Card>
		{:else}
			<Card variant="mobile" class="mx-4 py-1">
				{#each filtered as node (node.tag)}
					{@const isSelected = currentSelectedTag === node.tag}
					<div
						class="mx-2 flex min-h-[58px] items-center gap-1.5 rounded-[12px] px-2 py-2 {isSelected
							? 'bg-m-bg'
							: ''}"
					>
						<button
							data-slot="surface-button"
							type="button"
							aria-pressed={isSelected}
							class="flex min-w-0 flex-1 items-center gap-2 rounded-[10px] py-0.5 text-left active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleSelectNode(node)}
						>
							<span class="grid w-5 flex-none place-items-center text-m-blue" aria-hidden="true">
								{#if isSelected}
									<Check size={17} strokeWidth={2.4} />
								{/if}
							</span>
							<RegionBadge name={node.tag} size="sm" />
							<span class="min-w-0 flex-1">
								<span class="block truncate text-[16px] leading-[22px] tracking-normal text-m-text {isSelected ? 'font-medium' : 'font-normal'}">
									{cleanNodeDisplayName(node.tag)}
								</span>
								<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
									{formatProtocolSummary(node.protocol, node.transport, node.security)}
								</span>
							</span>
							<span
								class="font-num tnum flex-none text-[13px] leading-[18px] font-normal tracking-normal {latencyColorClass(node.delayMs, node.alive)}"
							>
								{formatLatencyText(node.delayMs, node.alive)}
							</span>
						</button>
					</div>
				{/each}
			</Card>
		{/if}
	</div>
</div>
