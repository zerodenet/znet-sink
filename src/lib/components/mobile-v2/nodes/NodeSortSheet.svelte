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
		<Card variant="mobile" class="mb-3 rounded-[16px]">
			{#each OPTIONS as opt (opt.id)}
				{@const active = mobileApp.nodeSort === opt.id}
				<button
					data-slot="surface-button"
					type="button"
					aria-pressed={active}
					class="flex min-h-[48px] w-full items-center justify-between border-b-[0.5px] border-m-line px-4 py-3 text-left text-[15px] leading-[1.35] font-semibold tracking-[-0.01em] last:border-b-0 active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {active
						? 'text-m-blue'
						: 'text-m-text'}"
					onclick={() => mobileApp.setNodeSort(opt.id)}
				>
					<span>{opt.label}</span>
					{#if active}
						<Check size={18} strokeWidth={2.4} class="flex-none text-m-blue" aria-hidden="true" />
					{/if}
				</button>
			{/each}
		</Card>

		<button
			data-slot="surface-button"
			type="button"
			class="grid h-[48px] w-full place-items-center rounded-[14px] bg-m-card text-[16px] font-semibold text-m-text shadow-(--m-card-shadow) active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => mobileNav.closeSheet()}
		>
			取消
		</button>
	</Sheet.Content>
</Sheet.Root>
