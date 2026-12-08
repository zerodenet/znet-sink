<script lang="ts">
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import {
		cleanNodeDisplayName,
		extractNodeRegion,
		formatFlowDuration,
		formatMobileBytes,
	} from '$lib/features/mobile-v2/helpers';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	let { flowId }: { flowId?: string } = $props();

	let closing = $state(false);
	let closeError = $state<string | null>(null);

	const conn = $derived(
		flowId ? mobileApp.connections.find((c) => c.flowId === flowId) : undefined,
	);

	function stripFlagEmojis(text: string): string {
		return text
			.replace(/\p{Regional_Indicator}{2}/gu, '')
			.replace(/\s{2,}/g, ' ')
			.trim();
	}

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
		const trimmed = raw.trim();
		const lower = trimmed.toLowerCase();
		if (lower === 'direct') return '直连';
		if (lower === 'reject' || lower === 'block') return '拒绝';
		if (mobileApp.nodeIconStyle === 'flag') return trimmed;
		const stripped = stripFlagEmojis(cleanNodeDisplayName(trimmed));
		if (stripped) return stripped;
		return extractNodeRegion(trimmed).code || trimmed;
	}

	async function handleDisconnect() {
		if (!conn || closing || !mobileApp.flowCloseSupported) return;
		closing = true;
		closeError = null;
		try {
			const res = await mobileApp.closeConnection(conn.flowId);
			if (res.ok) {
				mobileNav.back();
			} else {
				closeError = res.message || '断开连接失败，请稍后重试。';
			}
		} finally {
			closing = false;
		}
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
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">出站节点</span>
					<span class="max-w-[65%] truncate text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{formatOutboundNode(conn.outboundNode)}
					</span>
				</div>
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">出站分组</span>
					<span class="max-w-[65%] truncate text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-sub">
						{formatOutboundGroup(conn.outboundGroup)}
					</span>
				</div>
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

			<div class="px-4">
				<button
					data-slot="surface-button"
					type="button"
					disabled={closing || !mobileApp.flowCloseSupported}
					onclick={() => void handleDisconnect()}
					class="flex h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-normal tracking-normal text-m-red-text shadow-(--m-card-shadow) active:bg-m-fill disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg disabled:shadow-none focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					{closing ? '正在断开…' : '断开此连接'}
				</button>
				{#if !mobileApp.flowCloseSupported}
					<p class="mt-2 text-center text-[12px] leading-[17px] font-normal text-m-muted">
						暂不支持手动断开连接
					</p>
				{/if}
				{#if closeError}
					<p
						role="alert"
						class="mt-2.5 rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-red-text"
					>
						{closeError}
					</p>
				{/if}
			</div>
		{/if}
	</div>
</div>
