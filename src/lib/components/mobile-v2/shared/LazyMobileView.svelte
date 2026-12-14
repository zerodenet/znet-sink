<script lang="ts">
	import type { Component } from 'svelte';

	type ModuleLoader = () => Promise<{ default: Component<any> }>;

	interface Props {
		loader: ModuleLoader;
		props?: Record<string, any>;
	}

	let { loader, props = {} }: Props = $props();

	let LoadedComponent = $state<Component<any> | null>(null);

	$effect(() => {
		const currentLoader = loader;
		const cached = moduleCache.get(currentLoader);
		if (cached) {
			LoadedComponent = cached;
			return;
		}
		let cancelled = false;
		void currentLoader()
			.then((mod) => {
				const comp = mod.default;
				moduleCache.set(currentLoader, comp);
				if (!cancelled) {
					LoadedComponent = comp;
				}
			})
			.catch((err) => {
				console.warn('[LazyMobileView] failed to load view chunk', err);
			});
		return () => {
			cancelled = true;
		};
	});
</script>

<script module lang="ts">
	import type { Component as SvelteComponent } from 'svelte';
	const moduleCache = new WeakMap<() => Promise<{ default: SvelteComponent<any> }>, SvelteComponent<any>>();
</script>

{#if LoadedComponent}
	{@const Comp = LoadedComponent}
	<Comp {...props} />
{/if}
