<script lang="ts">
	let {
		downLabel,
		upLabel,
		variant = 'stacked',
		class: className = '',
	}: {
		downLabel: string;
		upLabel: string;
		variant?: 'strip' | 'stacked';
		class?: string;
	} = $props();

	const iconSize = 12.5;
	const containerClass = $derived(
		variant === 'strip'
			? 'font-num tnum inline-flex flex-none items-center gap-[8px] whitespace-nowrap text-[11.5px] leading-[16px] font-semibold tracking-[-0.01em] text-m-text'
			: 'font-num tnum flex w-[82px] flex-none flex-col items-start gap-[2px] whitespace-nowrap text-[12px] leading-[16px] font-medium tracking-[-0.01em] text-m-text',
	);
	const itemClass = 'inline-flex items-center gap-[3.5px] whitespace-nowrap';
</script>

<span data-rate-pair={variant} class="{containerClass} {className}">
	<span data-rate-down="" class={itemClass}>
		<svg
			data-rate-icon="down"
			width={iconSize}
			height={iconSize}
			viewBox="0 0 16 16"
			fill="none"
			class="flex-none text-[var(--m-rate-down)]"
			aria-hidden="true"
		>
			<path
				d="M8 2.5V13.5M4 9.5L8 13.5L12 9.5"
				stroke="currentColor"
				stroke-width="1.85"
				stroke-linecap="round"
				stroke-linejoin="round"
			/>
		</svg>
		<span class="sr-only">下载 </span>
		<span>{downLabel}</span>
	</span>
	<span data-rate-up="" class={itemClass}>
		<svg
			data-rate-icon="up"
			width={iconSize}
			height={iconSize}
			viewBox="0 0 16 16"
			fill="none"
			class="flex-none text-[var(--m-rate-up)]"
			aria-hidden="true"
		>
			<path
				d="M8 13.5V2.5M4 6.5L8 2.5L12 6.5"
				stroke="currentColor"
				stroke-width="1.85"
				stroke-linecap="round"
				stroke-linejoin="round"
			/>
		</svg>
		<span class="sr-only">上传 </span>
		<span>{upLabel}</span>
	</span>
</span>
