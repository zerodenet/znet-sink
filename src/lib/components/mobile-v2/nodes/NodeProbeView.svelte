<script lang="ts">
	import { Check } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Progress } from '$lib/components/ui/progress';
	import MobileSubHeader from '$lib/components/mobile-v2/shared/MobileSubHeader.svelte';
	import RegionBadge from '$lib/components/mobile-v2/shared/RegionBadge.svelte';
	import type { MobileNodeItem } from '$lib/features/mobile-v2/demo-data';
	import {
		cleanNodeDisplayName,
		formatLatencyText,
		formatProtocolSummary,
		latencyTone,
	} from '$lib/features/mobile-v2/helpers';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';

	let {
		groupName,
	}: {
		groupName?: string;
	} = $props();

	const nodesByTag = $derived(new Map(mobileApp.nodes.map((node) => [node.tag, node])));

	const targetGroup = $derived(
		groupName ? mobileApp.groups.find((g) => g.name === groupName) : undefined,
	);

	const activeGroup = $derived(
		targetGroup ??
			mobileApp.groups.find((g) => g.name === mobileApp.activeGroupName) ??
			mobileApp.groups[0],
	);

	const targetNodes = $derived.by(() => {
		if (targetGroup) {
			const resolved: MobileNodeItem[] = [];
			for (const tag of targetGroup.members) {
				const item = nodesByTag.get(tag);
				if (item) resolved.push(item);
			}
			return resolved;
		}
		return mobileApp.nodes;
	});

	const selectedTag = $derived(activeGroup?.selected ?? mobileApp.currentNode?.tag ?? '');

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

	let aborted = $state(false);

	$effect(() => {
		if (mobileApp.probe.running) {
			aborted = false;
		}
	});

	const isAborted = $derived(
		!mobileApp.probe.running &&
			(mobileApp.probeAborted ||
				aborted ||
				(mobileApp.probe.total > 0 && mobileApp.probe.done < mobileApp.probe.total)),
	);

	const bannerTitle = $derived(
		mobileApp.probe.running ? '正在测速' : isAborted ? '已中止测速' : '测速完成',
	);

	function resolveNodeStatus(tag: string): 'waiting' | 'running' | 'done' | 'aborted' {
		const status = mobileApp.probe.statusByTag[tag];
		if (mobileApp.probe.running) {
			return status ?? 'waiting';
		}
		if (isAborted && status && status !== 'done') {
			return 'aborted';
		}
		return status ?? 'done';
	}

	function handleStopProbe() {
		aborted = true;
		mobileApp.stopNodeProbe(true, true);
	}

	function handleRestartProbe() {
		aborted = false;
		mobileApp.startNodeProbe(groupName);
	}

	async function handleSelectNode(node: MobileNodeItem) {
		const group =
			targetGroup?.name ??
			mobileApp.groups.find((g) => g.members.includes(node.tag))?.name ??
			node.groups[0] ??
			mobileApp.activeGroupName;
		await mobileApp.selectNodeInGroup(group, node.tag);
	}
</script>

{#snippet stopOrRestartBtn()}
	{#if mobileApp.probe.running}
		<button
			data-slot="surface-button"
			type="button"
			class="inline-flex min-h-11 min-w-11 items-center justify-center rounded-full px-2.5 text-[16px] leading-[22px] font-normal tracking-normal text-m-red-text active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={handleStopProbe}
		>
			停止
		</button>
	{:else}
		<button
			data-slot="surface-button"
			type="button"
			class="inline-flex min-h-11 min-w-11 items-center justify-center rounded-full px-2.5 text-[16px] leading-[22px] font-normal tracking-normal text-m-blue-text active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={handleRestartProbe}
		>
			重测
		</button>
	{/if}
{/snippet}

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<MobileSubHeader title="节点测速" right={stopOrRestartBtn} />

	<div class="min-h-0 flex-1 overflow-y-auto pt-2 [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		<Card variant="mobile" class="mx-4 mb-3 px-4 py-3">
			<div class="flex items-baseline justify-between gap-2">
				<strong
					class="text-[17px] leading-[22px] font-semibold tracking-normal {isAborted
						? 'text-m-sub'
						: 'text-m-text'}"
				>
					{bannerTitle}
				</strong>
				<span class="font-num tnum text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					{isAborted ? `已完成 ${mobileApp.probe.done} / ${mobileApp.probe.total}` : `${mobileApp.probe.done} / ${mobileApp.probe.total}`}
				</span>
			</div>
			<Progress
				variant="mobile"
				value={mobileApp.probe.done}
				max={Math.max(1, mobileApp.probe.total)}
				class="mt-2 h-1.5"
			/>
		</Card>

		<Card variant="mobile" class="mx-4 pb-1.5">
			<div class="flex items-baseline justify-between gap-2 px-4 pt-3 pb-2">
				<span class="truncate text-[17px] leading-[22px] font-semibold tracking-normal text-m-text">
					{targetGroup?.name ?? '全部节点'}
				</span>
				<span class="flex-none text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					{#if targetGroup}
						{targetGroup.kind} · <span class="font-num tnum">{targetNodes.length} 个节点</span>
					{:else}
						<span class="font-num tnum">{targetNodes.length} 个节点</span>
					{/if}
				</span>
			</div>

			{#if targetNodes.length === 0}
				<p class="px-4 py-6 text-center text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">暂无可测速节点</p>
			{:else}
				<div class="m-divider-list m-divider-inset-badge">
					{#each targetNodes as node (node.tag)}
						{@const isSelected = selectedTag === node.tag}
						{@const status = resolveNodeStatus(node.tag)}
						<div class="m-divider-row px-2 py-0.5">
							<button
								data-slot="surface-button"
								type="button"
								aria-pressed={isSelected}
								class="flex min-h-[54px] w-full items-center gap-2.5 rounded-[var(--m-r-row)] px-2 py-2 text-left transition-colors active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue {isSelected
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
								{#if status === 'running'}
									<span class="flex-none text-[13px] leading-[18px] font-normal tracking-normal text-m-blue-text">测速中</span>
								{:else if status === 'waiting'}
									<span class="flex-none text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">等待</span>
								{:else if status === 'aborted'}
									<span class="flex-none text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">已中止</span>
								{:else}
									<span
										class="font-num tnum flex-none text-[13px] leading-[18px] font-normal tracking-normal {latencyColorClass(node.delayMs, node.alive)}"
									>
										{formatLatencyText(node.delayMs, node.alive)}
									</span>
								{/if}
							</button>
						</div>
					{/each}
				</div>
			{/if}
		</Card>
	</div>
</div>
