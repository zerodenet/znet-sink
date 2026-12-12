<script lang="ts">
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { staticExitDraftStore } from '$lib/features/mobile-v2/static-exit-draft.svelte';
	import {
		filterConnectionsByAppKey,
		resolveConnectionAppIdentity,
		type ConnectionSortMode,
		type ConnectionTrafficDirection,
		type StaticExitStageContext,
	} from '$lib/features/mobile-v2/connections-stage';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import ConnectionRequestCard from './ConnectionRequestCard.svelte';
	import ConnectionSortBar from './ConnectionSortBar.svelte';

	let {
		appKey = '',
		appLabel = '',
	}: {
		appKey?: string;
		appLabel?: string;
	} = $props();

	let sortMode = $state<ConnectionSortMode>('latest');
	let trafficDirection = $state<ConnectionTrafficDirection>('desc');

	const visibleConnections = $derived(mobileApp.isConnected ? mobileApp.connections : []);
	const appConnections = $derived(
		filterConnectionsByAppKey(
			visibleConnections,
			appKey,
			sortMode,
			trafficDirection,
			mobileApp.installedAppsByPackage,
		),
	);

	const staticExitContext = $derived<StaticExitStageContext>({
		enabled: staticExitDraftStore.draft.enabled,
		mode: staticExitDraftStore.draft.mode,
		proxyNames: staticExitDraftStore.draft.proxies.map((p) => p.name),
	});

	const pageTitle = $derived.by(() => {
		const trimmed = appLabel.trim();
		if (trimmed) return trimmed;
		const first = appConnections[0];
		if (first) {
			return resolveConnectionAppIdentity(first, mobileApp.installedAppsByPackage).stageLabel;
		}
		return '应用请求';
	});

	function handleSortChange(mode: ConnectionSortMode, dir: ConnectionTrafficDirection) {
		sortMode = mode;
		trafficDirection = dir;
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title={pageTitle} />

	<div class="min-h-0 flex-1 overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<div class="mx-3 mt-0.5 mb-2.5 px-3 font-num tnum text-[13px] leading-[18px] text-m-sub">
			{appConnections.length} 个连接
		</div>

		{#if appConnections.length === 0}
			<Card variant="mobile" class="mx-4 mb-3 px-4 py-8 text-center">
				<p class="text-[16px] leading-[22px] font-medium tracking-normal text-m-text">暂无活动请求</p>
				<p class="mt-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					该应用的连接已结束或当前没有正在进行的请求。
				</p>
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
			<ConnectionSortBar
				{sortMode}
				{trafficDirection}
				onChange={handleSortChange}
			/>

			<div class="mx-3 flex flex-col gap-[6px]">
				{#each appConnections as conn (conn.flowId)}
					<ConnectionRequestCard
						{conn}
						staticExit={staticExitContext}
						onSelect={(item) => mobileNav.open('connection-detail', { flowId: item.flowId })}
					/>
				{/each}
			</div>
		{/if}
	</div>
</div>
