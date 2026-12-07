<script lang="ts">
	import { ChevronRight, SlidersHorizontal } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { formatFlowDuration, formatMobileBytes } from '$lib/features/mobile-v2/helpers';

	type RouteFilter = 'all' | 'proxy' | 'direct';

	let routeFilter = $state<RouteFilter>('all');

	const ROUTE_CHIPS = $derived<Array<{ id: RouteFilter; label: string; count: number }>>([
		{ id: 'all', label: '全部', count: mobileApp.activeConnectionCounts.total },
		{ id: 'proxy', label: '代理', count: mobileApp.activeConnectionCounts.proxy },
		{ id: 'direct', label: '直连', count: mobileApp.activeConnectionCounts.direct },
	]);

	const protocolLabel = $derived(
		mobileApp.connProtocolFilter === 'tcp'
			? '仅 TCP'
			: mobileApp.connProtocolFilter === 'udp'
				? '仅 UDP'
				: mobileApp.connProtocolFilter === 'dns'
					? '仅 DNS'
					: '筛选',
	);

	const isProtocolFiltered = $derived(mobileApp.connProtocolFilter !== 'all');

	const filteredConnections = $derived(
		mobileApp.connections.filter((conn) => {
			if (routeFilter === 'proxy' && conn.isDirect) return false;
			if (routeFilter === 'direct' && !conn.isDirect) return false;
			if (
				mobileApp.connProtocolFilter !== 'all' &&
				conn.protocol.toLowerCase() !== mobileApp.connProtocolFilter
			) {
				return false;
			}
			return true;
		}),
	);
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<header class="shrink-0 px-4 pt-4 pb-3">
		<div class="flex items-start justify-between gap-3">
			<div class="min-w-0">
				<h1 class="text-[22px] leading-[28px] font-semibold tracking-normal text-m-text">连接</h1>
				<p class="font-num tnum mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					{mobileApp.activeConnectionCounts.total} 条活动 · 代理 {mobileApp.activeConnectionCounts.proxy} · 直连 {mobileApp.activeConnectionCounts.direct}
				</p>
			</div>

			<div class="flex h-7 shrink-0 items-center">
				<button
					data-slot="surface-button"
					type="button"
					disabled={!mobileApp.flowCloseSupported || mobileApp.connections.length === 0}
					onclick={() => mobileNav.openSheet({ kind: 'connections-close-all' })}
					class="-my-2 inline-flex min-h-[44px] items-center justify-end py-3 text-[15px] leading-[20px] font-normal tracking-normal text-m-red active:opacity-70 disabled:pointer-events-none disabled:opacity-35 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					批量关闭
				</button>
			</div>
		</div>
		{#if !mobileApp.flowCloseSupported}
			<p class="mt-1 text-[13px] leading-[18px] font-normal text-m-muted">
				暂不支持手动断开连接
			</p>
		{/if}
	</header>

	<div class="flex flex-none flex-wrap items-center gap-2 px-4 pb-2.5">
		{#each ROUTE_CHIPS as chip (chip.id)}
			{@const active = routeFilter === chip.id}
			<button
				data-slot="surface-button"
				type="button"
				aria-pressed={active}
				onclick={() => (routeFilter = chip.id)}
				class="-my-1.5 inline-flex min-h-11 min-w-11 items-center justify-center py-1.5 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				<span
					class="inline-flex h-[32px] items-center gap-1 rounded-full px-3 text-[15px] leading-[20px] tracking-normal transition-colors {active
						? 'bg-m-seg-active font-medium text-m-blue shadow-[0_1px_2px_rgba(0,0,0,0.12)] m-dark:shadow-[0_1px_2px_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.08)]'
						: 'bg-m-seg font-normal text-m-body active:opacity-80'}"
				>
					<span>{chip.label}</span>
					<span class="font-num tnum">{chip.count}</span>
				</span>
			</button>
		{/each}

		<button
			data-slot="surface-button"
			type="button"
			aria-pressed={isProtocolFiltered}
			onclick={() => mobileNav.openSheet({ kind: 'connection-filter' })}
			class="-my-1.5 ml-auto inline-flex min-h-11 min-w-11 items-center justify-center py-1.5 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
		>
			<span
				class="inline-flex h-[32px] items-center gap-1 rounded-full px-3 text-[15px] leading-[20px] tracking-normal transition-colors {isProtocolFiltered
					? 'bg-m-seg-active font-medium text-m-blue shadow-[0_1px_2px_rgba(0,0,0,0.12)] m-dark:shadow-[0_1px_2px_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.08)]'
					: 'bg-m-seg font-normal text-m-body active:opacity-80'}"
			>
				<SlidersHorizontal size={14} strokeWidth={1.75} aria-hidden="true" />
				<span>{protocolLabel}</span>
			</span>
		</button>
	</div>

	<div class="min-h-0 flex-1 overflow-y-auto pb-6 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		{#if filteredConnections.length === 0}
			<Card variant="mobile" class="mx-4 px-4 py-10 text-center">
				<p class="text-[17px] leading-[22px] font-semibold tracking-normal text-m-text">当前没有活动连接</p>
				{#if mobileApp.connections.length > 0}
					<p class="mt-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">当前筛选条件下暂无匹配会话</p>
				{/if}
			</Card>
		{:else}
			<Card variant="mobile" class="mx-4">
				{#each filteredConnections as conn (conn.flowId)}
					<button
						data-slot="surface-button"
						type="button"
						onclick={() => mobileNav.open('connection-detail', { flowId: conn.flowId })}
						class="flex min-h-[60px] w-full items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3 text-left last:border-b-0 transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					>
						<div class="min-w-0 flex-1">
							<div class="truncate">
								<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">{conn.host}</span>{#if typeof conn.port === 'number' && conn.port > 0}<span class="font-num tnum text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">:{conn.port}</span>{/if}
							</div>
							<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
								<span class="text-m-sub">{conn.protocol}</span>
								<span class="mx-1 text-m-dim">·</span>
								<span>{conn.outboundGroup}</span>
								{#if conn.outboundNode !== conn.outboundGroup}
									<span class="mx-1 text-m-dim">·</span>
									<span class="text-m-body">{conn.outboundNode}</span>
								{/if}
							</div>
						</div>

						<div class="font-num tnum flex-none text-right">
							<div class="text-[14px] leading-[20px] font-normal tracking-normal text-m-body">
								{formatMobileBytes(conn.downloadBytes + conn.uploadBytes)}
							</div>
							<div class="mt-0.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
								{formatFlowDuration(conn.durationSec)}
							</div>
						</div>

						<ChevronRight size={15} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
					</button>
				{/each}
			</Card>
		{/if}
	</div>
</div>
