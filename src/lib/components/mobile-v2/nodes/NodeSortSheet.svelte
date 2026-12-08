<script lang="ts">
	import { Check } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import * as Sheet from '$lib/components/ui/sheet';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { mobileApp, type NodeSortBy } from '$lib/features/mobile-v2/state.svelte';

	const OPTIONS: Array<{ id: NodeSortBy; label: string }> = [
		{ id: 'latency', label: '按延迟（低到高）' },
		{ id: 'name', label: '按名称' },
		{ id: 'protocol', label: '按协议' },
	];
</script>

<Sheet.Root
	open={true}
	onOpenChange={(open) => {
		if (!open) mobileNav.closeSheet();
	}}
>
	<Sheet.Content variant="mobile" title="节点排序">
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mb-3 rounded-[var(--m-r-card-sheet)]">
			{#each OPTIONS as opt (opt.id)}
				{@const active = mobileApp.nodeSort === opt.id}
				<button
					data-slot="surface-button"
					type="button"
					aria-pressed={active}
					class="m-divider-row flex min-h-[48px] w-full items-center justify-between px-4 py-3 text-left text-[16px] leading-[22px] tracking-normal active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {active
						? 'font-medium text-m-blue-text'
						: 'font-normal text-m-text'}"
					onclick={() => mobileApp.setNodeSort(opt.id)}
				>
					<span>{opt.label}</span>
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
