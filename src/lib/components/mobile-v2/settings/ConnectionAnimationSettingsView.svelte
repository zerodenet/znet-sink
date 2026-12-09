<script lang="ts">
	import { Check } from '@lucide/svelte';
	import { RadioGroup } from 'bits-ui';
	import { Card } from '$lib/components/ui/card';
	import {
		CONNECTION_DOG_OPTIONS,
		isConnectionDogStyle,
		mobileApp,
	} from '$lib/features/mobile-v2/state.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import ConnectionDogFront from './ConnectionDogFront.svelte';

	function handleSelectStyle(value: string) {
		if (isConnectionDogStyle(value)) {
			mobileApp.setConnectionDogStyle(value);
		}
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="连接动画" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(32px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<div class="shrink-0 px-6 pt-4 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			选择动画
		</div>

		<Card variant="mobile" class="mx-4 p-3.5">
			<RadioGroup.Root
				aria-label="选择动画"
				value={mobileApp.connectionDogStyle}
				onValueChange={handleSelectStyle}
				class="grid grid-cols-2 gap-x-3.5 gap-y-4"
			>
				{#each CONNECTION_DOG_OPTIONS as opt (opt.id)}
					{@const isActive = mobileApp.connectionDogStyle === opt.id}
					<RadioGroup.Item
						value={opt.id}
						aria-label={opt.label}
						onclick={() => handleSelectStyle(opt.id)}
						class="group flex flex-col items-center gap-2 rounded-[14px] transition-transform duration-150 outline-none active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						{#snippet children({ checked })}
							{@const selected = checked || isActive}
							<span
								class="relative block aspect-square w-full overflow-hidden rounded-[14px] transition-[box-shadow,background-color] duration-150 {selected
									? 'bg-[#F4F7FC] ring-2 ring-m-blue m-dark:bg-m-elev m-orange:bg-m-bg m-pink:bg-m-bg m-lavender:bg-m-bg'
									: 'bg-m-bg ring-1 ring-m-line'}"
								aria-hidden="true"
							>
								{#if selected}
									<span
										class="absolute top-2.5 right-2.5 z-10 grid size-[20px] place-items-center rounded-full bg-m-blue text-white shadow-xs"
									>
										<Check size={12} strokeWidth={2.75} />
									</span>
								{/if}
								<ConnectionDogFront style={opt.id} />
							</span>

							<span
								class="text-[15px] leading-[20px] tracking-normal transition-colors {selected
									? 'font-semibold text-m-text'
									: 'font-normal text-m-body'}"
							>
								{opt.label}
							</span>
						{/snippet}
					</RadioGroup.Item>
				{/each}
			</RadioGroup.Root>
		</Card>
	</div>
</div>
