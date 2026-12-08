<script lang="ts">
	import type { Snippet } from 'svelte';
	import { ChevronLeft } from '@lucide/svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';

	let {
		title,
		onBack,
		right,
		scrolled,
	}: {
		title: string;
		onBack?: () => void;
		right?: Snippet;
		scrolled?: boolean;
	} = $props();

	let headerEl = $state<HTMLElement | null>(null);
	let autoScrolled = $state(false);
	const isScrolled = $derived(scrolled ?? autoScrolled);

	$effect(() => {
		if (scrolled !== undefined || !headerEl) return;
		const target = headerEl.nextElementSibling;
		if (!(target instanceof HTMLElement)) return;
		const update = () => {
			autoScrolled = target.scrollTop > 0;
		};
		update();
		target.addEventListener('scroll', update, { passive: true });
		return () => target.removeEventListener('scroll', update);
	});

	function handleBack() {
		if (onBack) onBack();
		else mobileNav.back();
	}
</script>

<header
	bind:this={headerEl}
	class="relative z-10 flex-none bg-m-bg px-4 pt-[env(safe-area-inset-top,0px)] transition-shadow duration-150 {isScrolled
		? 'shadow-[0_0.5px_0_var(--m-line)]'
		: ''}"
>
	<div class="relative flex h-[48px] items-center justify-between">
		<button
			data-slot="surface-button"
			type="button"
			aria-label="返回"
			class="z-10 -ml-1 grid size-11 flex-none place-items-center rounded-full focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={handleBack}
		>
			<span
				class="grid size-9 place-items-center rounded-full bg-m-card text-m-blue shadow-(--m-chip-shadow) transition-transform active:scale-95"
				aria-hidden="true"
			>
				<ChevronLeft size={20} strokeWidth={2} />
			</span>
		</button>

		<h1 class="pointer-events-none absolute inset-x-16 truncate text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">
			{title}
		</h1>

		<div class="z-10 -mr-1 flex min-h-11 min-w-11 items-center justify-end">
			{#if right}
				{@render right()}
			{/if}
		</div>
	</div>
</header>
