<script lang="ts">
	import { Card } from '$lib/components/ui/card';
	import type { MobileConnectionItem } from '$lib/features/mobile-v2/demo-data';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { formatMobileBytes } from '$lib/features/mobile-v2/helpers';
	import {
		buildConnectionGroups,
		buildConnectionsStageModel,
		formatConnectionNodeLabel,
		formatConnectionRateBps,
		formatConnectionRuleLabel,
		isDirectTag,
		resolveConnectionAppIdentity,
		resolveConnectionHops,
		summarizeConnectionRates,
		type ConnectionFilterMode,
		type StageFocusTarget,
	} from '$lib/features/mobile-v2/connections-stage';
	import RegionBadge from '../shared/RegionBadge.svelte';
	import AppServiceIcon from './AppServiceIcon.svelte';
	import ConnectionDogStage from './ConnectionDogStage.svelte';

	const FILTER_TABS: ReadonlyArray<{ id: ConnectionFilterMode; label: string }> = [
		{ id: 'app', label: '按应用' },
		{ id: 'rule', label: '按规则' },
		{ id: 'node', label: '按节点' },
	];

	let filterMode = $state<ConnectionFilterMode>('app');
	let stageWidth = $state(366);
	let stageFocus = $state<StageFocusTarget | null>(null);
	let scrolled = $state(false);

	const visibleConnections = $derived(mobileApp.isConnected ? mobileApp.connections : []);

	const rateSummary = $derived(
		summarizeConnectionRates(
			visibleConnections,
			mobileApp.downloadBps,
			mobileApp.uploadBps,
			mobileApp.hasLiveTrafficRate,
		),
	);
	const totalDownLabel = $derived(formatConnectionRateBps(rateSummary.downBps) ?? '—');
	const totalUpLabel = $derived(formatConnectionRateBps(rateSummary.upBps) ?? '—');

	const stageModel = $derived(
		buildConnectionsStageModel(visibleConnections, {
			stageWidth,
			nodeIconStyle: mobileApp.nodeIconStyle,
			focus: stageFocus,
		}),
	);

	const displayGroups = $derived(
		buildConnectionGroups(visibleConnections, filterMode, mobileApp.nodeIconStyle),
	);

	const flatAppConnections = $derived(displayGroups.flatMap((group) => group.items));

	function handleStageFocus(target: StageFocusTarget) {
		stageFocus = target;
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<header
		class="relative z-10 shrink-0 bg-m-bg px-4 pt-[env(safe-area-inset-top,0px)] transition-shadow duration-150 {scrolled
			? 'shadow-[0_0.5px_0_var(--m-line)]'
			: ''}"
	>
		<div class="relative flex h-[48px] items-center justify-center">
			<h1 class="truncate text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">连接</h1>
		</div>
	</header>

	<div
		onscroll={(e) => {
			scrolled = e.currentTarget.scrollTop > 0;
		}}
		class="min-h-0 flex-1 overflow-y-auto pb-6 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
	>
		<!-- Live status & throughput strip -->
		<div class="mx-[14px] mb-2 flex items-center gap-[5px] whitespace-nowrap text-[12.5px] leading-[18px] text-m-sub">
			<span
				class="size-2 flex-none rounded-full {mobileApp.isConnected
					? 'bg-m-green shadow-[0_0_0_4px_rgba(52,199,89,0.16)]'
					: 'bg-m-dim'}"
				aria-hidden="true"
			></span>
			<span>{mobileApp.isConnected ? '实时' : '未连接'}</span>
			<span aria-hidden="true">·</span>
			<span class="font-num tnum font-semibold text-m-text">{mobileApp.activeConnectionCounts.total}</span>
			<span>个活动连接</span>
			<span class="font-num tnum ml-auto flex items-center gap-2 text-[11.5px] font-medium text-m-text">
				<span class="inline-flex items-center gap-0.5 whitespace-nowrap">
					<span class="font-semibold text-m-blue-text" aria-hidden="true">↓</span>
					<span>下载 {totalDownLabel}</span>
				</span>
				<span class="inline-flex items-center gap-0.5 whitespace-nowrap">
					<span class="font-semibold text-m-green-text" aria-hidden="true">↑</span>
					<span>上传 {totalUpLabel}</span>
				</span>
			</span>
		</div>

		{#if visibleConnections.length === 0}
			<Card variant="mobile" class="mx-3 rounded-[22px] px-5 py-12 text-center">
				<p class="text-[16px] leading-[22px] font-medium tracking-normal text-m-text">
					{mobileApp.isConnected ? '当前没有活动连接' : '当前未连接'}
				</p>
				<p class="mt-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					{mobileApp.isConnected
						? '发起网络请求后，这里会实时显示活动路径与连接信息。'
						: '连接代理后，这里会实时显示应用、规则与节点的活动路径。'}
				</p>
			</Card>
		{:else}
			<!-- Active route dog animation stage -->
			<ConnectionDogStage
				model={stageModel}
				dogStyle={mobileApp.connectionDogStyle}
				onResize={(w) => {
					stageWidth = w;
				}}
				onSelectFocus={handleStageFocus}
			/>

			<!-- Data Info section header + 按应用 / 按规则 / 按节点 filters -->
			<div class="flex items-baseline justify-between px-5 pt-[15px] pb-2">
				<h2 class="text-[15px] leading-[20px] font-semibold text-m-text">数据信息</h2>
				<div class="flex items-baseline gap-[14px]" role="tablist" aria-label="数据信息筛选">
					{#each FILTER_TABS as tab (tab.id)}
						{@const active = filterMode === tab.id}
						<button
							data-slot="surface-button"
							data-mobile-compact=""
							type="button"
							role="tab"
							aria-selected={active}
							onclick={() => (filterMode = tab.id)}
							class="relative whitespace-nowrap pb-1 text-[12.5px] leading-[18px] transition-colors after:absolute after:inset-x-[1px] after:bottom-0 after:h-[1.5px] after:rounded-full focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {active
								? 'font-semibold text-m-text after:bg-m-text'
								: 'font-medium text-m-muted after:bg-transparent'}"
						>
							{tab.label}
						</button>
					{/each}
				</div>
			</div>

			{#snippet connectionCard(conn: MobileConnectionItem)}
				{@const identity = resolveConnectionAppIdentity(conn)}
				{@const hops = resolveConnectionHops(conn)}
				{@const ruleLabel = formatConnectionRuleLabel(conn)}
				{@const connDownRate = formatConnectionRateBps(conn.throughputDownBps)}
				{@const connUpRate = formatConnectionRateBps(conn.throughputUpBps)}
				{@const hasRate = connDownRate !== null || connUpRate !== null}
				<button
					data-slot="surface-button"
					data-connection-card=""
					type="button"
					onclick={() => mobileNav.open('connection-detail', { flowId: conn.flowId })}
					class="block w-full rounded-[16px] bg-m-card px-[10px] pt-[7px] pb-[6px] text-left shadow-[0_6px_16px_rgba(28,28,30,0.045)] transition-opacity duration-150 active:opacity-80 m-dark:shadow-(--m-card-shadow) focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				>
					<div class="flex items-center gap-2">
						{#if identity.cardIconId}
							<span class="flex size-[28px] flex-none items-center justify-center">
								<AppServiceIcon id={identity.cardIconId} size={28} />
							</span>
						{/if}
						<div class="min-w-0 flex-1">
							<div class="truncate text-[14px] leading-[18px] font-semibold text-m-text">
								{conn.host}{#if typeof conn.port === 'number' && conn.port > 0 && conn.port !== 443 && conn.port !== 80}<span class="font-num tnum text-[12px] font-normal text-m-muted">:{conn.port}</span>{/if}
							</div>
							<div class="mt-[1px] truncate text-[11px] leading-[14px] text-m-muted">
								{#if identity.processLabel}
									<span>{identity.processLabel}</span>
									<span class="mx-1">·</span>
								{/if}
								<span>{conn.protocol}</span>
								{#if !hasRate}
									<span class="mx-1">·</span>
									<span class="font-num tnum">{formatMobileBytes(conn.downloadBytes + conn.uploadBytes)}</span>
								{/if}
							</div>
						</div>
						<div class="font-num tnum flex-none text-right text-[12px] leading-[16px] font-semibold">
							<div class="flex items-center justify-end gap-[3px] text-m-blue-text">
								<span aria-hidden="true">↓</span>
								<span>{connDownRate ?? '—'}</span>
							</div>
							<div class="flex items-center justify-end gap-[3px] text-m-green-text">
								<span aria-hidden="true">↑</span>
								<span>{connUpRate ?? '—'}</span>
							</div>
						</div>
					</div>

					<div class="mt-[5px] flex flex-wrap items-center gap-1.5 rounded-[10px] bg-m-fill px-2 py-1">
						<span class="inline-flex min-w-0 items-center gap-1 text-[12px] leading-[16px] font-medium text-m-text">
							<span class="flex-none text-[10px] font-normal text-m-muted">规则</span>
							<span class="max-w-[140px] truncate">{ruleLabel}</span>
						</span>
						{#each hops.hops as hop, hopIdx (`${conn.flowId}-${hopIdx}-${hop}`)}
							<span class="text-[12px] text-m-dim" aria-hidden="true">→</span>
							{#if isDirectTag(hop)}
								<span class="inline-flex items-center gap-1 text-[12px] leading-[16px] font-medium text-m-text">直连</span>
							{:else}
								<span class="inline-flex items-center gap-1 text-[12px] leading-[16px] font-medium text-m-text">
									<RegionBadge name={hop} size="mini" />
									<span>{formatConnectionNodeLabel(hop, mobileApp.nodeIconStyle)}</span>
								</span>
							{/if}
						{/each}
					</div>
				</button>
			{/snippet}

			{#if filterMode === 'app'}
				<div class="mx-3 flex flex-col gap-[6px]">
					{#each flatAppConnections as conn (conn.flowId)}
						{@render connectionCard(conn)}
					{/each}
				</div>
			{:else}
				<div class="mx-3 flex flex-col gap-2.5">
					{#each displayGroups as group (group.id)}
						<div class="flex flex-col gap-[6px]">
							<div class="flex items-center justify-between px-2 text-[11.5px] leading-[16px] text-m-muted">
								<span class="truncate font-medium">{group.label}</span>
								<span class="font-num tnum flex-none">{group.count} 个连接</span>
							</div>
							{#each group.items as conn (conn.flowId)}
								{@render connectionCard(conn)}
							{/each}
						</div>
					{/each}
				</div>
			{/if}
		{/if}
	</div>
</div>
