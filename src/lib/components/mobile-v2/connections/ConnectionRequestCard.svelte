<script lang="ts">
	import type { MobileConnectionItem } from '$lib/features/mobile-v2/demo-data';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { formatMobileBytes } from '$lib/features/mobile-v2/helpers';
	import {
		formatConnectionActivityTime,
		formatConnectionNodeLabel,
		formatConnectionRateBps,
		formatConnectionRuleLabel,
		isDirectTag,
		resolveConnectionAppIdentity,
		resolveConnectionHops,
		type StaticExitStageContext,
	} from '$lib/features/mobile-v2/connections-stage';
	import RegionBadge from '../shared/RegionBadge.svelte';
	import AppServiceIcon from './AppServiceIcon.svelte';

	let {
		conn,
		staticExit = null,
		onSelect,
	}: {
		conn: MobileConnectionItem;
		staticExit?: StaticExitStageContext | null;
		onSelect: (conn: MobileConnectionItem) => void;
	} = $props();

	const identity = $derived(
		resolveConnectionAppIdentity(conn, mobileApp.installedAppsByPackage),
	);
	const hops = $derived(resolveConnectionHops(conn));
	const ruleLabel = $derived(formatConnectionRuleLabel(conn));
	const activityTime = $derived(formatConnectionActivityTime(conn.startedAtUnixMs));
	const connDownRate = $derived(formatConnectionRateBps(conn.throughputDownBps));
	const connUpRate = $derived(formatConnectionRateBps(conn.throughputUpBps));
	const hasRate = $derived(connDownRate !== null || connUpRate !== null);
</script>

<button
	data-slot="surface-button"
	data-connection-card=""
	type="button"
	onclick={() => onSelect(conn)}
	class="block w-full rounded-[16px] bg-m-card px-[10px] pt-[7px] pb-[6px] text-left shadow-[var(--m-conn-card-shadow)] transition-opacity duration-150 active:opacity-80 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
>
	<div class="flex items-center gap-2">
		<span class="flex size-[28px] flex-none items-center justify-center">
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
			<div class="truncate text-[14px] leading-[18px] font-medium text-m-text">
				{conn.host}{#if typeof conn.port === 'number' && conn.port > 0 && conn.port !== 443 && conn.port !== 80}<span class="font-num tnum text-[12px] font-normal text-m-muted">:{conn.port}</span>{/if}
			</div>
			<div class="font-num tnum mt-[1px] truncate text-[11px] leading-[14px] text-m-sub">
				{#if identity.processLabel}
					<span>{identity.processLabel}</span>
					<span class="mx-1">·</span>
				{/if}
				<span>{conn.protocol}</span>
				{#if activityTime}
					<span class="mx-1">·</span>
					<span data-activity-time="">{activityTime}</span>
				{/if}
				{#if !hasRate}
					<span class="mx-1">·</span>
					<span>{formatMobileBytes(conn.downloadBytes + conn.uploadBytes)}</span>
				{/if}
			</div>
		</div>
		<div class="font-num tnum flex-none text-right text-[12px] leading-[16px] font-medium text-m-text">
			<div class="flex items-center justify-end gap-[3px]">
				<span class="font-semibold text-[var(--m-rate-down)]" aria-hidden="true">↓</span>
				<span>{connDownRate ?? '—'}</span>
			</div>
			<div class="flex items-center justify-end gap-[3px]">
				<span class="font-semibold text-[var(--m-rate-up)]" aria-hidden="true">↑</span>
				<span>{connUpRate ?? '—'}</span>
			</div>
		</div>
	</div>

	<div class="mt-[5px] flex flex-wrap items-center gap-1.5 rounded-[10px] bg-[var(--m-path-bg)] px-2 py-1">
		<span class="inline-flex min-w-0 items-center gap-1 text-[12px] leading-[16px] font-medium text-m-text">
			<span class="flex-none text-[10px] font-medium text-m-muted">规则</span>
			<span class="max-w-[140px] truncate">{ruleLabel}</span>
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
					<span>{formatConnectionNodeLabel(hop, mobileApp.nodeIconStyle, staticExit)}</span>
				</span>
			{/if}
		{/each}
	</div>
</button>
