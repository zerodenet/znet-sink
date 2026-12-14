<script lang="ts">
	import { ChevronRight, Copy } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import {
		computeGroupImpactScope,
		formatRuleActionLabel,
		formatRuleTypeLabel,
		resolveRuleDetailBinding,
		resolveRuleEffectivePolicy,
		resolveTargetPolicyGroup,
		type MobileRulePolicy,
		type ProjectedConditionNode,
	} from '$lib/features/mobile-v2/rules-projection';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import PolicyGroupIcon from './PolicyGroupIcon.svelte';

	const VALUES_PAGE_SIZE = 60;

	let {
		ruleKey,
		ruleId,
		profileId,
		snapshotRevision,
	}: {
		ruleKey?: string;
		ruleId?: string;
		profileId?: string;
		snapshotRevision?: string;
	} = $props();

	let visibleValuesLimit = $state(VALUES_PAGE_SIZE);
	let showRawRegex = $state(false);

	const projection = $derived(mobileApp.rulesProjection);

	const binding = $derived(
		resolveRuleDetailBinding(projection, {
			ruleKey,
			ruleId,
			profileId,
			snapshotRevision,
		}),
	);

	const rule = $derived(binding.status === 'matched' ? binding.rule : undefined);

	const targetPolicyGroup = $derived(resolveTargetPolicyGroup(rule, mobileApp.groups));

	const resolvedPolicy = $derived(
		rule ? resolveRuleEffectivePolicy(rule, mobileApp.groups) : null,
	);

	const currentOutboundChain = $derived.by(() => {
		if (!resolvedPolicy?.selectedOutboundLabel) return null;
		if (
			resolvedPolicy.leafOutboundLabel &&
			resolvedPolicy.leafOutboundLabel !== resolvedPolicy.selectedOutboundLabel
		) {
			return `${resolvedPolicy.selectedOutboundLabel} → ${resolvedPolicy.leafOutboundLabel}`;
		}
		return resolvedPolicy.selectedOutboundLabel;
	});

	const targetImpact = $derived(
		targetPolicyGroup
			? computeGroupImpactScope(targetPolicyGroup.name, mobileApp.groups, projection)
			: null,
	);

	const isCompoundCondition = $derived(
		Boolean(rule?.conditionTree.children && rule.conditionTree.children.length > 0),
	);

	const hasDecodedRawRegex = $derived(
		Boolean(
			rule &&
				rule.type === 'DOMAIN' &&
				rule.rawExpressions &&
				rule.rawExpressions.length > 0,
		),
	);

	const visibleValues = $derived(
		rule ? rule.values.slice(0, visibleValuesLimit) : [],
	);
	const remainingValues = $derived(
		rule ? Math.max(0, rule.values.length - visibleValues.length) : 0,
	);

	function policyColorClass(policy: MobileRulePolicy): string {
		if (policy === 'direct') return 'text-m-green-text';
		if (policy === 'reject') return 'text-m-red-text';
		if (policy === 'dns' || policy === 'other') return 'text-m-sub';
		return 'text-m-blue-text';
	}

	function policyPillClass(policy: MobileRulePolicy): string {
		if (policy === 'direct') {
			return 'bg-[color-mix(in_srgb,var(--m-green)_12%,var(--m-card))] text-m-green-text';
		}
		if (policy === 'reject') return 'bg-m-red-soft text-m-red-text';
		if (policy === 'dns' || policy === 'other') return 'bg-m-fill text-m-sub';
		return 'bg-m-blue-soft text-m-blue-text';
	}

	function effectiveActionTag(policy: MobileRulePolicy): string | null {
		if (policy === 'direct') return '当前直连';
		if (policy === 'reject') return '当前拒绝';
		return null;
	}

	function fixedTargetExplanation(policy: MobileRulePolicy, outbound: string): string {
		if (policy === 'direct') return '由订阅规则固定为直连，不可在此切换节点';
		if (policy === 'reject') return '由订阅规则固定为拒绝，不可在此切换节点';
		if (policy === 'dns') return '由订阅规则交由 DNS 处理，不可在此切换节点';
		if (policy === 'other') return `动作「${outbound}」不可在此切换节点`;
		return '该目标出站不在当前策略组列表中，无法在此直接切换';
	}

	async function copyConditionValue(value: string) {
		try {
			if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
				await navigator.clipboard.writeText(value);
			}
			mobileApp.showToast('已复制匹配条件');
		} catch {
			mobileApp.showToast('复制失败，请手动选择复制', { tone: 'error' });
		}
	}
