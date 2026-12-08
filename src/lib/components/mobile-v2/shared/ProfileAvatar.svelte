<script lang="ts">
	import { Cloud, Compass, Globe, Radio, Rocket, Shield, Sparkles, Zap } from '@lucide/svelte';
	import { getProfileAvatarSpec } from '$lib/features/mobile-v2/helpers';

	let {
		seed,
		siteIconDataUrl = null,
		size = 'md',
		active,
	}: {
		seed: string;
		siteIconDataUrl?: string | null;
		size?: 'sm' | 'md' | 'lg';
		active?: boolean;
	} = $props();

	let failedSrc = $state<string | null>(null);

	const spec = $derived(getProfileAvatarSpec(seed));
	const safeIconSrc = $derived.by(() => {
		const raw = siteIconDataUrl?.trim();
		if (!raw || !raw.startsWith('data:image/')) return null;
		if (failedSrc === raw) return null;
		return raw;
	});

	const boxClass = $derived(
		size === 'sm'
			? 'size-8 rounded-[10px]'
			: size === 'lg'
				? 'size-10 rounded-[11px]'
				: 'size-9 rounded-[11px]',
	);
	const iconSize = $derived(size === 'sm' ? 16 : size === 'lg' ? 20 : 18);
	const iconStroke = $derived(size === 'sm' ? 2 : 1.75);
	const surfaceClass = $derived(
		active === true
			? 'bg-m-blue-soft text-m-blue'
			: active === false
				? 'bg-m-fill text-m-sub'
				: `${spec.bgClass} ${spec.fgClass}`,
	);
</script>

<span
	class="grid flex-none place-items-center overflow-hidden {boxClass} {safeIconSrc
		? 'bg-m-card ring-1 ring-m-line'
		: surfaceClass}"
	aria-hidden="true"
>
	{#if safeIconSrc}
		<img
			src={safeIconSrc}
			alt=""
			class="size-full object-cover"
			onerror={() => {
				failedSrc = safeIconSrc;
			}}
		/>
	{:else if spec.icon === 'rocket'}
		<Rocket size={iconSize} strokeWidth={iconStroke} />
	{:else if spec.icon === 'compass'}
		<Compass size={iconSize} strokeWidth={iconStroke} />
	{:else if spec.icon === 'globe'}
		<Globe size={iconSize} strokeWidth={iconStroke} />
	{:else if spec.icon === 'shield'}
		<Shield size={iconSize} strokeWidth={iconStroke} />
	{:else if spec.icon === 'zap'}
		<Zap size={iconSize} strokeWidth={iconStroke} />
	{:else if spec.icon === 'sparkles'}
		<Sparkles size={iconSize} strokeWidth={iconStroke} />
	{:else if spec.icon === 'cloud'}
		<Cloud size={iconSize} strokeWidth={iconStroke} />
	{:else}
		<Radio size={iconSize} strokeWidth={iconStroke} />
	{/if}
</span>
