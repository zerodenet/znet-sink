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
			<path d="M8 2.4V10.1" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" />
			<path
				d="M5.1 7.4L8 10.3L10.9 7.4"
				stroke="currentColor"
				stroke-width="1.85"
				stroke-linecap="round"
				stroke-linejoin="round"
			/>
			<path
				d="M2.9 10.9V11.9C2.9 12.7 3.55 13.3 4.35 13.3H11.65C12.45 13.3 13.1 12.7 13.1 11.9V10.9"
				stroke="currentColor"
				stroke-width="1.75"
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
			<path d="M8 10.3V2.6" stroke="currentColor" stroke-width="1.85" stroke-linecap="round" />
			<path
				d="M5.1 5.3L8 2.4L10.9 5.3"
				stroke="currentColor"
				stroke-width="1.85"
				stroke-linecap="round"
				stroke-linejoin="round"
			/>
			<path
				d="M2.9 10.9V11.9C2.9 12.7 3.55 13.3 4.35 13.3H11.65C12.45 13.3 13.1 12.7 13.1 11.9V10.9"
				stroke="currentColor"
				stroke-width="1.75"
				stroke-linecap="round"
				stroke-linejoin="round"
			/>
		</svg>
		<span class="sr-only">上传 </span>
		<span>{upLabel}</span>
	</span>
</span>
