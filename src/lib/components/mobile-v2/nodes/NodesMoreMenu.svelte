<script lang="ts">
	import { cubicOut } from 'svelte/easing';
	import { ArrowDownWideNarrow, Check, ChevronRight, EyeOff, Grid2X2, Image, Search, Type } from '@lucide/svelte';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { nodeDisplay } from '$lib/features/mobile-v2/node-display';

	let { open, onClose }: { open: boolean; onClose: () => void } = $props();
	const sections = [
		['sort', ArrowDownWideNarrow],
		['layout', Grid2X2],
		['size', Type],
		['icon', Image],
	] as const;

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
	{@const profile = mobileApp.activeProfile}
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
		class="m-node-more-menu absolute top-[calc(100%+8px)] right-[7px] z-40 w-[202px] max-w-[calc(100vw-32px)] max-h-[calc(100dvh-64px-env(safe-area-inset-top,0px))] overflow-y-auto rounded-[16px]"
	>
		<button
			data-slot="surface-button"
			type="button"
			role="menuitem"
			aria-label="搜索节点"
			class="m-node-more-item flex min-h-[46px] w-full items-center gap-2.5 px-4 text-left text-[15px] leading-[21px] text-m-text"
			onclick={() => handleSelect(() => mobileNav.open('node-search'))}
		>
			<Search size={18} strokeWidth={1.75} class="m-node-more-icon" aria-hidden="true" />
			<span>搜索节点</span>
		</button>
		{#each sections as [section, Icon] (section)}
			{@const setting = nodeDisplay[section]}
			{@const selected = setting.options.find(option => option.id === setting.current)}
			<button
				data-slot="surface-button"
				type="button"
				role="menuitem"
				aria-label={'节点' + setting.label}
				aria-haspopup="dialog"
				class="m-node-more-item flex min-h-[46px] w-full items-center gap-2.5 px-4 text-left text-[15px] leading-[21px] text-m-text"
				onclick={() => handleSelect(() => mobileNav.openSheet({ kind: 'node-display', section }))}
			>
				<Icon size={18} strokeWidth={1.75} class="m-node-more-icon flex-none" aria-hidden="true" />
				<span class="flex-1">{setting.label}</span>
				<span class="text-[13px] text-m-sub">{selected?.label}</span>
				<ChevronRight size={14} class="-ml-1.5 flex-none text-m-muted" aria-hidden="true" />
			</button>
		{/each}
		{#if profile?.kind === 'subscription'}
			<button
				data-slot="surface-button"
				type="button"
				role="menuitemcheckbox"
				aria-checked={mobileApp.autoHideTimeoutNodesActive}
				class="m-node-more-item flex min-h-[46px] w-full items-center gap-2.5 px-4 text-left text-[15px] leading-[21px] text-m-text aria-checked:text-m-blue-text"
				onclick={() => handleSelect(() => mobileApp.setAutoHideTimeoutNodes(profile.id, !mobileApp.autoHideTimeoutNodesActive))}
			>
				<EyeOff size={18} strokeWidth={1.75} class="flex-none" aria-hidden="true" />
				<span class="flex-1">隐藏超时节点</span>
				{#if mobileApp.autoHideTimeoutNodesActive}
					<Check size={16} strokeWidth={2} aria-hidden="true" />
				{/if}
			</button>
		{/if}
	</div>
{/if}
