<script lang="ts">
	import { onMount } from 'svelte';
	import {
		Check,
		LoaderCircle,
		RefreshCw,
		Search,
		ShieldCheck,
		X,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Choice } from '$lib/components/ui/choice';
	import { Input } from '$lib/components/ui/input';
	import * as Select from '$lib/components/ui/select';
	import * as SegmentedControl from '$lib/components/AppSegmentedControl';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import {
		APP_BYPASS_MODE_OPTIONS,
		isAppBypassChoice,
		pickAppFallbackVisual,
	} from '$lib/services/mobile-app-bypass';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	let searchQuery = $state('');
	let filter = $state('user');
	let brokenIcons = $state<Record<string, boolean>>({});

	const mode = $derived(mobileApp.appBypassChoice);
	const selectedSet = $derived(mobileApp.selectedBypassPackageSet);
	const filters = [
		{ value: 'user', label: '用户应用' },
		{ value: 'all', label: '全部应用' },
		{ value: 'selected', label: '仅看已选' },
	];
	const isLoadingApps = $derived(mobileApp.installedAppsState === 'loading');

	const visibleApps = $derived.by(() => {
		const q = searchQuery.trim().toLowerCase();
		return mobileApp.installedApps.filter((app) => {
			if (filter === 'selected' && !selectedSet.has(app.packageName)) return false;
			if (filter === 'user' && app.isSystem && !selectedSet.has(app.packageName)) return false;
			if (!q) return true;
			return (
				app.label.toLowerCase().includes(q) ||
				app.packageName.toLowerCase().includes(q)
			);
		});
	});

	function markIconBroken(packageName: string) {
		if (!brokenIcons[packageName]) {
			brokenIcons = { ...brokenIcons, [packageName]: true };
		}
	}

	onMount(() => {
		void mobileApp.refreshAppBypassConfig();
		if (!isLoadingApps) void mobileApp.loadInstalledApps(false);
		return () => {
			if (
				mobileApp.appBypassHasUnappliedChanges &&
				!mobileApp.appBypassRequiresSelection &&
				!mobileApp.appBypassApplying
			) {
				void mobileApp.applyAppBypassRules({ silentIfPendingTun: true });
			}
		};
	});
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="分应用代理">
		{#snippet right()}
			<button
				data-slot="surface-button"
				type="button"
				aria-label="刷新应用列表"
				disabled={isLoadingApps}
				onclick={() => {
					brokenIcons = {};
					void mobileApp.loadInstalledApps(true);
				}}
				class="grid size-11 place-items-center rounded-full text-m-blue-text active:opacity-60 disabled:opacity-50 focus-visible:outline-m-blue"
			>
				<RefreshCw size={19} class={isLoadingApps ? 'motion-safe:animate-spin' : ''} aria-hidden="true" />
			</button>
		{/snippet}
	</MobileSubHeader>

	<div class="mx-4 mt-2 flex-none [@media(max-height:650px)]:mt-0">
		<SegmentedControl.Root
			variant="mobile"
			aria-label="代理模式"
			value={mode}
			onValueChange={(next) => {
				if (isAppBypassChoice(next)) void mobileApp.setAppBypassChoice(next);
			}}
		>
			{#each APP_BYPASS_MODE_OPTIONS as option (option.value)}
				<SegmentedControl.Item value={option.value} size="mobile">{option.label}</SegmentedControl.Item>
			{/each}
		</SegmentedControl.Root>
		<p class="mt-2 px-1 text-[13px] leading-[18px] text-m-sub [@media(max-height:480px)]:hidden">
			{mode === 'proxy' && !mobileApp.selectedBypassCount
				? '勾选后，仅所选应用按当前策略分流。'
				: APP_BYPASS_MODE_OPTIONS.find((option) => option.value === mode)?.description}
		</p>
	</div>

	<div class="mx-4 my-3 flex flex-none items-center gap-2 [@media(max-height:650px)]:my-2">
		<div class="relative min-w-0 flex-1">
			<Search
				size={16}
				strokeWidth={2}
				class="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-m-muted"
				aria-hidden="true"
			/>
			<Input
				type="search"
				inputmode="search"
				bind:value={searchQuery}
				placeholder="应用名或包名"
				aria-label="搜索应用"
				class="h-11 w-full [&::-webkit-search-cancel-button]:hidden rounded-[var(--m-r-inner)] border-0 bg-m-card pl-9 text-[16px] leading-[22px] text-m-text shadow-none placeholder:text-m-placeholder {searchQuery.length > 0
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

		<Select.Root type="single" bind:value={filter}>
			<Select.Trigger
				aria-label="筛选应用"
				class="h-11 flex-none gap-1 rounded-[var(--m-r-inner)] border-0 bg-m-card text-[14px] text-m-blue-text shadow-none [&_svg]:text-m-blue-text"
			>
				{filters.find((item) => item.value === filter)?.label}
			</Select.Trigger>
			<Select.Content variant="mobile" align="end">
				{#each filters as item (item.value)}
					<Select.Item value={item.value} label={item.label} variant="mobile" />
				{/each}
			</Select.Content>
		</Select.Root>
	</div>

	<div class="min-h-0 flex-1 overflow-y-auto pb-3 [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
		<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 mb-0 flex-none">
			{#if isLoadingApps && mobileApp.installedApps.length === 0}
				<div class="flex flex-col items-center justify-center gap-2.5 px-5 py-10 text-center">
					<LoaderCircle
						size={22}
						strokeWidth={2}
						class="animate-spin text-m-blue-text"
						aria-hidden="true"
					/>
					<div class="text-[14px] leading-[20px] font-normal text-m-sub">
						正在读取已安装应用…
					</div>
				</div>
			{:else if mobileApp.installedAppsState === 'error'}
				<div class="px-5 py-8 text-center">
					<div class="text-[15px] leading-[21px] font-medium text-m-text">
						读取应用列表失败
					</div>
					<p class="mt-1 text-[13px] leading-[18px] font-normal text-m-muted">
						{mobileApp.installedAppsError || '请检查系统状态后重试'}
					</p>
					<button
						data-slot="surface-button"
						type="button"
						onclick={() => void mobileApp.loadInstalledApps(true)}
						class="mt-3.5 inline-flex min-h-[36px] items-center rounded-[10px] bg-m-blue-soft px-4 text-[14px] leading-[20px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						重新加载
					</button>
				</div>
			{:else if mobileApp.installedAppsState === 'unsupported'}
				<div class="px-5 py-8 text-center">
					<div class="text-[15px] leading-[21px] font-medium text-m-text">
						当前环境不支持读取手机应用
					</div>
					<p class="mt-1 text-[13px] leading-[18px] font-normal text-m-muted">
						{mobileApp.installedAppsError || '请在 Android 设备上使用分应用代理功能。'}
					</p>
				</div>
			{:else if visibleApps.length === 0}
				<div class="px-4 py-8 text-center text-[14px] leading-[20px] font-normal text-m-muted">
					{#if searchQuery.trim().length > 0}
						未找到匹配的应用
					{:else if filter === 'selected'}
						暂无已选应用
					{:else if filter === 'user' && mobileApp.installedApps.length}
						切换至「全部应用」查看系统应用
					{:else}
						暂未检测到已安装应用
					{/if}
				</div>
			{:else}
				{#each visibleApps as app (app.packageName)}
					{@const isSelected = selectedSet.has(app.packageName)}
					{@const fallback = pickAppFallbackVisual(app.label, app.packageName)}
					<div
						class="m-divider-row relative flex min-h-16 items-center gap-3 px-4 py-2.5 [@media(max-height:650px)]:min-h-[58px] [@media(max-height:650px)]:py-2 motion-safe:transition-colors {isSelected ? 'bg-m-blue-soft/50' : ''}"
					>
						{#if app.iconDataUrl && !brokenIcons[app.packageName]}
							<img
								src={app.iconDataUrl}
								alt=""
								width="36"
								height="36"
								loading="lazy"
								decoding="async"
								onerror={() => markIconBroken(app.packageName)}
								class="size-9 flex-none rounded-[9px] bg-m-fill object-cover"
							/>
						{:else}
							<div
								class="grid size-9 flex-none place-items-center rounded-[9px] text-[14px] font-semibold text-white"
								style:background-color={fallback.color}
								aria-hidden="true"
							>
								{fallback.glyph}
							</div>
						{/if}

						<div class="min-w-0 flex-1">
							<div class="flex items-center gap-1.5">
								<span class="truncate text-[16px] leading-[22px] font-normal text-m-text">
									{app.label}
								</span>
								{#if app.isSystem}
									<span
										class="inline-flex h-[17px] flex-none items-center rounded-[5px] bg-m-fill px-1.5 text-[10px] leading-[14px] font-medium text-m-muted"
									>
										系统
									</span>
								{/if}
							</div>
							<div class="truncate font-num tnum text-[13px] leading-[18px] font-normal text-m-sub">
								{app.packageName}
							</div>
						</div>

						<Choice
							type="checkbox"
							aria-label={`${app.label}（${mode === 'direct' ? '直连绕过' : '经过代理'}）`}
							checked={isSelected}
							onchange={() => void mobileApp.toggleBypassPackage(app.packageName)}
							class="peer absolute inset-0 z-10 size-full cursor-pointer opacity-0"
						/>
						<span
							aria-hidden="true"
							class="grid size-[22px] flex-none place-items-center rounded-full border-[1.5px] border-m-muted/60 text-white motion-safe:transition motion-reduce:transition-none peer-checked:border-m-blue peer-checked:bg-m-blue motion-safe:peer-active:scale-90 peer-focus-visible:outline-2 peer-focus-visible:outline-offset-2 peer-focus-visible:outline-m-blue"
						>
							{#if isSelected}<Check size={15} strokeWidth={3} />{/if}
						</span>
					</div>
				{/each}
			{/if}
		</Card>
	</div>

	<div class="flex flex-none items-center gap-2 border-t border-m-line bg-m-card px-4 pt-2 pb-[max(8px,env(safe-area-inset-bottom,0px))]">
		<div class="flex min-h-11 min-w-0 flex-1 items-center gap-2 text-[14px] font-medium text-m-text" role="status">
			{#if mobileApp.appBypassRequiresSelection}
				<span class="text-m-amber-text">应用名单无效</span>
				<button type="button" data-slot="surface-button" class="min-h-11 text-m-blue-text"
					onclick={() => void mobileApp.clearSelectedBypassPackages()}>恢复默认</button>
			{:else if !mobileApp.selectedBypassCount}
				<ShieldCheck size={18} aria-hidden="true" class="flex-none text-m-blue-text" />
				<span>遵循当前分流策略</span>
			{:else}
				<span class="tnum">{mobileApp.selectedBypassCount} 个应用{mode === 'direct' ? '直连' : '按策略分流'}</span>
				<button
					type="button"
					data-slot="surface-button"
					aria-label="清空已选"
					class="min-h-11 min-w-11 flex-none text-m-sub active:opacity-60 focus-visible:outline-m-blue"
					onclick={() => void mobileApp.clearSelectedBypassPackages()}
				>清空</button>
			{/if}
		</div>
		{#if mobileApp.appBypassHasUnappliedChanges && !mobileApp.appBypassRequiresSelection}
			<button
				type="button"
				data-slot="surface-button"
				disabled={mobileApp.appBypassApplying}
				onclick={() => void mobileApp.applyAppBypassRules()}
				class="min-h-11 flex-none rounded-[14px] bg-m-blue px-4 text-[15px] font-medium text-white active:opacity-75 disabled:opacity-60 focus-visible:outline-m-blue"
			>
				{mobileApp.appBypassApplying ? '应用中' : '立即应用'}
			</button>
		{:else if !mobileApp.tunEnabled && mobileApp.selectedBypassCount > 0}
			<span class="text-[13px] text-m-sub">连接 VPN 后生效</span>
		{/if}
	</div>
</div>
