<script lang="ts">
	import { cubicOut } from 'svelte/easing';
	import { ArrowUpDown, Plus, Search } from '@lucide/svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import type { NodeSortBy } from '$lib/features/mobile-v2/state.svelte';

	interface Props {
		open: boolean;
		nodeSort: NodeSortBy;
		onClose: () => void;
		onSort: () => void;
		onSearch: () => void;
		onAdd: () => void;
	}

	let { open, nodeSort, onClose, onSort, onSearch, onAdd }: Props = $props();

	const sortActive = $derived(nodeSort !== 'latency');

	$effect(() => {
		if (!open) return;
		const unregisterBack = mobileNav.registerBackGuard(() => {
			if (!open) return false;
			onClose();
			return true;
		});
		const onKeyDown = (event: KeyboardEvent) => {
			if (event.key !== 'Escape' || event.defaultPrevented) return;
			event.preventDefault();
			onClose();
		};
		window.addEventListener('keydown', onKeyDown);
		return () => {
			unregisterBack();
			window.removeEventListener('keydown', onKeyDown);
		};
	});

	function popoverTransition(_node: Element) {
		const reduced =
			typeof window !== 'undefined' &&
			typeof window.matchMedia === 'function' &&
			window.matchMedia('(prefers-reduced-motion: reduce)').matches;
		return {
			duration: reduced ? 0 : 140,
			easing: cubicOut,
			css: (t: number) => `opacity: ${t}; transform: scale(${0.94 + 0.06 * t});`,
		};
	}

	function handleSelect(action: () => void) {
		onClose();
		action();
	}
</script>

{#if open}
	<button
		data-slot="surface-button"
		data-mobile-compact=""
		type="button"
		tabindex="-1"
		aria-label="关闭更多菜单"
		class="fixed inset-0 z-30 bg-transparent"
		onclick={onClose}
	></button>

	<div
		id="nodes-more-menu"
		data-node-more-menu=""
		role="menu"
		aria-label="更多操作"
		transition:popoverTransition
		class="m-node-more-menu absolute top-[calc(100%+8px)] right-[7px] z-40 w-[156px] max-w-[calc(100vw-32px)] overflow-hidden rounded-[14px]"
	>
		<button
			data-slot="surface-button"
			type="button"
			role="menuitem"
			aria-label="节点排序"
			data-active={sortActive ? '' : undefined}
			class="m-node-more-item flex min-h-[46px] w-full items-center gap-3 px-4 text-left text-[16px] leading-[22px] font-normal tracking-normal {sortActive
				? 'text-m-blue-text'
				: 'text-m-text'}"
			onclick={() => handleSelect(onSort)}
		>
			<span
				class="grid w-5 flex-none place-items-center {sortActive
					? 'text-m-blue-text'
					: 'm-node-more-icon'}"
				aria-hidden="true"
			>
				<ArrowUpDown size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1 truncate">排序</span>
			{#if sortActive}
				<span class="size-1.5 flex-none rounded-full bg-m-blue" aria-hidden="true"></span>
			{/if}
		</button>

		<button
			data-slot="surface-button"
			type="button"
			role="menuitem"
			aria-label="搜索节点"
			class="m-node-more-item flex min-h-[46px] w-full items-center gap-3 px-4 text-left text-[16px] leading-[22px] font-normal tracking-normal text-m-text"
			onclick={() => handleSelect(onSearch)}
		>
			<span class="m-node-more-icon grid w-5 flex-none place-items-center" aria-hidden="true">
				<Search size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1 truncate">搜索</span>
		</button>

		<button
			data-slot="surface-button"
			type="button"
			role="menuitem"
			aria-label="添加配置"
			class="m-node-more-item flex min-h-[46px] w-full items-center gap-3 px-4 text-left text-[16px] leading-[22px] font-normal tracking-normal text-m-text"
			onclick={() => handleSelect(onAdd)}
		>
			<span class="m-node-more-icon grid w-5 flex-none place-items-center" aria-hidden="true">
				<Plus size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1 truncate">添加</span>
		</button>
	</div>
{/if}
