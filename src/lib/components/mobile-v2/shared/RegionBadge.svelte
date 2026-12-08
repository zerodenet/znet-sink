<script lang="ts">
	import { Globe } from '@lucide/svelte';
	import { tv } from 'tailwind-variants';
	import { extractNodeRegion } from '$lib/features/mobile-v2/helpers';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';

	const badgeStyles = tv({
		base: 'grid flex-none place-items-center overflow-hidden font-semibold tracking-[0.02em]',
		variants: {
			size: {
				mini: 'w-[18px] h-[18px] rounded-[6px] text-[8px] font-bold leading-none',
				relay: 'w-[20px] h-[20px] rounded-[7px] text-[8px] font-bold leading-none',
				stage: 'w-[28px] h-[28px] rounded-[9px] text-[10.5px] font-bold leading-none',
				land: 'w-[28px] h-[28px] rounded-[9px] text-[10.5px] font-bold leading-none',
				xs: 'h-[24px] min-w-[26px] px-1 rounded-[7px] text-[11px] leading-none',
				sm: 'w-[34px] h-[34px] rounded-[10px] text-[11px] leading-none',
				md: 'w-[40px] h-[40px] rounded-[12px] text-[13px] leading-none',
			},
			tone: {
				'm-cc-hk': 'bg-[#FDECEC] text-[#C41E3A] m-dark:bg-[#2E1518] m-dark:text-[#FF8A93]',
				'm-cc-jp': 'bg-[#FCE4EC] text-[#BE185D] m-dark:bg-[#2E1522] m-dark:text-[#FF8CC0]',
				'm-cc-us': 'bg-[#E8F1FF] text-[#1D4ED8] m-dark:bg-[#10213D] m-dark:text-[#7FB4FF]',
				'm-cc-sg': 'bg-[#FFF1E6] text-[#C2410C] m-dark:bg-[#2E1C10] m-dark:text-[#FFA86B]',
				'm-cc-kr': 'bg-[#EEF2FF] text-[#3730A3] m-dark:bg-[#191B38] m-dark:text-[#A5ADFF]',
				'm-cc-de': 'bg-[#FFF7ED] text-[#C2410C] m-dark:bg-[#2B1E12] m-dark:text-[#FFB27A]',
				'm-cc-gb': 'bg-[#EEF2FF] text-[#1D4ED8] m-dark:bg-[#191B38] m-dark:text-[#8FB0FF]',
				'm-cc-tw': 'bg-[#E0F2FE] text-[#0369A1] m-dark:bg-[#0F2433] m-dark:text-[#6CC8F5]',
				'm-cc-default': 'bg-m-fill text-m-sub',
				flag: 'overflow-hidden bg-white m-dark:bg-m-card p-0 ring-1 ring-inset ring-black/[0.16] m-dark:ring-white/[0.16] shadow-[0_1px_2px_rgba(0,0,0,0.04)] m-dark:shadow-none',
			},
		},
		compoundVariants: [
			{
				size: 'mini',
				tone: 'flag',
				class: 'w-[20px] h-[15px] rounded-[3px]',
			},
			{
				size: 'relay',
				tone: 'flag',
				class: 'w-[22px] h-[16px] rounded-[3px]',
			},
			{
				size: 'stage',
				tone: 'flag',
				class: 'w-[28px] h-[21px] rounded-[4px]',
			},
			{
				size: 'land',
				tone: 'flag',
				class: 'w-[32px] h-[23px] rounded-[5px]',
			},
			{
				size: 'xs',
				tone: 'flag',
				class: 'w-[26px] h-[20px] min-w-0 px-0 rounded-[5px]',
			},
			{
				size: 'sm',
				tone: 'flag',
				class: 'w-[34px] h-[26px] rounded-[6px]',
			},
			{
				size: 'md',
				tone: 'flag',
				class: 'w-[40px] h-[30px] rounded-[7px]',
			},
		],
	});

	let {
		name,
		size = 'md',
	}: {
		name: string;
		size?: 'mini' | 'relay' | 'stage' | 'land' | 'xs' | 'sm' | 'md';
	} = $props();

	const region = $derived(extractNodeRegion(name));
	const useFlag = $derived(mobileApp.nodeIconStyle === 'flag' && Boolean(region.flagCode));
	type BadgeTone = NonNullable<Parameters<typeof badgeStyles>[0]>['tone'];
	const tone = $derived<BadgeTone>(
		(useFlag ? 'flag' : region.badgeClass) as BadgeTone,
	);
</script>

<span class={badgeStyles({ size, tone })} aria-hidden="true">
	{#if useFlag && region.flagCode}
		<span
			class="fi fi-{region.flagCode} block rounded-[inherit] ring-1 ring-inset ring-black/[0.14] m-dark:ring-white/[0.16]"
			style="width: 100%; height: 100%; line-height: 1; background-size: cover; background-position: center;"
		></span>
	{:else if region.code}
		{region.code}
	{:else}
		<Globe
			size={size === 'mini' || size === 'relay'
				? 11
				: size === 'stage' || size === 'land'
					? 14
					: size === 'xs'
						? 13
						: size === 'sm'
							? 16
							: 18}
			strokeWidth={size === 'md' ? 1.75 : 2}
		/>
	{/if}
</span>
