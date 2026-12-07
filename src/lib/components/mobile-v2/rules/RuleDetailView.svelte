<script lang="ts">
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { formatFlowDuration } from '$lib/features/mobile-v2/helpers';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	let { ruleId }: { ruleId?: string } = $props();

	const rule = $derived(
		(ruleId ? mobileApp.rules.find((r) => r.id === ruleId) : undefined) ?? mobileApp.rules[0],
	);

	function policyLabel(policy: 'auto' | 'direct' | 'reject'): string {
		if (policy === 'direct') return '直连';
		if (policy === 'reject') return '拒绝';
		return '自动';
	}

	function policyColorClass(policy: 'auto' | 'direct' | 'reject'): string {
		if (policy === 'direct') return 'text-m-green';
		if (policy === 'reject') return 'text-m-red';
		return 'text-m-blue';
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<MobileSubHeader title="规则详情" />

	<div class="min-h-0 flex-1 overflow-y-auto [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		{#if !rule}
			<Card variant="mobile" class="mx-4 px-4 py-8 text-center">
				<p class="text-[15px] leading-[20px] font-normal tracking-normal text-m-muted">暂无规则详情</p>
			</Card>
		{:else}
			<Card variant="mobile" class="mx-4">
				<div class="flex min-h-[48px] items-center justify-between gap-4 border-b-[0.5px] border-m-line px-4 py-3">
					<span class="flex-none text-[15px] leading-[20px] font-normal tracking-normal text-m-text">类型</span>
					<span class="text-right text-[14px] leading-[20px] font-normal tracking-normal text-m-muted">{rule.type}</span>
				</div>
				<div class="flex min-h-[48px] items-center justify-between gap-4 border-b-[0.5px] border-m-line px-4 py-3">
					<span class="flex-none text-[15px] leading-[20px] font-normal tracking-normal text-m-text">匹配</span>
					<span class="max-w-[65%] break-all text-right font-mono text-[14px] leading-[20px] font-normal tracking-normal text-m-muted">
						{rule.match}
					</span>
				</div>
				<div class="flex min-h-[48px] items-center justify-between gap-4 border-b-[0.5px] border-m-line px-4 py-3">
					<span class="flex-none text-[15px] leading-[20px] font-normal tracking-normal text-m-text">出站</span>
					<span class="max-w-[65%] truncate text-right text-[14px] leading-[20px] font-normal tracking-normal text-m-muted">
						{rule.outbound}
					</span>
				</div>
				<div class="flex min-h-[48px] items-center justify-between gap-4 border-b-[0.5px] border-m-line px-4 py-3">
					<span class="flex-none text-[15px] leading-[20px] font-normal tracking-normal text-m-text">策略</span>
					<span class="text-right text-[14px] leading-[20px] font-normal tracking-normal {policyColorClass(rule.policy)}">
						{policyLabel(rule.policy)}
					</span>
				</div>
				<div class="flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[15px] leading-[20px] font-normal tracking-normal text-m-text">规则条数</span>
					<span class="font-num tnum text-right text-[14px] leading-[20px] font-normal tracking-normal text-m-muted">
						{rule.hitCount} 条
					</span>
				</div>
			</Card>

			{#if rule.recentFlow}
				<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					最近命中连接
				</div>
				<Card variant="mobile" class="mx-4">
					<div class="flex min-h-[56px] items-center justify-between gap-3 px-4 py-3">
						<div class="min-w-0 flex-1">
							<div class="truncate text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
								{rule.recentFlow.host}{#if typeof rule.recentFlow.port === 'number' && rule.recentFlow.port > 0}<span class="font-num tnum text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">:{rule.recentFlow.port}</span>{/if}
							</div>
							<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
								{rule.recentFlow.protocol} · {rule.recentFlow.node}
							</div>
						</div>
						<span class="font-num tnum flex-none text-[14px] leading-[20px] font-normal tracking-normal text-m-muted">
							{formatFlowDuration(rule.recentFlow.durationSec)}
						</span>
					</div>
				</Card>
			{/if}

			<p class="px-7 pt-2.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
				规则来自当前生效配置，如需调整请更新订阅或配置源。
			</p>
		{/if}
	</div>
</div>
