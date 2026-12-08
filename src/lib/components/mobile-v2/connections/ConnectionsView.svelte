<script lang="ts">
	import { ChevronRight, SlidersHorizontal } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import {
		cleanNodeDisplayName,
		extractNodeRegion,
		formatFlowDuration,
		formatMobileBytes,
	} from '$lib/features/mobile-v2/helpers';

	type RouteFilter = 'all' | 'proxy' | 'direct';

	let routeFilter = $state<RouteFilter>('all');
	let scrolled = $state(false);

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

	function stripFlagEmojis(text: string): string {
		return text
			.replace(/\p{Regional_Indicator}{2}/gu, '')
			.replace(/\s{2,}/g, ' ')
			.trim();
	}

	function formatOutboundGroup(raw: string): string {
		const trimmed = raw.trim();
		const lower = trimmed.toLowerCase();
		if (lower === 'direct') return '直连';
		if (lower === 'reject' || lower === 'block') return '拒绝';
		return trimmed;
	}

	function outboundIdentity(raw: string): string {
		const trimmed = raw.trim();
		const lower = trimmed.toLowerCase();
		if (lower === 'direct' || trimmed === '直连') return 'direct';
		if (lower === 'reject' || trimmed === '拒绝') return 'reject';
		if (lower === 'block') return 'block';
		return trimmed;
	}

	function formatOutboundNode(raw: string): string {
		const trimmed = raw.trim();
		const lower = trimmed.toLowerCase();
		if (lower === 'direct') return '直连';
		if (lower === 'reject' || lower === 'block') return '拒绝';
		if (mobileApp.nodeIconStyle === 'flag') return trimmed;
		const stripped = stripFlagEmojis(cleanNodeDisplayName(trimmed));
		if (stripped) return stripped;
		return extractNodeRegion(trimmed).code || trimmed;
	}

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
	<header
		class="relative z-10 shrink-0 bg-m-bg px-4 pt-[env(safe-area-inset-top,0px)] transition-shadow duration-150 {scrolled
			? 'shadow-[0_0.5px_0_var(--m-line)]'
			: ''}"
	>
		<div class="relative flex h-[48px] items-center justify-end">
			<h1 class="pointer-events-none absolute left-1/2 -translate-x-1/2 truncate text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">连接</h1>

			<div class="z-10 flex shrink-0 items-center">
				<button
					data-slot="surface-button"
					type="button"
					disabled={!mobileApp.flowCloseSupported || mobileApp.connections.length === 0}
					onclick={() => mobileNav.openSheet({ kind: 'connections-close-all' })}
					class="-mr-1 inline-flex min-h-[44px] items-center justify-end px-1 text-[15px] leading-[20px] font-medium tracking-normal text-m-red-text active:opacity-70 disabled:pointer-events-none disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					批量关闭
				</button>
			</div>
		</div>
	</header>
	{#if !mobileApp.flowCloseSupported}
		<p class="shrink-0 bg-m-bg px-4 pt-1 text-right text-[12px] leading-[17px] font-normal text-m-muted">
			暂不支持手动断开连接
		</p>
	{/if}

	<div class="flex flex-none flex-wrap items-center gap-x-2 gap-y-3 px-4 pt-2 pb-2.5">
		{#each ROUTE_CHIPS as chip (chip.id)}
			{@const active = routeFilter === chip.id}
			<button
				data-slot="surface-button"
				data-mobile-compact=""
				type="button"
				aria-pressed={active}
				onclick={() => (routeFilter = chip.id)}
				class="relative inline-flex h-[32px] items-center gap-1 rounded-full px-3 text-[14px] leading-[20px] tracking-normal transition-colors after:absolute after:-inset-y-1.5 after:inset-x-0 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {active
					? 'bg-m-seg-active font-medium text-m-blue-text shadow-[0_1px_2px_rgba(0,0,0,0.12)] m-dark:shadow-[0_1px_2px_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.08)]'
					: 'bg-m-seg font-normal text-m-body active:opacity-80'}"
			>
				<span>{chip.label}</span>
				<span class="font-num tnum">{chip.count}</span>
			</button>
		{/each}

		<button
			data-slot="surface-button"
			data-mobile-compact=""
			type="button"
			aria-pressed={isProtocolFiltered}
			onclick={() => mobileNav.openSheet({ kind: 'connection-filter' })}
			class="relative ml-auto inline-flex h-[32px] items-center gap-1 rounded-full px-3 text-[14px] leading-[20px] tracking-normal transition-colors after:absolute after:-inset-y-1.5 after:inset-x-0 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {isProtocolFiltered
				? 'bg-m-seg-active font-medium text-m-blue-text shadow-[0_1px_2px_rgba(0,0,0,0.12)] m-dark:shadow-[0_1px_2px_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.08)]'
				: 'bg-m-seg font-normal text-m-body active:opacity-80'}"
		>
			<SlidersHorizontal size={14} strokeWidth={2} aria-hidden="true" />
			<span>{protocolLabel}</span>
		</button>
	</div>

	<div
		onscroll={(e) => {
			scrolled = e.currentTarget.scrollTop > 0;
		}}
		class="min-h-0 flex-1 overflow-y-auto pb-6 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
	>
		{#if filteredConnections.length === 0}
			<Card variant="mobile" class="mx-4 px-4 py-10 text-center">
				<p class="text-[16px] leading-[22px] font-medium tracking-normal text-m-text">当前没有活动连接</p>
				{#if mobileApp.connections.length > 0}
					<p class="mt-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">当前筛选条件下暂无匹配会话</p>
				{/if}
			</Card>
		{:else}
			<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4">
				{#each filteredConnections as conn (conn.flowId)}
					{@const groupLabel = formatOutboundGroup(conn.outboundGroup)}
					{@const nodeLabel = formatOutboundNode(conn.outboundNode)}
					{@const hasDistinctNode =
						Boolean(nodeLabel) &&
						outboundIdentity(conn.outboundNode) !== outboundIdentity(conn.outboundGroup)}
					<button
						data-slot="surface-button"
						type="button"
						onclick={() => mobileNav.open('connection-detail', { flowId: conn.flowId })}
						class="m-divider-row flex min-h-[60px] w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					>
						<div class="min-w-0 flex-1">
							<div class="truncate">
								<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">{conn.host}</span>{#if typeof conn.port === 'number' && conn.port > 0}<span class="font-num tnum text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">:{conn.port}</span>{/if}
							</div>
							<div class="truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
								<span>{conn.protocol}</span>
								<span class="mx-1 text-m-dim">·</span>
								<span>{groupLabel}</span>
								{#if hasDistinctNode}
									<span class="mx-1 text-m-dim">·</span>
									<span class="text-m-body">{nodeLabel}</span>
								{/if}
							</div>
						</div>

						<div class="font-num tnum flex-none text-right">
							<div class="text-[14px] leading-[20px] font-normal tracking-normal text-m-body">
								{formatMobileBytes(conn.downloadBytes + conn.uploadBytes)}
							</div>
							<div class="text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
								{formatFlowDuration(conn.durationSec)}
							</div>
						</div>

						<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
					</button>
				{/each}
			</Card>
		{/if}
	</div>
</div>
