<script lang="ts">
	import { onDestroy, untrack, type Snippet } from 'svelte';

	let { id, expanded, instant, duration, children }: {
		id: string;
		expanded: boolean;
		instant: boolean;
		duration: number;
		children: Snippet;
	} = $props();

	let panel: HTMLDivElement;
	let retained = $state(false);
	let previous = untrack(() => expanded);
	let motion: Animation | undefined;

	function reveal(open: boolean) {
		// Keep the actual rows in place until the closing edge crosses them.
		if (open) retained = true;
		if (previous === open) return;
		previous = open;
		const current = motion ? panel.getBoundingClientRect().height : undefined;
		motion?.cancel();
		motion = undefined;
		if (instant || window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
			retained = open;
			return;
		}

		// Animate only a viewport of a long list. Outside the transition the
		// panel has natural height so resizing and live updates need no observer.
		const full = Math.min(panel.scrollHeight, window.innerHeight);
		const from = current ?? (open ? 0 : full);
		const to = open ? full : 0;
		if (Math.abs(to - from) < 1) {
			retained = open;
			return;
		}
		const animation = panel.animate(
			[{ height: from + 'px' }, { height: to + 'px' }],
			{
				duration: (open ? duration : duration * 0.65) * Math.sqrt(Math.abs(to - from) / full),
				easing: open ? 'cubic-bezier(.2,.75,.25,1)' : 'cubic-bezier(.4,0,.65,1)',
				fill: 'both',
			},
		);
		motion = animation;
		animation.onfinish = () => {
			if (motion !== animation) return;
			retained = open;
			animation.cancel();
			motion = undefined;
		};
	}

	$effect(() => {
		const open = expanded;
		untrack(() => reveal(open));
	});
	onDestroy(() => motion?.cancel());
</script>

<div bind:this={panel} {id} inert={!expanded} class="overflow-clip">
	{#if expanded || retained}
		{@render children()}
	{/if}
</div>
