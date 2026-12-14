<script lang="ts">
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { staticExitDraftStore } from '$lib/features/mobile-v2/static-exit-draft.svelte';
	import { formatMobileBytes } from '$lib/features/mobile-v2/helpers';
	import {
		formatConnectionActivityTime,
		formatConnectionNodeLabel,
		isDirectTag,
		resolveConnectionAppIdentity,
		resolveConnectionHops,
		type StaticExitStageContext,
	} from '$lib/features/mobile-v2/connections-stage';
	import {
		filterTrafficRequests,
		resolveTrafficRuleIdentity,
		type TrafficRequestsMode,
	} from '$lib/features/mobile-v2/traffic-stats';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import RegionBadge from '../shared/RegionBadge.svelte';
	import AppServiceIcon from '../connections/AppServiceIcon.svelte';

	let {
		mode: rawMode = 'node-app',
		nodeKey = '',
		nodeLabel = '',
		appKey = '',
		appLabel = '',
		ruleKey = '',
		ruleLabel = '',
	}: {
		mode?: string;
		nodeKey?: string;
		nodeLabel?: string;
		appKey?: string;
		appLabel?: string;
		ruleKey?: string;
		ruleLabel?: string;
	} = $props();

	const viewMode = $derived<TrafficRequestsMode>(
		rawMode === 'app-node' || rawMode === 'rule-node' ? rawMode : 'node-app',
	);

	const staticExitContext = $derived<StaticExitStageContext>({
		enabled: staticExitDraftStore.draft.enabled,
		mode: staticExitDraftStore.draft.mode,
		proxyNames: staticExitDraftStore.draft.proxies.map((p) => p.name),
	});

	const visibleConnections = $derived(mobileApp.isConnected ? mobileApp.connections : []);

	const matchingRequests = $derived.by(() => {
		if (viewMode === 'rule-node') {
			return filterTrafficRequests(
				visibleConnections,
				{
					mode: 'rule-node',
					nodeKey,
					ruleKey,
				},
				mobileApp.installedAppsByPackage,
			);
		}
		return filterTrafficRequests(
			visibleConnections,
			{
				mode: viewMode,
				nodeKey,
				appKey,
			},
			mobileApp.installedAppsByPackage,
		);
	});

	const resolvedNodeLabel = $derived(nodeLabel.trim() || '节点');
	const resolvedAppLabel = $derived(appLabel.trim() || '应用');
	const resolvedRuleLabel = $derived(ruleLabel.trim() || '规则');

	const pageTitle = $derived(
		viewMode === 'node-app' ? resolvedAppLabel : resolvedNodeLabel,
	);

	const subMetaText = $derived.by(() => {
		const countText = `${matchingRequests.length} 个连接`;
		if (viewMode === 'node-app') {
			return `${countText} · 经过 ${resolvedNodeLabel}`;
		}
		if (viewMode === 'app-node') {
			return `${countText} · ${resolvedAppLabel} · 经过 ${resolvedNodeLabel}`;
		}
		return `${countText} · ${resolvedRuleLabel} · 经过 ${resolvedNodeLabel}`;
	});
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title={pageTitle} />

	<div class="min-h-0 flex-1 overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<div
			data-traffic-requests-submeta=""
			class="font-num tnum mx-5 mt-1 mb-3 text-[13px] leading-[18px] font-normal text-m-sub"
		>
			{subMetaText}
		</div>

		{#if matchingRequests.length === 0}
			<Card variant="mobile" class="mx-4 mb-3 px-4 py-8 text-center">
				<p class="text-[16px] leading-[22px] font-medium text-m-text">暂无活动请求</p>
				<p class="mt-1 text-[13px] leading-[18px] font-normal text-m-muted">
					符合条件的连接已结束或当前没有正在进行的请求。
				</p>
			</Card>

			<div class="px-4">
				<button
					data-slot="surface-button"
					type="button"
					onclick={() => mobileNav.back()}
					class="flex h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					返回流量详情
				</button>
			</div>
		{:else}
			<div class="mx-4 flex flex-col gap-2">
				{#each matchingRequests as conn (conn.flowId)}
					{@const identity = resolveConnectionAppIdentity(conn, mobileApp.installedAppsByPackage)}
					{@const hops = resolveConnectionHops(conn)}
					{@const groupRuleLabel = resolveTrafficRuleIdentity(conn).label}
					{@const activityTime = formatConnectionActivityTime(conn.startedAtUnixMs)}
					<button
						data-slot="surface-button"
						data-traffic-request-card=""
						type="button"
						onclick={() => mobileNav.open('connection-detail', { flowId: conn.flowId })}
						class="block w-full rounded-[18px] bg-m-card px-3 pt-3 pb-2.5 text-left shadow-[var(--m-conn-card-shadow)] transition-opacity duration-150 active:opacity-80 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					>
						<div class="flex items-center gap-2.5">
							<span class="grid size-[28px] flex-none place-items-center">
								<AppServiceIcon
									id={identity.cardIconId}
									nativeIconUrl={identity.nativeIconUrl}
									fallbackLabel={identity.processLabel ?? conn.host}
									fallbackKey={identity.groupKey}
									size={28}
									tile
								/>
							</span>

							<div class="min-w-0 flex-1">
								<div class="truncate text-[15px] leading-[20px] font-medium text-m-text">
									{conn.host}{#if typeof conn.port === 'number' && conn.port > 0 && conn.port !== 443 && conn.port !== 80}<span class="font-num tnum text-[12px] font-normal text-m-muted">:{conn.port}</span>{/if}
								</div>
								<div class="font-num tnum mt-[1px] truncate text-[12px] leading-[16px] font-normal text-m-sub">
									{#if identity.processLabel}
										<span>{identity.processLabel}</span>
										<span class="mx-1">·</span>
									{/if}
									<span>{conn.protocol}</span>
									{#if activityTime}
										<span class="mx-1">·</span>
										<span data-activity-time="">{activityTime}</span>
									{/if}
								</div>
							</div>

							<div class="font-num tnum flex-none text-right text-[13px] leading-[18px] font-normal text-m-text">
								<div class="flex items-center justify-end gap-[3px]">
									<span class="font-semibold text-[var(--m-rate-down)]" aria-hidden="true">↓</span>
									<span>{formatMobileBytes(conn.downloadBytes)}</span>
								</div>
								<div class="flex items-center justify-end gap-[3px]">
									<span class="font-semibold text-[var(--m-rate-up)]" aria-hidden="true">↑</span>
									<span>{formatMobileBytes(conn.uploadBytes)}</span>
								</div>
							</div>
						</div>

						<div class="mt-2 flex flex-wrap items-center gap-1.5 rounded-[10px] bg-[var(--m-path-bg)] px-2 py-1.5">
							<span class="inline-flex min-w-0 items-center gap-1 text-[12px] leading-[16px] font-medium text-m-text">
								<span class="flex-none text-[10px] font-medium text-m-muted">规则</span>
								<span class="max-w-[140px] truncate">{groupRuleLabel}</span>
							</span>
							{#each hops.hops as hop, hopIdx (`${conn.flowId}-${hopIdx}-${hop}`)}
								<span class="text-[12px] text-[var(--m-path-arrow)]" aria-hidden="true">→</span>
								{#if isDirectTag(hop)}
									<span class="inline-flex items-center gap-1 text-[12px] leading-[16px] font-medium text-m-text">直连</span>
								{:else}
									<span class="inline-flex items-center gap-1 text-[12px] leading-[16px] font-medium text-m-text">
										{#if hops.isChained}
											<span class="flex-none text-[10px] font-medium text-m-muted">
												{hopIdx < hops.hops.length - 1 ? '中转' : '落地'}
											</span>
										{/if}
										<RegionBadge name={hop} size="mini" />
										<span>{formatConnectionNodeLabel(hop, mobileApp.nodeIconStyle, staticExitContext)}</span>
									</span>
								{/if}
							{/each}
						</div>
					</button>
				{/each}
			</div>
		{/if}
	</div>
</div>
