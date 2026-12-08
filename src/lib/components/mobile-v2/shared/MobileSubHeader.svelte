<script lang="ts">
	import type { Snippet } from 'svelte';
	import { ChevronLeft } from '@lucide/svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';

	let {
		title,
		onBack,
		right,
	}: {
		title: string;
		onBack?: () => void;
		right?: Snippet;
	} = $props();

	function handleBack() {
		if (onBack) onBack();
		else mobileNav.back();
	}
</script>

<header class="relative flex min-h-[52px] flex-none items-center justify-between bg-m-bg px-4 pt-2 pb-2.5">
	<button
		data-slot="surface-button"
		type="button"
		aria-label="返回"
		class="z-10 -ml-1 grid size-11 flex-none place-items-center rounded-full focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
		onclick={handleBack}
	>
		<span
			class="grid size-9 place-items-center rounded-full bg-m-card text-m-blue shadow-[0_1px_2px_rgba(0,0,0,0.05)] transition-transform active:scale-95 m-dark:shadow-none m-dark:ring-1 m-dark:ring-m-edge m-orange:shadow-(--m-card-shadow) m-pink:shadow-(--m-card-shadow) m-lavender:shadow-(--m-card-shadow)"
			aria-hidden="true"
		>
			<ChevronLeft size={20} strokeWidth={2.2} />
		</span>
	</button>

	<h1 class="pointer-events-none absolute inset-x-16 truncate text-center text-[17px] leading-[1.25] font-semibold m-android:font-bold tracking-[-0.015em] text-m-text">
		{title}
	</h1>

	<div class="z-10 -mr-1 flex min-h-11 min-w-11 items-center justify-end">
		{#if right}
			{@render right()}
		{/if}
	</div>
</header>
