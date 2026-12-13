<script lang="ts">
	import { Check } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import * as Sheet from '$lib/components/ui/sheet';
	import { mobileNav, type NodeDisplaySection } from '$lib/features/mobile-v2/navigation.svelte';
	import { nodeDisplay } from '$lib/features/mobile-v2/node-display';

	let { section }: { section: NodeDisplaySection } = $props();
	const setting = $derived(nodeDisplay[section]);
</script>

<Sheet.Root
	open={true}
	onOpenChange={(open) => {
		if (!open) mobileNav.closeSheet();
	}}
>
	<Sheet.Content variant="mobile" title={'节点' + setting.label}>
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mb-3 rounded-[var(--m-r-card-sheet)]">
			{#each setting.options as opt (opt.id)}
				{@const active = setting.current === opt.id}
				<button
					data-slot="surface-button"
					type="button"
					aria-pressed={active}
					class="m-divider-row flex min-h-[48px] w-full items-center justify-between px-4 py-3 text-left text-[16px] leading-[22px] tracking-normal active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {active
						? 'font-medium text-m-blue-text'
						: 'font-normal text-m-text'}"
					onclick={() => {
						opt.select();
						mobileNav.closeSheet();
					}}
				>
					<span>{'title' in opt ? opt.title : opt.label}</span>
					{#if active}
						<Check size={18} strokeWidth={1.75} class="flex-none text-m-blue" aria-hidden="true" />
					{/if}
				</button>
			{/each}
		</Card>

		<button
			data-slot="surface-button"
			type="button"
			class="grid h-[50px] w-full place-items-center rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => mobileNav.closeSheet()}
		>
			取消
		</button>
	</Sheet.Content>
</Sheet.Root>
