<script lang="ts">
	import { Info, Search, X } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import * as SegmentedControl from '$lib/components/AppSegmentedControl';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	let searchQuery = $state('');

	const hasApps = $derived(mobileApp.bypassApps.length > 0);
	const filteredApps = $derived.by(() => {
		if (!hasApps) return [];
		const q = searchQuery.trim().toLowerCase();
		if (!q) return mobileApp.bypassApps;
		return mobileApp.bypassApps.filter(
			(app) => app.name.toLowerCase().includes(q) || app.packageName.toLowerCase().includes(q),
		);
	});
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="分应用代理" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<div class="mx-4 mb-2">
			<SegmentedControl.Root
				variant="mobile"
				value={mobileApp.appBypassMode}
				onValueChange={(v) => mobileApp.setAppBypassMode(v as 'whitelist' | 'blacklist')}
				aria-label="分应用代理模式"
			>
				<SegmentedControl.Item size="mobile" value="blacklist">黑名单</SegmentedControl.Item>
				<SegmentedControl.Item size="mobile" value="whitelist">白名单</SegmentedControl.Item>
			</SegmentedControl.Root>
		</div>

		<p class="shrink-0 px-8 pb-3 text-[12px] leading-[17px] font-normal text-m-muted">
			{mobileApp.appBypassMode === 'blacklist'
				? '以下选中的应用直连，其余全部走代理。'
				: '仅以下选中的应用走代理，其余直连。'}
		</p>

		<!-- Unified notice banner (T-07, T-15) -->
		<div class="mx-4 mb-3 flex flex-none items-center gap-2 rounded-[var(--m-r-inner)] bg-m-note-bg px-4 py-2.5 text-[12px] leading-[17px] font-normal text-m-note-fg">
			<Info size={16} strokeWidth={2} class="flex-none" aria-hidden="true" />
			<span>该功能暂未开放，当前选项仅保存在本机。</span>
		</div>

		{#if hasApps}
			<div class="relative mx-4 mb-3">
				<Search
					size={16}
					strokeWidth={2}
					class="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-m-muted"
					aria-hidden="true"
				/>
				<Input
					type="search"
					bind:value={searchQuery}
					placeholder="搜索应用"
					aria-label="搜索应用"
					class="rounded-[var(--m-r-inner)] border-0 bg-m-seg pl-9 text-[16px] leading-[22px] text-m-text shadow-none placeholder:text-m-placeholder {searchQuery.length > 0
						? 'pr-11'
						: 'pr-3'}"
				/>
				{#if searchQuery.length > 0}
					<button
						data-slot="surface-button"
						type="button"
						aria-label="清除搜索"
						class="absolute top-1/2 right-0 inline-flex min-h-[44px] min-w-[44px] -translate-y-1/2 items-center justify-center rounded-full text-m-muted transition-opacity duration-150 active:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						onclick={() => (searchQuery = '')}
					>
						<X size={16} strokeWidth={2} aria-hidden="true" />
					</button>
				{/if}
			</div>
		{/if}

		<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 mb-0">
			{#if !hasApps}
				<div class="px-5 py-8 text-center">
					<div class="text-[16px] leading-[22px] font-medium text-m-text">
						暂未获取到手机应用列表
					</div>
					<p class="mt-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
						分应用代理暂未开放，后续版本将支持按应用选择走代理或直连。
					</p>
				</div>
			{:else if filteredApps.length === 0}
				<div class="px-4 py-8 text-center text-[14px] leading-[20px] font-normal text-m-muted">
					未找到匹配的应用
				</div>
			{:else}
				{#each filteredApps as app (app.id)}
					<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5">
						<div
							class="grid size-9 flex-none place-items-center rounded-[9px] text-[14px] font-semibold text-white"
							style:background-color={app.color}
							aria-hidden="true"
						>
							{app.glyph}
						</div>
						<div class="min-w-0 flex-1">
							<div class="truncate text-[16px] leading-[22px] font-normal text-m-text">
								{app.name}
							</div>
							<div class="truncate font-num tnum text-[13px] leading-[18px] font-normal text-m-sub">
								{app.packageName}
							</div>
						</div>
						<Switch
							size="ios"
							aria-label={`${app.name}（${mobileApp.appBypassMode === 'blacklist' ? '直连绕过' : '走代理'}）`}
							checked={app.excluded}
							onCheckedChange={() => mobileApp.toggleBypassApp(app.id)}
						/>
					</div>
				{/each}
			{/if}
		</Card>
	</div>
</div>
