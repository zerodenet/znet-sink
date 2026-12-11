<script lang="ts">
	import { onMount } from 'svelte';
	import {
		AlertCircle,
		CheckCircle2,
		LoaderCircle,
		RefreshCw,
		Search,
		ShieldCheck,
		X,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import * as Select from '$lib/components/ui/select';
	import { Switch } from '$lib/components/ui/switch';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import {
		APP_BYPASS_MODE_OPTIONS,
		formatAppBypassModeDescription,
		formatAppBypassModeLabel,
		isAppBypassMode,
		pickAppFallbackVisual,
	} from '$lib/services/mobile-app-bypass';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const SELECT_TRIGGER_CLASS =
		'flex h-11 w-auto min-w-0 max-w-[66%] items-center justify-end gap-1.5 rounded-[var(--m-r-field)] border-0 bg-transparent px-1 text-right text-[15px] leading-[20px] font-medium text-m-blue-text shadow-none focus-visible:ring-0 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue [&_svg]:size-4 [&_svg]:stroke-[2] [&_svg]:text-m-blue-text';
	const SELECT_CONTENT_CLASS =
		'rounded-[16px] border border-m-line bg-m-card p-1 text-m-text shadow-lg';
	const SELECT_ITEM_CLASS =
		'min-h-[44px] rounded-[10px] py-2 pr-9 pl-3 text-[15px] leading-[20px] text-m-text data-highlighted:bg-m-fill data-highlighted:text-m-text [&_svg]:text-m-blue-text';

	let searchQuery = $state('');
	let showSystemApps = $state(false);
	let brokenIcons = $state<Record<string, boolean>>({});

	const mode = $derived(mobileApp.appBypassMode);
	const selectedSet = $derived(mobileApp.selectedBypassPackageSet);
	const isAppListMode = $derived(mode === 'blacklist' || mode === 'whitelist');
	const isLoadingApps = $derived(mobileApp.installedAppsState === 'loading');

	const visibleApps = $derived.by(() => {
		if (!isAppListMode) return [];
		const q = searchQuery.trim().toLowerCase();
		return mobileApp.installedApps.filter((app) => {
			const isSelected = selectedSet.has(app.packageName);
			if (!showSystemApps && app.isSystem && !isSelected) return false;
			if (!q) return true;
			return (
				app.label.toLowerCase().includes(q) ||
				app.packageName.toLowerCase().includes(q)
			);
		});
	});

	const systemAppsCount = $derived(
		mobileApp.installedApps.filter((app) => app.isSystem).length,
	);

	function markIconBroken(packageName: string) {
		if (!brokenIcons[packageName]) {
			brokenIcons = { ...brokenIcons, [packageName]: true };
		}
	}

	$effect(() => {
		if (
			isAppListMode &&
			mobileApp.installedAppsState === 'idle'
		) {
			void mobileApp.loadInstalledApps(false);
		}
	});

	onMount(() => {
		void mobileApp.refreshAppBypassConfig();
		if (mobileApp.appBypassMode !== 'all') {
			void mobileApp.loadInstalledApps(false);
		}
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
	<MobileSubHeader title="分应用代理" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<!-- Mode dropdown card (aligned with StaticExitProxyView Select style) -->
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3 flex-none">
			<div class="m-divider-row px-4 pt-1.5 pb-3">
				<div class="flex min-h-[44px] items-center justify-between gap-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">
						代理模式
					</span>
					<Select.Root
						type="single"
						value={mode}
						onValueChange={(v) => {
							if (isAppBypassMode(v)) {
								void mobileApp.setAppBypassMode(v);
							}
						}}
					>
						<Select.Trigger aria-label="代理模式" class={SELECT_TRIGGER_CLASS}>
							<span class="truncate">{formatAppBypassModeLabel(mode)}</span>
						</Select.Trigger>
						<Select.Content align="end" class={SELECT_CONTENT_CLASS}>
							{#each APP_BYPASS_MODE_OPTIONS as option (option.value)}
								<Select.Item
									value={option.value}
									label={option.label}
									class={SELECT_ITEM_CLASS}
								>
									{#snippet children({ selected })}
										<span class={selected ? 'font-medium text-m-blue-text' : 'text-m-text'}>
											{option.label}
										</span>
									{/snippet}
								</Select.Item>
							{/each}
						</Select.Content>
					</Select.Root>
				</div>
				<p class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
					{formatAppBypassModeDescription(mode)}
				</p>
			</div>
		</Card>

		<!-- Whitelist empty guard banner -->
		{#if mobileApp.appBypassRequiresSelection}
			<div
				role="status"
				class="mx-4 mb-3 flex flex-none items-start gap-2 rounded-[var(--m-r-inner)] bg-m-red-soft px-4 py-2.5 text-[12px] leading-[17px] font-normal text-m-red-text"
			>
				<AlertCircle size={16} strokeWidth={2} class="mt-0.5 flex-none" aria-hidden="true" />
				<span>「经过代理」模式请至少选择 1 个应用，选择后才能在 TUN 中生效。</span>
			</div>
		{:else if mobileApp.appBypassHasUnappliedChanges}
			<!-- Live TUN reapply action bar -->
			<div
				class="mx-4 mb-3 flex flex-none items-center justify-between gap-3 rounded-[var(--m-r-inner)] bg-m-blue-soft px-4 py-2.5"
			>
				<div class="flex min-w-0 items-center gap-2 text-[13px] leading-[18px] font-medium text-m-blue-text">
					<CheckCircle2 size={16} strokeWidth={2} class="flex-none" aria-hidden="true" />
					<span class="truncate">分应用规则已保存，点击立即生效</span>
				</div>
				<button
					data-slot="surface-button"
					type="button"
					disabled={mobileApp.appBypassApplying}
					onclick={() => void mobileApp.applyAppBypassRules()}
					class="inline-flex min-h-[34px] flex-none items-center gap-1.5 rounded-[10px] bg-m-blue px-3 text-[13px] leading-[18px] font-medium text-white transition-opacity duration-150 active:opacity-75 disabled:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					{#if mobileApp.appBypassApplying}
						<LoaderCircle size={14} strokeWidth={2} class="animate-spin" aria-hidden="true" />
						<span>应用中</span>
					{:else}
						<span>立即应用</span>
					{/if}
				</button>
			</div>
		{/if}

		{#if mode === 'all'}
			<!-- Clean, focused summary card for "全部" mode -->
			<Card variant="mobile" class="mx-4 mb-0 flex-none px-5 py-6">
				<div class="flex items-start gap-3.5">
					<span
						class="grid size-10 flex-none place-items-center rounded-[12px] bg-m-blue-soft text-m-blue-text"
						aria-hidden="true"
					>
						<ShieldCheck size={20} strokeWidth={1.85} />
					</span>
					<div class="min-w-0 flex-1">
						<div class="text-[16px] leading-[22px] font-medium text-m-text">
							全部应用走代理
						</div>
						<p class="mt-1 text-[13px] leading-[19px] font-normal text-m-sub">
							当前未设置分应用排除或白名单。开启 TUN 后，设备上的所有应用流量都将统一经过代理；如需指定部分应用直连或仅代理特定应用，可在上方切换「直连」或「经过代理」。
						</p>
					</div>
				</div>
			</Card>
		{:else}
			<!-- Search input -->
			<div class="relative mx-4 mb-2.5 flex-none">
				<Search
					size={16}
					strokeWidth={2}
					class="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-m-muted"
					aria-hidden="true"
				/>
				<Input
					type="search"
					bind:value={searchQuery}
					placeholder="搜索应用名称或包名"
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

			<!-- Lightweight filter & selection summary strip -->
			<div class="mx-4 mb-2.5 flex flex-none flex-wrap items-center justify-between gap-2 px-1">
				<div class="flex items-center gap-2.5">
					<span class="font-num tnum text-[13px] leading-[18px] font-medium text-m-sub">
						已选 {mobileApp.selectedBypassCount} 个
					</span>
					{#if mobileApp.selectedBypassCount > 0}
						<button
							data-slot="surface-button"
							type="button"
							onclick={() => void mobileApp.clearSelectedBypassPackages()}
							class="inline-flex min-h-[28px] items-center rounded-[8px] px-2 text-[12px] leading-[16px] font-medium text-m-red-text transition-opacity duration-150 active:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							清空已选
						</button>
					{/if}
				</div>

				<div class="flex items-center gap-1.5">
					<button
						data-slot="surface-button"
						type="button"
						aria-pressed={showSystemApps}
						onclick={() => (showSystemApps = !showSystemApps)}
						class="inline-flex min-h-[30px] items-center gap-1 rounded-[10px] px-2.5 text-[12px] leading-[16px] font-medium transition-colors duration-150 active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {showSystemApps
							? 'bg-m-blue-soft text-m-blue-text'
							: 'bg-m-fill text-m-sub'}"
					>
						<span>显示系统应用</span>
						{#if systemAppsCount > 0}
							<span class="font-num tnum opacity-75">({systemAppsCount})</span>
						{/if}
					</button>

					<button
						data-slot="surface-button"
						type="button"
						aria-label="刷新应用列表"
						disabled={isLoadingApps}
						onclick={() => {
							brokenIcons = {};
							void mobileApp.loadInstalledApps(true);
						}}
						class="grid size-[30px] flex-none place-items-center rounded-[10px] bg-m-fill text-m-sub transition-opacity duration-150 active:opacity-60 disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						<RefreshCw
							size={14}
							strokeWidth={2}
							class={isLoadingApps ? 'animate-spin' : ''}
							aria-hidden="true"
						/>
					</button>
				</div>
			</div>

			<!-- Installed apps list card -->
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
						{:else if !showSystemApps && systemAppsCount > 0}
							暂无可显示的第三方应用，可开启「显示系统应用」查看全部
						{:else}
							暂未检测到已安装应用
						{/if}
					</div>
				{:else}
					{#each visibleApps as app (app.packageName)}
						{@const isSelected = selectedSet.has(app.packageName)}
						{@const fallback = pickAppFallbackVisual(app.label, app.packageName)}
						<div
							class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5 {isSelected
								? 'bg-m-blue-soft/35'
								: ''}"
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

							<Switch
								size="ios"
								aria-label={`${app.label}（${mode === 'blacklist' ? '直连绕过' : '经过代理'}）`}
								checked={isSelected}
								onCheckedChange={() => void mobileApp.toggleBypassPackage(app.packageName)}
							/>
						</div>
					{/each}
				{/if}
			</Card>
		{/if}
	</div>
</div>
