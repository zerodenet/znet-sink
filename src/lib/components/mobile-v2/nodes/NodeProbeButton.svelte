<script lang="ts">
	import { Zap } from '@lucide/svelte';
	import type { MobilePolicyGroup } from '$lib/features/mobile-v2/demo-data';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';

	let { group, variant = 'icon' }: { group?: MobilePolicyGroup; variant?: 'icon' | 'text' } = $props();
	const text = $derived(variant === 'text');
	const retest = $derived(text && group && group.lastProbeAtMs > 0);
	const size = $derived(group ? 19 : 21);
	const progress = $derived(group ? mobileApp.groupProbeProgress(group.name)
		: mobileApp.isProbeBusy && mobileApp.probe.scopeGroupName === null ? mobileApp.probe : null);
	const probing = $derived(progress !== null);
	const probePercent = $derived(
		progress && progress.total > 0
			? Math.min(100, (progress.done / progress.total) * 100)
			: 0,
	);
	const label = $derived(probing
		? `${group ? group.name + ' ' : ''}测速中，已完成 ${Math.floor(probePercent)}%`
		: group ? `${retest ? '重新测速' : '测速分组'} ${group.name}` : '全部测速');
</script>

<button
	data-slot="surface-button"
	data-group-probe-state={text ? (probing ? 'probing' : retest ? 'reprobe' : 'idle') : undefined}
	data-mobile-compact={group ? undefined : ''}
	data-tour-target={group ? undefined : 'node-probe'}
	type="button"
	disabled={mobileApp.isProbeBusy || group?.members.length === 0}
	aria-busy={probing}
	aria-label={label}
	class={text
		? 'inline-flex min-h-11 min-w-11 items-center justify-center gap-1 rounded-full px-2.5 text-[16px] leading-[22px] font-normal tracking-normal text-m-blue-text active:opacity-70 disabled:cursor-not-allowed disabled:aria-[busy=false]:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue'
		: group
		? 'grid size-11 flex-none place-items-center rounded-full text-m-blue-text active:bg-m-fill disabled:aria-[busy=false]:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue'
		: 'm-node-header-btn m-node-probe-btn relative z-10 grid size-[30px] place-items-center rounded-full'}
	onclick={() => mobileApp.startNodeProbe(group?.name)}
>
	{#if probing}
		<span class="m-progress-spin inline-flex flex-none text-m-blue-text" aria-hidden="true">
			<svg width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.75">
				<circle cx="12" cy="12" r="9.5" opacity="0.22" />
				<path d="M12 2.5a9.5 9.5 0 0 1 9.5 9.5" stroke-linecap="round" />
				<circle
					cx="12" cy="12" r="9.5" pathLength="100" transform="rotate(-90 12 12)"
					stroke-dasharray="100" stroke-dashoffset={100 - probePercent}
					stroke-linecap="round" opacity={probePercent > 0 ? 0.55 : 0}
					class="motion-safe:transition-[stroke-dashoffset] motion-safe:duration-200"
				/>
			</svg>
		</span>
	{:else if text}
		<span>{retest ? '重测' : '测速'}</span>
	{:else}
		<Zap {size} strokeWidth={1.75} aria-hidden="true" />
	{/if}
</button>
