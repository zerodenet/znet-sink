<script lang="ts">
	import { Activity, ArrowDown, ArrowUp, LayoutGrid } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Progress } from '$lib/components/ui/progress';
	import * as SegmentedControl from '$lib/components/AppSegmentedControl';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import {
		buildSmoothChartPaths,
		cleanNodeDisplayName,
		formatMobileBytes,
		formatMobileBytesSplit,
	} from '$lib/features/mobile-v2/helpers';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	let period = $state<'session' | 'today'>('session');
	let dimension = $state<'node' | 'app'>('node');

	const downTotal = $derived(
		period === 'session' ? mobileApp.sessionDownloadBytes : mobileApp.todayDownloadBytes,
	);
	const upTotal = $derived(
		period === 'session' ? mobileApp.sessionUploadBytes : mobileApp.todayUploadBytes,
	);
	const downSplit = $derived(formatMobileBytesSplit(downTotal));
	const upSplit = $derived(formatMobileBytesSplit(upTotal));
	const periodSubtitle = $derived(period === 'session' ? '本次累计' : '今日累计');

	const hasActiveSeries = $derived(
		mobileApp.isConnected ||
			mobileApp.downHistory.some((v) => v > 0) ||
			mobileApp.upHistory.some((v) => v > 0),
	);
	const chartPeak = $derived(
		Math.max(...mobileApp.downHistory, ...mobileApp.upHistory, 1),
	);
	const downPath = $derived(
		buildSmoothChartPaths(mobileApp.downHistory, 360, 68, chartPeak, 10, 10),
	);
	const upPath = $derived(
		buildSmoothChartPaths(mobileApp.upHistory, 360, 68, chartPeak, 10, 10),
	);

	interface NodeTrafficItem {
		tag: string;
		displayName: string;
		totalBytes: number;
	}

	const nodeRankings = $derived.by(() => {
		const list: NodeTrafficItem[] = mobileApp.nodes
			.map((node) => ({
				tag: node.tag,
				displayName: cleanNodeDisplayName(node.tag),
				totalBytes:
					period === 'session'
						? node.sessionUploadBytes + node.sessionDownloadBytes
						: node.todayUploadBytes + node.todayDownloadBytes,
			}))
			.filter((item) => item.totalBytes > 0)
			.sort((a, b) => b.totalBytes - a.totalBytes);
		return list;
	});

	const grandTotal = $derived(
		nodeRankings.reduce((sum, item) => sum + item.totalBytes, 0),
	);
	const topNodeBytes = $derived(nodeRankings[0]?.totalBytes ?? 1);
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="流量统计" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		<!-- Period Segmented Control -->
		<div class="mx-4 mb-2.5 flex-none">
			<SegmentedControl.Root
				variant="mobile"
				value={period}
				onValueChange={(v) => {
					if (v === 'session' || v === 'today') period = v;
				}}
				aria-label="统计周期"
			>
				<SegmentedControl.Item value="session" size="mobile">本次</SegmentedControl.Item>
				<SegmentedControl.Item value="today" size="mobile">今日</SegmentedControl.Item>
			</SegmentedControl.Root>
		</div>

		<!-- Main Summary Card -->
		<Card variant="mobile" class="mx-4 mb-2.5 flex-none px-4 pt-3 pb-2.5">
			<div class="flex items-start justify-between gap-3">
				<div class="min-w-0">
					<span class="inline-flex items-center gap-1 text-[11px] leading-[1.25] font-medium tracking-[0.02em] text-m-muted">
						<ArrowDown size={13} strokeWidth={2.4} aria-hidden="true" />
						下载
					</span>
					<div class="mt-0.5 flex items-baseline gap-1">
						<span
							class="font-num tnum text-[24px] leading-[1.1] font-semibold tracking-[-0.03em] {downTotal > 0
								? 'text-[#1C1C1E] m-dark:text-m-text m-orange:text-m-text m-pink:text-m-text m-lavender:text-m-text'
								: 'text-m-muted'}"
						>
							{downSplit.value}
						</span>
						<span class="text-[11px] leading-[1.25] font-medium tracking-[0.02em] text-m-muted">{downSplit.unit}</span>
					</div>
					<span class="mt-0.5 block text-[11px] leading-[1.25] font-normal text-m-muted">{periodSubtitle}</span>
				</div>

				<div class="min-w-0 text-right">
					<span class="inline-flex items-center gap-1 text-[11px] leading-[1.25] font-medium tracking-[0.02em] text-m-muted">
						<ArrowUp size={13} strokeWidth={2.4} aria-hidden="true" />
						上传
					</span>
					<div class="mt-0.5 flex items-baseline justify-end gap-1">
						<span
							class="font-num tnum text-[24px] leading-[1.1] font-semibold tracking-[-0.03em] {upTotal > 0
								? 'text-[#1C1C1E] m-dark:text-m-text m-orange:text-m-text m-pink:text-m-text m-lavender:text-m-text'
								: 'text-m-muted'}"
						>
							{upSplit.value}
						</span>
						<span class="text-[11px] leading-[1.25] font-medium tracking-[0.02em] text-m-muted">{upSplit.unit}</span>
					</div>
					<span class="mt-0.5 block text-[11px] leading-[1.25] font-normal text-m-muted">{periodSubtitle}</span>
				</div>
			</div>

			<div class="font-num tnum mt-3 mb-1 flex items-center justify-between text-[11px] leading-[1.25] font-medium tracking-[0.02em] text-m-muted">
				<span>近 60 秒速率</span>
			</div>

			<svg
				class="block h-[68px] w-full overflow-visible"
				viewBox="0 0 360 68"
				aria-hidden="true"
			>
				<defs>
					<linearGradient id="traffic-stats-grad" x1="0" y1="0" x2="0" y2="1">
						<stop
							offset="0"
							stop-color="var(--m-accent-vivid)"
							stop-opacity={hasActiveSeries ? '0.10' : '0.05'}
						/>
						<stop offset="1" stop-color="var(--m-accent-vivid)" stop-opacity="0" />
					</linearGradient>
				</defs>
				<line x1="0" x2="360" y1="17" y2="17" class="stroke-m-fill" stroke-width="1" />
				<line x1="0" x2="360" y1="34" y2="34" class="stroke-m-fill" stroke-width="1" />
				<line x1="0" x2="360" y1="51" y2="51" class="stroke-m-fill" stroke-width="1" />

				{#if hasActiveSeries}
					<path d={downPath.area} fill="url(#traffic-stats-grad)" />
					<path
						d={upPath.line}
						fill="none"
						stroke="var(--m-green)"
						stroke-width="1.5"
						stroke-linecap="round"
						opacity="0.7"
					/>
					<path
						d={downPath.line}
						fill="none"
						stroke="var(--m-accent-vivid)"
						stroke-width="1.75"
						stroke-linecap="round"
					/>
					<circle cx={downPath.lastX} cy={downPath.lastY} r="2.8" fill="var(--m-accent-vivid)" />
				{:else}
					<path d="M0,51 L360,51 L360,68 L0,68 Z" fill="url(#traffic-stats-grad)" />
					<line
						x1="0"
						x2="360"
						y1="54"
						y2="54"
						stroke="var(--m-green)"
						stroke-width="1.5"
						stroke-linecap="round"
						opacity="0.45"
					/>
					<line
						x1="0"
						x2="360"
						y1="51"
						y2="51"
						stroke="var(--m-accent-vivid)"
						stroke-width="1.75"
						stroke-linecap="round"
						opacity="0.45"
					/>
				{/if}
			</svg>

			<div class="font-num tnum mt-1 flex justify-between text-[11px] leading-[1.25] font-medium tracking-[0.02em] text-m-muted">
				<span>60 秒前</span>
				<span>30 秒</span>
				<span>现在</span>
			</div>
		</Card>

		<!-- Dimension Segmented Control -->
		<div class="mx-4 mb-2.5 flex-none">
			<SegmentedControl.Root
				variant="mobile"
				value={dimension}
				onValueChange={(v) => {
					if (v === 'node' || v === 'app') dimension = v;
				}}
				aria-label="分布维度"
			>
				<SegmentedControl.Item value="node" size="mobile">按节点</SegmentedControl.Item>
				<SegmentedControl.Item value="app" size="mobile">按应用</SegmentedControl.Item>
			</SegmentedControl.Root>
		</div>

		{#if dimension === 'node'}
			{#if grandTotal > 0}
				<Card variant="mobile" class="mx-4 mb-2.5 flex-none">
					{#each nodeRankings as item (item.tag)}
						<div class="border-b-[0.5px] border-m-line px-4 py-2.5 last:border-b-0">
							<div class="flex items-center justify-between gap-2">
								<span class="min-w-0 flex-1 truncate text-[15px] leading-[1.35] font-semibold tracking-[-0.01em] text-m-text">
									{item.displayName}
								</span>
								<span class="font-num tnum flex-none text-[14px] leading-[1.35] font-medium text-m-body">
									{formatMobileBytes(item.totalBytes)}
								</span>
							</div>
							<Progress variant="mobile" value={item.totalBytes} max={topNodeBytes} class="mt-2 h-1.5" />
						</div>
					{/each}
				</Card>
			{:else}
				<Card variant="mobile" class="mx-4 mb-2.5 flex-none px-5 py-7 text-center">
					<div class="mb-2 flex justify-center text-m-dim" aria-hidden="true">
						<Activity size={28} strokeWidth={1.6} />
					</div>
					<div class="text-[15px] leading-[1.35] font-semibold tracking-[-0.01em] text-m-text">暂无节点流量</div>
					<p class="mt-1.5 text-[12px] leading-[1.45] font-normal text-m-muted">
						连接并产生流量后，将在此展示各节点累计流量占比。
					</p>
				</Card>
			{/if}
		{:else}
			<div
				class="mx-4 mb-2.5 flex flex-none items-start gap-2 rounded-[14px] bg-m-note-bg px-4 py-2.5 text-[12px] leading-[1.45] font-normal text-m-note-fg"
			>
				<span
					class="mt-0.5 inline-flex h-[18px] flex-none items-center rounded-[6px] bg-[#FFE8BC] px-1.5 text-[11px] leading-[1.25] font-semibold tracking-[0.02em] text-[#8A5A00] m-dark:bg-[#3E2F16] m-dark:text-m-note-fg m-orange:bg-[#F3DFB5] m-orange:text-m-note-fg m-pink:bg-[#F3DFB5] m-pink:text-m-note-fg m-lavender:bg-[#F6E2CF] m-lavender:text-m-note-fg"
				>
					待内核支持
				</span>
				<span>按应用流量汇总能力接入中，暂无法按应用拆分统计。</span>
			</div>

			<Card variant="mobile" class="mx-4 mb-2.5 flex-none px-5 py-7 text-center">
				<div class="mb-2 flex justify-center text-m-dim" aria-hidden="true">
					<LayoutGrid size={28} strokeWidth={1.6} />
				</div>
				<div class="text-[15px] leading-[1.35] font-semibold tracking-[-0.01em] text-m-text">暂无应用分布</div>
				<p class="mt-1.5 text-[12px] leading-[1.45] font-normal text-m-muted">
					可先切换到「按节点」查看流量占比。
				</p>
			</Card>
		{/if}
	</div>
</div>
