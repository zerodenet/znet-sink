<script lang="ts">
	import { Check, Layers } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import MobileSubHeader from '$lib/components/mobile-v2/shared/MobileSubHeader.svelte';
	import RegionBadge from '$lib/components/mobile-v2/shared/RegionBadge.svelte';
	import type { MobileNodeItem, MobilePolicyGroup } from '$lib/features/mobile-v2/demo-data';
	import {
		cleanNodeDisplayName,
		formatGroupKindLabel,
		formatLatencyText,
		formatProtocolSummary,
		formatRelativeUpdated,
		latencyTone,
	} from '$lib/features/mobile-v2/helpers';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { mobileApp, type NodeSortBy } from '$lib/features/mobile-v2/state.svelte';

	let {
		groupName,
	}: {
		groupName?: string;
	} = $props();

	type DetailMember =
		| { kind: 'node'; tag: string; node: MobileNodeItem }
		| { kind: 'subgroup'; tag: string; subGroup: MobilePolicyGroup }
		| { kind: 'builtin'; tag: string };

	const nodesByTag = $derived(new Map(mobileApp.nodes.map((node) => [node.tag, node])));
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

	const memberItems = $derived.by((): DetailMember[] => {
		if (!group) return [];
		const leafNodes: MobileNodeItem[] = [];
		const nonLeaf: DetailMember[] = [];
		const seen = new Set<string>();
		for (const tag of group.members) {
			if (seen.has(tag)) continue;
			seen.add(tag);
			const item = nodesByTag.get(tag);
			if (item) {
				leafNodes.push(item);
				continue;
			}
			const subGroup = groupsByName.get(tag);
			if (subGroup) {
				nonLeaf.push({ kind: 'subgroup', tag, subGroup });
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

	const selectedNode = $derived(group?.selected ? nodesByTag.get(group.selected) : undefined);
	const selectedName = $derived(
		group?.selected ? cleanNodeDisplayName(group.selected) : '未选择',
	);
	const latencyText = $derived(
		selectedNode ? formatLatencyText(selectedNode.delayMs, selectedNode.alive) : '—',
	);
</script>

{#snippet probeBtn()}
	{#if group}
		<button
			data-slot="surface-button"
			type="button"
			class="inline-flex min-h-11 min-w-11 items-center justify-center rounded-full px-2.5 text-[16px] leading-[20px] font-normal tracking-normal text-m-blue active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => {
				mobileApp.startNodeProbe(group.name);
				mobileNav.open('node-probe', { group: group.name });
			}}
		>
			测速
		</button>
	{/if}
{/snippet}

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<MobileSubHeader title={group?.name ?? '策略组'} right={probeBtn} />

	<div class="min-h-0 flex-1 overflow-y-auto [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		{#if !group}
			<Card variant="mobile" class="mx-4 mt-2 px-5 py-8 text-center">
				<p class="text-[17px] leading-[22px] font-semibold tracking-normal text-m-text">未找到对应策略组</p>
				<p class="mt-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">请返回节点列表重新选择。</p>
			</Card>
		{:else}
			<Card variant="mobile" class="mx-4 mb-3">
				<div class="flex min-h-[48px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3 last:border-b-0">
					<span class="flex-none text-[15px] leading-[20px] font-normal tracking-normal text-m-text">类型</span>
					<span class="text-right text-[14px] leading-[20px] font-normal tracking-normal text-m-muted">{formatGroupKindLabel(group.kind)}</span>
				</div>
				<div class="flex min-h-[48px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3 last:border-b-0">
					<span class="flex-none text-[15px] leading-[20px] font-normal tracking-normal text-m-text">当前节点</span>
					<span class="min-w-0 truncate text-right text-[14px] leading-[20px] font-normal tracking-normal text-m-muted">
						{selectedName} · <span class="font-num tnum font-normal">{latencyText}</span>
					</span>
				</div>
				<div class="flex min-h-[48px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3 last:border-b-0">
					<span class="flex-none text-[15px] leading-[20px] font-normal tracking-normal text-m-text">上次测速</span>
					<span class="font-num tnum text-right text-[14px] leading-[20px] font-normal tracking-normal text-m-muted">
						{group.lastProbeAtMs > 0 ? formatRelativeUpdated(group.lastProbeAtMs) : '未测速'}
					</span>
				</div>
				<div class="flex min-h-[48px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3 last:border-b-0">
					<span class="flex-none text-[15px] leading-[20px] font-normal tracking-normal text-m-text">成员</span>
					<span class="font-num tnum text-right text-[14px] leading-[20px] font-normal tracking-normal text-m-muted">
						{memberItems.length} 个成员
					</span>
				</div>
			</Card>

			<Card variant="mobile" class="mx-4 pb-1.5">
				<div class="px-4 pt-3 pb-2">
					<div class="text-[17px] leading-[22px] font-semibold tracking-normal text-m-text">成员</div>
					<div class="mt-0.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						点选即可切换当前出站
					</div>
				</div>

				{#if memberItems.length === 0}
					<p class="px-4 py-5 text-center text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						该策略组暂无成员节点
					</p>
				{:else}
					{#each memberItems as member (member.tag)}
						{@const isSelected = group.selected === member.tag}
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
								onclick={() => void mobileApp.selectNodeInGroup(group.name, member.tag)}
							>
								<span class="grid w-5 flex-none place-items-center text-m-blue" aria-hidden="true">
									{#if isSelected}
										<Check size={17} strokeWidth={2.4} />
									{/if}
								</span>
								{#if member.kind === 'node'}
									<RegionBadge name={member.node.tag} size="sm" />
									<span class="min-w-0 flex-1">
										<span class="block truncate text-[16px] leading-[22px] tracking-normal text-m-text {isSelected ? 'font-medium' : 'font-normal'}">
											{cleanNodeDisplayName(member.node.tag)}
										</span>
										<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
											{formatProtocolSummary(member.node.protocol, member.node.transport, member.node.security)}
										</span>
									</span>
									<span
										class="font-num tnum flex-none text-[13px] leading-[18px] font-normal tracking-normal {latencyColorClass(member.node.delayMs, member.node.alive)}"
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
										<span class="block truncate text-[16px] leading-[22px] tracking-normal text-m-text {isSelected ? 'font-medium' : 'font-normal'}">
											{member.subGroup.name}
										</span>
										<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
											策略组 · {formatGroupKindLabel(member.subGroup.kind)}{member.subGroup.selected
												? ` · ${cleanNodeDisplayName(member.subGroup.selected)}`
												: ''}
										</span>
									</span>
								{:else}
									<RegionBadge name={member.tag} size="sm" />
									<span class="min-w-0 flex-1 truncate text-[16px] leading-[22px] tracking-normal text-m-text {isSelected ? 'font-medium' : 'font-normal'}">
										{cleanNodeDisplayName(member.tag)}
									</span>
								{/if}
							</button>
						</div>
					{/each}
				{/if}
			</Card>
		{/if}
	</div>
</div>
