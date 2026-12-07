<script lang="ts">
	import { ChevronRight } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	type RulePolicyFilter = 'all' | 'auto' | 'direct' | 'reject';

	let policyFilter = $state<RulePolicyFilter>('all');

	const chips = $derived<Array<{ id: RulePolicyFilter; label: string; count: number }>>([
		{ id: 'all', label: '全部', count: mobileApp.ruleCounts.total },
		{ id: 'auto', label: '自动', count: mobileApp.ruleCounts.auto },
		{ id: 'direct', label: '直连', count: mobileApp.ruleCounts.direct },
		{ id: 'reject', label: '拒绝', count: mobileApp.ruleCounts.reject },
	]);

	const filteredRules = $derived(
		policyFilter === 'all'
			? mobileApp.rules
			: mobileApp.rules.filter((rule) => rule.policy === policyFilter),
	);

	function policyColorClass(policy: 'auto' | 'direct' | 'reject'): string {
		if (policy === 'direct') return 'text-m-green';
		if (policy === 'reject') return 'text-m-red';
		return 'text-m-blue';
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<MobileSubHeader title="规则" />

	<div class="flex flex-none flex-wrap items-center gap-1.5 px-4 pb-2.5">
		{#each chips as chip (chip.id)}
			{@const active = policyFilter === chip.id}
			<button
				data-slot="surface-button"
				type="button"
				aria-pressed={active}
				onclick={() => (policyFilter = chip.id)}
				class="-my-1.5 inline-flex min-h-[44px] min-w-[44px] items-center justify-center py-1.5 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				<span
					class="inline-flex h-[32px] items-center gap-1 rounded-full px-3 text-[15px] leading-[20px] tracking-normal transition-colors {active
						? 'bg-m-seg-active font-medium text-m-blue shadow-[0_1px_2px_rgba(0,0,0,0.12)] m-dark:shadow-[0_1px_2px_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.08)]'
						: 'bg-m-seg font-normal text-m-body active:opacity-80'}"
				>
					<span>{chip.label}</span>
					<span class="font-num tnum">{chip.count}</span>
				</span>
			</button>
		{/each}
	</div>

	<div class="min-h-0 flex-1 overflow-y-auto [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		{#if filteredRules.length === 0}
			<Card variant="mobile" class="mx-4 px-4 py-8 text-center">
				<p class="text-[15px] leading-[20px] font-normal tracking-normal text-m-muted">当前筛选下没有规则</p>
			</Card>
		{:else}
			<Card variant="mobile" class="mx-4">
				{#each filteredRules as rule (rule.id)}
					<button
						data-slot="surface-button"
						type="button"
						onclick={() => mobileNav.open('rule-detail', { ruleId: rule.id })}
						class="flex w-full items-center gap-2.5 border-b-[0.5px] border-m-line px-4 py-3 text-left last:border-b-0 active:bg-m-bg"
					>
						<div class="min-w-0 flex-1">
							<div class="text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
								{rule.type}
							</div>
							<div class="mt-0.5 truncate text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
								{rule.match}
							</div>
						</div>
						<span class="flex-none text-[13px] leading-[18px] font-normal tracking-normal {policyColorClass(rule.policy)}">
							{rule.outbound}
						</span>
						<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
					</button>
				{/each}
			</Card>
			<p class="px-7 pt-2.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">规则随当前配置下发。</p>
		{/if}
	</div>
</div>
