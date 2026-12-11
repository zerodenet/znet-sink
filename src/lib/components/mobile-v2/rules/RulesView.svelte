<script lang="ts">
	import { ChevronRight } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	type RulePolicyFilter = 'all' | 'auto' | 'direct' | 'reject';
	let { onPickRule }: { onPickRule?: (id: string) => void } = $props();

	let policyFilter = $state<RulePolicyFilter>('all');
	let scrolled = $state(false);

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
		if (policy === 'direct') return 'text-m-green-text';
		if (policy === 'reject') return 'text-m-red-text';
		return 'text-m-blue-text';
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<MobileSubHeader title={onPickRule ? '选择规则出口' : '规则'} {scrolled} />
	{#if onPickRule}
		<p class="px-4 pt-2 text-[13px] leading-[18px] text-m-sub">
			预览客户端规则配置，不代表请求的实际出口，也不会修改规则或连接。
		</p>
	{/if}

	<div class="flex flex-none flex-wrap items-center gap-x-1.5 gap-y-3 px-4 pt-2 pb-2.5">
		{#each chips as chip (chip.id)}
			{@const active = policyFilter === chip.id}
			<button
				data-slot="surface-button"
				data-mobile-compact=""
				type="button"
				aria-pressed={active}
				onclick={() => (policyFilter = chip.id)}
				class="relative inline-flex h-[32px] items-center gap-1 rounded-full px-3 text-[14px] leading-[20px] tracking-normal transition-colors after:absolute after:-inset-y-1.5 after:inset-x-0 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {active
					? 'bg-m-seg-active font-medium text-m-blue-text shadow-[0_1px_2px_rgba(0,0,0,0.12)] m-dark:shadow-[0_1px_2px_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.08)]'
					: 'bg-m-seg font-normal text-m-body active:opacity-80'}"
			>
				<span>{chip.label}</span>
				<span class="font-num tnum">{chip.count}</span>
			</button>
		{/each}
	</div>

	<div
		onscroll={(e) => {
			scrolled = e.currentTarget.scrollTop > 0;
		}}
		class="min-h-0 flex-1 overflow-y-auto [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]"
	>
		{#if filteredRules.length === 0}
			<Card variant="mobile" class="mx-4 px-4 py-8 text-center">
				<p class="text-[15px] leading-[20px] font-normal tracking-normal text-m-muted">当前筛选下没有规则</p>
			</Card>
		{:else}
			<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4">
				{#each filteredRules as rule (rule.id)}
					<button
						data-slot="surface-button"
						type="button"
						disabled={!!onPickRule && rule.policy === 'reject'}
						onclick={() => onPickRule ? onPickRule(rule.id) : mobileNav.open('rule-detail', { ruleId: rule.id })}
						class="m-divider-row flex min-h-[60px] w-full items-center gap-2.5 px-4 py-2.5 text-left active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue disabled:opacity-60"
					>
						<div class="min-w-0 flex-1">
							<div class="truncate text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
								{rule.match}
							</div>
							<div class="truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
								{rule.type}
							</div>
						</div>
						<span class="flex-none text-[13px] leading-[18px] font-normal tracking-normal {policyColorClass(rule.policy)}">
							{rule.outbound}
						</span>
						<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
					</button>
				{/each}
			</Card>
			<p class="px-8 pt-2 text-[12px] leading-[17px] font-normal tracking-normal text-m-muted">规则随当前配置下发。</p>
		{/if}
	</div>
</div>
