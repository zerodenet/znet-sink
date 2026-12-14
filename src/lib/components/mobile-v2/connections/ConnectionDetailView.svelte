<script lang="ts">
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { staticExitDraftStore } from '$lib/features/mobile-v2/static-exit-draft.svelte';
	import {
		formatConnectionActivityTime,
		formatConnectionNodeLabel,
		resolveConnectionHops,
		type StaticExitStageContext,
	} from '$lib/features/mobile-v2/connections-stage';
	import {
		formatFlowDuration,
		formatMobileBytes,
	} from '$lib/features/mobile-v2/helpers';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	let { flowId }: { flowId?: string } = $props();

	const conn = $derived(
		flowId ? mobileApp.connections.find((c) => c.flowId === flowId) : undefined,
	);
	const hops = $derived(conn ? resolveConnectionHops(conn) : null);
	const activityTime = $derived(formatConnectionActivityTime(conn?.startedAtUnixMs));
	const staticExitContext = $derived<StaticExitStageContext>({
		enabled: staticExitDraftStore.draft.enabled,
		mode: staticExitDraftStore.draft.mode,
		proxyNames: staticExitDraftStore.draft.proxies.map((p) => p.name),
	});

	function formatMatchedRule(raw: string): string {
		const trimmed = raw.trim();
		const lower = trimmed.toLowerCase();
		if (lower === 'route') return '默认路由';
		if (lower === 'direct') return '直连';
		if (lower === 'final') return '默认规则';
		if (lower === 'global') return '全局代理';
		if (lower === 'reject' || lower === 'block') return '拒绝';
		if (lower === 'pending') return '待定';
		if (lower === 'dns') return 'DNS';
		return trimmed;
	}

	function formatOutboundGroup(raw: string): string {
		const trimmed = raw.trim();
		const lower = trimmed.toLowerCase();
		if (lower === 'direct') return '直连';
		if (lower === 'reject' || lower === 'block') return '拒绝';
		return trimmed;
	}

	function formatOutboundNode(raw: string): string {
		return formatConnectionNodeLabel(raw, mobileApp.nodeIconStyle, staticExitContext);
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<MobileSubHeader title="连接详情" />

	<div class="min-h-0 flex-1 overflow-y-auto pt-2 [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		{#if !conn}
			<Card variant="mobile" class="mx-4 mb-3 px-4 py-8 text-center">
				<p class="text-[16px] leading-[22px] font-medium tracking-normal text-m-text">该连接已结束</p>
				<p class="mt-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">连接已关闭或不再处于活动状态。</p>
			</Card>

			<div class="px-4">
				<button
					data-slot="surface-button"
					type="button"
					onclick={() => mobileNav.back()}
					class="flex h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium tracking-normal text-m-blue-text shadow-(--m-card-shadow) active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					返回连接列表
				</button>
			</div>
		{:else}
			<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3">
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">目标</span>
					<span class="font-num tnum max-w-[65%] break-all text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{conn.host}{typeof conn.port === 'number' && conn.port > 0 ? `:${conn.port}` : ''}
					</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">协议</span>
					<span class="text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">{conn.protocol}</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">命中规则</span>
					<span class="max-w-[65%] truncate text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{formatMatchedRule(conn.matchedRule)}
					</span>
				</div>
				{#if hops?.isChained && hops.relayNode}
					<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
						<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">中转节点</span>
						<span class="max-w-[65%] truncate text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
							{formatOutboundNode(hops.relayNode)}
						</span>
					</div>
				{/if}
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">出站节点</span>
					<span class="max-w-[65%] truncate text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{formatOutboundNode(hops?.exitNode ?? conn.outboundNode)}
					</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">出站分组</span>
					<span class="max-w-[65%] truncate text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{formatOutboundGroup(conn.outboundGroup)}
					</span>
				</div>
				{#if activityTime}
					<div
						data-detail-activity-time=""
						class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3"
					>
						<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">活动时间</span>
						<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
							{activityTime}
						</span>
					</div>
				{/if}
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">持续时长</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{formatFlowDuration(conn.durationSec)}
					</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">下载</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{formatMobileBytes(conn.downloadBytes)}
					</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">上传</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{formatMobileBytes(conn.uploadBytes)}
					</span>
				</div>
			</Card>
		{/if}
	</div>
</div>
