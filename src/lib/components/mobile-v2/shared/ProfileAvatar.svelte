<script lang="ts">
	import type { MobileProfileItem } from '$lib/features/mobile-v2/demo-data';
	import { profileInitial } from '$lib/features/mobile-v2/helpers';

	let { profile, size = 'md' }: {
		profile: MobileProfileItem;
		size?: 'sm' | 'md' | 'lg';
	} = $props();

	let failedSrc = $state<string | null>(null);
	const iconSrc = $derived.by(() => {
		const src = profile.siteIconDataUrl?.trim();
		if (profile.fetchSiteIcon === false || !src?.startsWith('data:image/') || src === failedSrc) return null;
		return src;
	});
	const boxClass = $derived(
		size === 'sm' ? 'size-8 rounded-[10px] text-[16px]'
			: size === 'lg' ? 'size-10 rounded-[11px] text-[20px]'
			: 'size-9 rounded-[11px] text-[18px]',
	);
</script>

<span
	data-profile-avatar=""
	class="grid flex-none place-items-center overflow-hidden font-semibold leading-none {boxClass} {iconSrc
		? 'bg-m-card ring-1 ring-m-line'
		: profile.active ? 'bg-m-blue-soft text-m-blue-text' : 'bg-m-fill text-m-sub'}"
	aria-hidden="true"
>
	{#if iconSrc}
		<img src={iconSrc} alt="" class="size-full object-cover" onerror={() => { failedSrc = iconSrc; }} />
	{:else}
		{profileInitial(profile.name)}
	{/if}
</span>
