<script lang="ts">
	import { ChevronDown } from '@lucide/svelte';
	import type { Snippet } from 'svelte';

	let { title, children }: { title: string; children: Snippet } = $props();
	let open = $state(false);
</script>

<button
	data-slot="surface-button"
	type="button"
	aria-expanded={open}
	class="m-divider-row flex min-h-[52px] w-full items-center justify-between gap-3 px-4 text-left text-[16px] text-m-text active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
	onclick={() => (open = !open)}
>
	{title}
	<ChevronDown size={18} class={open ? 'rotate-180 text-m-dim' : 'text-m-dim'} aria-hidden="true" />
</button>
{#if open}
	{@render children()}
{/if}