</script>

{#snippet conditionNodeBlock(node: ProjectedConditionNode, depth: number)}
	<div class={depth > 0 ? 'mt-2 border-l-2 border-m-line pl-3' : ''}>
		<div class="flex flex-wrap items-center gap-1.5">
			<span class="inline-flex items-center rounded-[5px] bg-m-fill px-1.5 py-0.5 font-mono text-[11px] leading-[14px] font-semibold text-m-body">
				{node.type}
			</span>
			{#if node.diagnostic}
				<span class="text-[12px] leading-[17px] text-m-red-text">{node.diagnostic}</span>
			{/if}
		</div>
		{#if node.children && node.children.length > 0}
			<div class="mt-1.5 space-y-1.5">
				{#each node.children as child, idx (`${depth}:${idx}:${child.type}`)}
					{@render conditionNodeBlock(child, depth + 1)}
				{/each}
			</div>
		{:else if node.values.length > 0}
			<div class="mt-1.5 space-y-1">
				{#each node.values as val, idx (`${depth}:${idx}:${val}`)}
					<button
						data-slot="surface-button"
						type="button"
						onclick={() => void copyConditionValue(val)}
						class="flex min-h-[40px] w-full items-center justify-between gap-2 rounded-[var(--m-r-row)] bg-m-fill/60 px-2.5 py-1.5 text-left active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					>
						<span class="min-w-0 flex-1 break-all font-mono text-[13px] leading-[19px] text-m-text">
							{val}
						</span>
						<Copy size={13} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
					</button>
				{/each}
			</div>
		{/if}
	</div>
{/snippet}

<div class="flex min-h-0 flex-1 flex-col overflow-hidden">
	<MobileSubHeader title="规则详情" />

	<div class="min-h-0 flex-1 overflow-y-auto pt-2 [&::-webkit-scrollbar]:hidden [scrollbar-width:none] pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		{#if binding.status === 'stale'}
			<Card variant="mobile" class="mx-4 items-center px-5 py-8 text-center" data-rule-detail-stale="">
				<p class="text-[16px] leading-[22px] font-semibold text-m-text">
					规则已变更，请返回列表查看
				</p>
				<p class="mt-1.5 text-[13px] leading-[18px] text-m-muted">
					当前配置或规则列表已更新，为避免误读其他规则，请返回规则列表重新打开。
				</p>
				<button
					data-slot="surface-button"
					type="button"
					onclick={() => mobileNav.back()}
					class="mt-4 inline-flex min-h-11 items-center justify-center rounded-full bg-m-blue-soft px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					返回规则列表
				</button>
			</Card>
		{:else if !rule}
			<Card variant="mobile" class="mx-4 items-center px-5 py-8 text-center">
				<p class="text-[15px] leading-[20px] font-normal tracking-normal text-m-muted">
					未找到对应路由规则，请返回列表查看。
				</p>
				<button
					data-slot="surface-button"
					type="button"
					onclick={() => mobileNav.back()}
					class="mt-4 inline-flex min-h-11 items-center justify-center rounded-full bg-m-blue-soft px-4 text-[14px] leading-[20px] font-medium text-m-blue-text active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					返回规则列表
				</button>
			</Card>
		{:else}
			<!-- 1. Prominent Target Policy Action Card (1-tap jump to policy group exit) -->
			<Card variant="mobile" class="mx-4" data-rule-target-card="">
				{#if targetPolicyGroup && resolvedPolicy}
					{@const actionTag = effectiveActionTag(resolvedPolicy.effectivePolicy)}
					<button
						data-slot="surface-button"
						type="button"
						onclick={() => mobileNav.open('group-detail', { group: targetPolicyGroup.name })}
						class="flex min-h-[76px] w-full items-center gap-3 px-4 py-3.5 text-left transition-colors duration-150 active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					>
						<PolicyGroupIcon name={targetPolicyGroup.name} size={38} />
						<div class="min-w-0 flex-1">
							<div class="flex flex-wrap items-center gap-1.5">
								<span class="text-[12px] leading-[16px] font-medium text-m-sub">目标策略组</span>
								{#if actionTag}
									<span class="inline-flex items-center rounded-[5px] px-1.5 py-0.5 text-[10px] leading-[12px] font-semibold {policyPillClass(resolvedPolicy.effectivePolicy)}">
										{actionTag}
									</span>
								{/if}
								{#if targetImpact?.isPrimaryExit}
									<span class="inline-flex items-center rounded-[5px] bg-m-blue-soft px-1.5 py-0.5 text-[10px] leading-[12px] font-semibold text-m-blue-text">
										主出口
									</span>
								{/if}
							</div>
							<div class="mt-0.5 break-words text-[16px] leading-[22px] font-semibold {policyColorClass(resolvedPolicy.effectivePolicy)}">
								{resolvedPolicy.outboundDisplayName}
							</div>
							{#if currentOutboundChain}
								<div class="mt-1 truncate text-[12px] leading-[17px] font-medium text-m-body">
									当前出站：<span class={policyColorClass(resolvedPolicy.effectivePolicy)}>{currentOutboundChain}</span>
								</div>
							{/if}
							<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
								{#if targetImpact?.isPrimaryExit && targetImpact.dependentGroups.length > 0}
									点按切换出站，同步影响兜底及 {targetImpact.dependentGroups.length} 个联动分组
								{:else if targetImpact && targetImpact.directRuleCount > 0}
									点按切换出站，影响命中它的 {targetImpact.directRuleCount} 条规则
								{:else}
									点按前往该策略组切换当前出站
								{/if}
							</div>
						</div>
						<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
					</button>
				{:else if resolvedPolicy}
					<div class="px-4 py-3.5">
						<div class="flex items-center justify-between gap-3">
							<span class="text-[13px] leading-[18px] font-medium text-m-sub">目标策略</span>
							<span class="inline-flex items-center rounded-[6px] px-2 py-0.5 text-[14px] leading-[20px] font-semibold {policyPillClass(resolvedPolicy.effectivePolicy)}">
								{resolvedPolicy.outboundDisplayName}
							</span>
						</div>
						<p class="mt-1.5 text-[12px] leading-[17px] font-normal text-m-muted">
							{fixedTargetExplanation(resolvedPolicy.effectivePolicy, resolvedPolicy.outboundDisplayName)}
						</p>
					</div>
				{/if}
			</Card>

			<!-- 2. Match Conditions (elevated for fast troubleshooting, tap-to-copy) -->
			{#if isCompoundCondition}
				<div class="flex items-center justify-between px-8 pt-5 pb-2">
					<h2 class="font-num tnum text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						匹配条件（复合条件 · {rule.valueCount} 项）
					</h2>
					<span class="text-[12px] leading-[16px] text-m-muted">点按可复制</span>
				</div>
				<Card variant="mobile" class="mx-4 px-4 py-3.5" data-rule-condition-tree="">
					{@render conditionNodeBlock(rule.conditionTree, 0)}
				</Card>
			{:else if rule.values.length > 0}
				<div class="flex items-center justify-between px-8 pt-5 pb-2">
					<h2 class="font-num tnum text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						匹配条件（共 {rule.valueCount} 项）
					</h2>
					<span class="text-[12px] leading-[16px] text-m-muted">点按可复制</span>
				</div>
				<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4">
					{#each visibleValues as value, idx (`${idx}:${value}`)}
						<button
							data-slot="surface-button"
							type="button"
							onclick={() => void copyConditionValue(value)}
							class="m-divider-row flex min-h-[44px] w-full items-center gap-3 px-4 py-2.5 text-left active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						>
							<span class="font-num tnum min-w-[20px] flex-none text-right text-[12px] leading-[16px] text-m-muted">
								{idx + 1}
							</span>
							<span class="min-w-0 flex-1 break-all font-mono text-[14px] leading-[20px] font-normal text-m-text">
								{value}
							</span>
							<Copy size={14} strokeWidth={1.9} class="flex-none text-m-muted" aria-hidden="true" />
						</button>
					{/each}
				</Card>

				{#if remainingValues > 0}
					<div class="mx-4 mt-2.5 flex justify-center">
						<button
							data-slot="surface-button"
							type="button"
							onclick={() => (visibleValuesLimit += VALUES_PAGE_SIZE)}
							class="font-num tnum inline-flex min-h-11 w-full items-center justify-center rounded-[var(--m-r-inner)] bg-m-card px-4 text-[14px] leading-[20px] font-medium text-m-blue-text shadow-(--m-card-shadow) active:bg-m-fill focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							展开更多条件（剩余 {remainingValues} 项）
						</button>
					</div>
				{/if}
			{:else if rule.diagnostic}
				<Card variant="mobile" class="mx-4 mt-3 px-4 py-3.5">
					<p class="text-[13px] leading-[19px] text-m-red-text">{rule.diagnostic}</p>
				</Card>
			{/if}

			{#if hasDecodedRawRegex && rule.rawExpressions}
				<div class="mx-4 mt-2.5">
					<button
						data-slot="surface-button"
						type="button"
						aria-expanded={showRawRegex}
						onclick={() => (showRawRegex = !showRawRegex)}
						class="inline-flex min-h-11 items-center gap-1.5 px-4 text-[13px] leading-[18px] font-medium text-m-blue-text active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						<span>{showRawRegex ? '收起原始正则表达式' : '查看原始正则表达式'}</span>
					</button>
					{#if showRawRegex}
						<Card variant="mobile" class="m-divider-list m-divider-inset-text mt-1">
							{#each rule.rawExpressions as expr, idx (`raw:${idx}:${expr}`)}
								<button
									data-slot="surface-button"
									type="button"
									onclick={() => void copyConditionValue(expr)}
									class="m-divider-row flex min-h-[44px] w-full items-center gap-3 px-4 py-2.5 text-left active:bg-m-bg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
								>
									<span class="min-w-0 flex-1 break-all font-mono text-[12px] leading-[18px] text-m-sub">
										{expr}
									</span>
									<Copy size={13} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
								</button>
							{/each}
						</Card>
					{/if}
				</div>
			{/if}

			{#if rule.ruleSetRefs && rule.ruleSetRefs.length > 0}
				<div class="px-8 pt-5 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					引用规则集（{rule.ruleSetRefs.length} 个）
				</div>
				<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4">
					{#each rule.ruleSetRefs as ref (ref.tag)}
						<div class="m-divider-row px-4 py-3">
							<div class="flex items-center justify-between gap-3">
								<span class="min-w-0 break-words text-[15px] leading-[20px] font-medium text-m-text">
									{ref.name}
								</span>
								<span class="font-num tnum flex-none text-[12px] leading-[17px] text-m-muted">
									{typeof ref.entryCount === 'number'
										? `${ref.entryCount.toLocaleString('zh-CN')} 条目`
										: '条目数未知'}
								</span>
							</div>
							<div class="mt-0.5 break-all font-mono text-[12px] leading-[17px] text-m-sub">
								{ref.tag}
							</div>
						</div>
					{/each}
				</Card>
			{/if}

			<!-- 3. Compact Rule Metadata -->
			<div class="px-8 pt-5 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
				规则信息
			</div>
			<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4">
				<dl class="m-0">
					<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
						<dt class="flex-none text-[15px] leading-[21px] font-normal tracking-normal text-m-text">规则序号</dt>
						<dd class="font-num tnum m-0 text-right text-[14px] leading-[20px] font-normal tracking-normal text-m-sub">
							#{rule.order}{#if rule.isFinal} · 默认兜底{:else if rule.isCatchAll} · 显式通配{/if}
						</dd>
					</div>

					<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
						<dt class="flex-none text-[15px] leading-[21px] font-normal tracking-normal text-m-text">匹配类型</dt>
						<dd class="m-0 flex items-center justify-end gap-1.5">
							<span class="text-[14px] leading-[20px] font-normal text-m-sub">
								{formatRuleTypeLabel(rule.type)}
							</span>
							<span class="rounded-[5px] bg-m-fill px-1.5 py-0.5 font-mono text-[11px] leading-[15px] font-medium text-m-muted">
								{rule.type}
							</span>
						</dd>
					</div>

					{#if rule.actionType !== 'route'}
						<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
							<dt class="flex-none text-[15px] leading-[21px] font-normal tracking-normal text-m-text">动作说明</dt>
							<dd class="m-0 text-right text-[14px] leading-[20px] font-normal tracking-normal text-m-sub">
								{formatRuleActionLabel(rule.actionType)}
							</dd>
						</div>
					{/if}

					<div class="m-divider-row flex min-h-[48px] items-start justify-between gap-4 px-4 py-3">
						<dt class="flex-none text-[15px] leading-[21px] font-normal tracking-normal text-m-text">所属配置</dt>
						<dd class="m-0 min-w-0 break-words text-right text-[14px] leading-[20px] font-normal text-m-sub">
							{projection.profileName ?? '当前配置'}{#if projection.sourceKind === 'demo'}（演示数据）{/if}
						</dd>
					</div>
				</dl>
			</Card>

			<p class="px-8 pt-3 text-[12px] leading-[17px] font-normal tracking-normal text-m-muted">
				以上为当前配置中的规则，按序号自上而下匹配，命中首条后生效。
			</p>
		{/if}
	</div>
</div>
