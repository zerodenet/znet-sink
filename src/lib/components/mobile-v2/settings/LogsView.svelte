<script lang="ts">
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	type LogLevelFilter = 'all' | 'error' | 'warn' | 'info';

	const FILTERS: Array<{ id: LogLevelFilter; label: string }> = [
		{ id: 'all', label: '全部' },
		{ id: 'error', label: '错误' },
		{ id: 'warn', label: '警告' },
		{ id: 'info', label: '信息' },
	];

	const LEVEL_LABELS: Record<'error' | 'warn' | 'info', string> = {
		error: '错误',
		warn: '警告',
		info: '信息',
	};

	let levelFilter = $state<LogLevelFilter>('all');
	let copying = $state(false);
	let copyError = $state<string | null>(null);
	let listScrolled = $state(false);

	const filteredLogs = $derived(
		levelFilter === 'all'
			? mobileApp.logs
			: mobileApp.logs.filter((item) => item.level === levelFilter),
	);
	const canCopy = $derived(!copying && filteredLogs.length > 0);

	async function copyLogs() {
		if (!canCopy) return;
		copying = true;
		copyError = null;
		const text = filteredLogs
			.map(
				(item) =>
					`[${LEVEL_LABELS[item.level]}] ${item.title} — ${item.summary} (${item.timeLabel})`,
			)
			.join('\n');
		try {
			if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
				copyError = '复制失败，请手动长按复制';
				mobileApp.showToast('复制失败，请手动长按复制');
				return;
			}
			await navigator.clipboard.writeText(text);
			mobileApp.showToast('已复制日志摘要到剪贴板');
		} catch {
			copyError = '复制失败，请手动长按复制';
			mobileApp.showToast('复制失败，请手动长按复制');
		} finally {
			copying = false;
		}
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	{#snippet copyBtn()}
		<button
			data-slot="surface-button"
			type="button"
			disabled={!canCopy}
			class="inline-flex min-h-[44px] min-w-[44px] items-center justify-center rounded-[8px] px-2 text-[16px] font-semibold text-m-blue-text transition-opacity duration-150 active:opacity-60 disabled:cursor-not-allowed disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => void copyLogs()}
		>
			复制
		</button>
	{/snippet}

	<MobileSubHeader title="日志" right={copyBtn} scrolled={listScrolled} />

	<div class="flex flex-none flex-wrap gap-x-2 gap-y-3 px-4 pt-1.5 pb-3">
		{#each FILTERS as filter (filter.id)}
			{@const active = levelFilter === filter.id}
			<button
				data-slot="surface-button"
				data-mobile-compact=""
				type="button"
				aria-pressed={active}
				class="relative inline-flex h-[32px] min-h-0 items-center justify-center gap-1 rounded-full px-3.5 text-[14px] leading-[20px] transition-colors duration-150 after:absolute after:-inset-y-1.5 after:inset-x-0 after:content-[''] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {active
					? 'bg-m-seg-active font-medium text-m-blue-text shadow-(--m-chip-shadow)'
					: 'bg-m-seg font-normal text-m-body active:opacity-75'}"
				onclick={() => {
					levelFilter = filter.id;
					copyError = null;
				}}
			>
				{filter.label}
			</button>
		{/each}
	</div>

	{#if copyError}
		<p
			role="alert"
			class="shrink-0 px-8 pb-2 text-[12px] leading-[17px] font-medium text-m-red-text"
		>
			{copyError}
		</p>
	{/if}

	<div
		class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
		onscroll={(e) => {
			listScrolled = e.currentTarget.scrollTop > 2;
		}}
	>
		<Card variant="mobile" class="m-divider-list mx-4 mb-2">
			{#if filteredLogs.length === 0}
				<div class="flex flex-col items-center justify-center px-6 py-10 text-center">
					<div class="text-[16px] leading-[22px] font-medium text-m-body">
						暂无{levelFilter === 'all' ? '' : LEVEL_LABELS[levelFilter]}日志
					</div>
					<p class="mt-1 text-[13px] leading-[18px] font-normal text-m-muted">
						当前筛选条件下没有可显示的运行记录。
					</p>
				</div>
			{:else}
				{#each filteredLogs as item (item.id)}
					<div class="m-divider-row m-divider-inset-text flex items-start gap-3 px-4 py-3 select-text">
						<span
							class="mt-1.5 size-2 flex-none rounded-full {item.level === 'error'
								? 'bg-m-red'
								: item.level === 'warn'
									? 'bg-m-amber'
									: 'bg-m-muted'}"
							aria-hidden="true"
						></span>
						<div class="min-w-0 flex-1">
							<div class="text-[15px] leading-[20px] font-medium text-m-text">
								{item.title}
							</div>
							<p class="mt-0.5 text-[13px] leading-[18px] font-normal text-m-body">{item.summary}</p>
							<time class="mt-1 block font-num tnum text-[12px] leading-[17px] font-normal text-m-muted">
								{LEVEL_LABELS[item.level]} · {item.timeLabel}
							</time>
						</div>
					</div>
				{/each}
			{/if}
		</Card>

		<p class="shrink-0 px-8 text-[12px] leading-[17px] font-normal text-m-muted">
			可点击右上角复制本次会话日志，或长按日志条目手动复制。
		</p>
	</div>
</div>
