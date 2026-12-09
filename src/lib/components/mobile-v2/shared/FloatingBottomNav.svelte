<script lang="ts" module>
	import { tv } from 'tailwind-variants';

	const navItemVariants = tv({
		slots: {
			btn: 'relative flex h-14 min-w-0 flex-1 flex-col items-center justify-center gap-[3px] text-[13px] leading-[16px] font-medium tracking-[0.02em] transition-colors duration-150 active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue',
			icon: 'grid size-5 place-items-center',
		},
		variants: {
			active: {
				true: {
					btn: 'text-m-blue-text',
					icon: 'text-m-blue',
				},
				false: {
					btn: 'text-m-sub',
				},
			},
		},
	});
</script>

<script lang="ts">
	import { Activity, Home, Settings } from '@lucide/svelte';
	import type { MobileV2Tab } from '$lib/features/mobile-v2/navigation.svelte';
	import NodesNetIcon from './NodesNetIcon.svelte';

	let {
		activeTab,
		onSelect,
	}: {
		activeTab: MobileV2Tab;
		onSelect: (tab: MobileV2Tab) => void;
	} = $props();

	const TABS: Array<{ id: MobileV2Tab; label: string }> = [
		{ id: 'home', label: '首页' },
		{ id: 'nodes', label: '节点' },
		{ id: 'connections', label: '连接' },
		{ id: 'settings', label: '设置' },
	];
</script>

<nav
	aria-label="主导航"
	class="relative z-20 flex flex-none border-t-[0.5px] border-m-line bg-m-card px-2 pb-[env(safe-area-inset-bottom,0px)]"
>
	{#each TABS as tab (tab.id)}
		{@const active = activeTab === tab.id}
		{@const styles = navItemVariants({ active })}
		<button
			data-slot="surface-button"
			type="button"
			class={styles.btn()}
			aria-current={active ? 'page' : undefined}
			onclick={() => onSelect(tab.id)}
		>
			<span class={styles.icon()}>
				{#if tab.id === 'home'}
					<Home size={20} strokeWidth={1.75} aria-hidden="true" />
				{:else if tab.id === 'nodes'}
					<NodesNetIcon size={20} strokeWidth={1.75} />
				{:else if tab.id === 'connections'}
					<Activity size={20} strokeWidth={1.75} aria-hidden="true" />
				{:else}
					<Settings size={20} strokeWidth={1.75} aria-hidden="true" />
				{/if}
			</span>
			<span>{tab.label}</span>
		</button>
	{/each}
</nav>
