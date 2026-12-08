<script lang="ts">
	import { Check } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import * as Sheet from '$lib/components/ui/sheet';
	import { mobileApp, type ConnProtocolFilter } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';

	const OPTIONS: Array<{ id: ConnProtocolFilter; label: string }> = [
		{ id: 'all', label: '全部协议' },
		{ id: 'tcp', label: '仅 TCP' },
		{ id: 'udp', label: '仅 UDP' },
		{ id: 'dns', label: '仅 DNS' },
	];
</script>

<Sheet.Root
	open={true}
	onOpenChange={(open) => {
		if (!open) mobileNav.closeSheet();
	}}
>
	<Sheet.Content variant="mobile" title="按协议筛选">
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mb-3 rounded-[var(--m-r-card-sheet)]">
			{#each OPTIONS as opt (opt.id)}
				{@const active = mobileApp.connProtocolFilter === opt.id}
				<button
					data-slot="surface-button"
					type="button"
					aria-pressed={active}
					onclick={() => mobileApp.setConnProtocolFilter(opt.id)}
					class="m-divider-row flex min-h-[48px] w-full items-center justify-between px-4 py-3 text-left text-[16px] leading-[22px] active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue {active
						? 'font-medium text-m-blue-text'
						: 'font-normal text-m-text'}"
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
			onclick={() => mobileNav.closeSheet()}
			class="flex h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
		>
			取消
		</button>
	</Sheet.Content>
</Sheet.Root>
