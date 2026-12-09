<script lang="ts">
	import { ArrowDown, ArrowUp, Check } from '@lucide/svelte';
	import { RadioGroup } from 'bits-ui';
	import { Card } from '$lib/components/ui/card';
	import { Switch } from '$lib/components/ui/switch';
	import {
		isMobileThemePref,
		mobileTheme,
		type ResolvedMobileTheme,
	} from '$lib/features/mobile-v2/theme.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import RegionBadge from '../shared/RegionBadge.svelte';

	interface ThemeTileSpec {
		id: ResolvedMobileTheme;
		label: string;
		span: 'col-span-2' | 'col-span-3';
		ground: string;
		card: string;
		cardBorder: string;
		textBar: string;
		mutedBar: string;
		accentPill: string;
		dot: string;
		pastelSwatches?: readonly string[];
	}

	const THEME_TILES: readonly ThemeTileSpec[] = [
		{
			id: 'light',
			label: '浅色',
			span: 'col-span-3',
			ground: '#F2F2F7',
			card: '#FFFFFF',
			cardBorder: 'rgba(0, 0, 0, 0.06)',
			textBar: '#000000',
			mutedBar: '#8E8E93',
			accentPill: '#007AFF',
			dot: '#34C759',
		},
		{
			id: 'dark',
			label: '深色',
			span: 'col-span-3',
			ground: '#0A0A0C',
			card: '#151518',
			cardBorder: 'rgba(255, 255, 255, 0.08)',
			textBar: '#F4F4F6',
			mutedBar: '#8C8C94',
			accentPill: '#1A6AE0',
			dot: '#32D35E',
		},
		{
			id: 'orange',
			label: '暖橙',
			span: 'col-span-2',
			ground: '#F3EFEA',
			card: '#FFFFFF',
			cardBorder: 'rgba(64, 40, 16, 0.08)',
			textBar: '#1F1A16',
			mutedBar: '#6E655C',
			accentPill: '#BF3F0A',
			dot: '#F2561D',
		},
		{
			id: 'pink',
			label: '樱粉',
			span: 'col-span-2',
			ground: '#FBF1F4',
			card: '#FFFFFF',
			cardBorder: 'rgba(90, 24, 48, 0.08)',
			textBar: '#2A0F19',
			mutedBar: '#7A5662',
			accentPill: '#B0245A',
			dot: '#E9547F',
		},
		{
			id: 'lavender',
			label: '雾紫',
			span: 'col-span-2',
			ground: '#F1EEF9',
			card: '#FFFFFF',
			cardBorder: 'rgba(46, 32, 110, 0.08)',
			textBar: '#1E1A2E',
			mutedBar: '#655F7C',
			accentPill: '#5242B8',
			dot: '#E39A63',
		},
		{
			id: 'mint',
			label: '青绿',
			span: 'col-span-3',
			ground: 'linear-gradient(128deg, #ACE5D2 0%, #D8F1E7 54%, #F4DEC9 100%)',
			card: 'rgba(255, 255, 255, 0.84)',
			cardBorder: 'rgba(21, 94, 73, 0.10)',
			textBar: '#102A23',
			mutedBar: '#4B695F',
			accentPill: '#158263',
			dot: '#1FA07B',
		},
		{
			id: 'peach',
			label: '桃紫',
			span: 'col-span-3',
			ground: 'linear-gradient(125deg, #FAE1DA 0%, #FBF5FA 50%, #DFD8F7 100%)',
			card: 'rgba(255, 255, 255, 0.90)',
			cardBorder: 'rgba(92, 68, 138, 0.09)',
			textBar: '#211B30',
			mutedBar: '#60577A',
			accentPill: '#0EA7F7',
			dot: '#8E7CF0',
			pastelSwatches: ['#BFE7FF', '#DDD3FF', '#C2F2DC', '#FBD0E8', '#FBEAA6'],
		},
	];

	let previewSwitchOn = $state(true);

	const isSystem = $derived(mobileTheme.pref === 'system');
	const systemSubtitle = $derived(
		isSystem
			? `随 Android 深色模式在浅色与深色间切换 · 当前${mobileTheme.resolved === 'dark' ? '深色' : '浅色'}`
			: '开启后随系统深浅色在浅色与深色间自动切换',
	);

	function handleSystemToggle(enabled: boolean) {
		if (enabled) {
			mobileTheme.setPref('system');
		} else {
			mobileTheme.setPref(mobileTheme.resolved);
		}
	}

	function handleSelectTile(value: string) {
		if (isMobileThemePref(value) && value !== 'system') {
			mobileTheme.setPref(value);
		}
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="主题设置" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(32px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<!-- Card 1: 跟随系统 Switch -->
		<Card variant="mobile" class="mx-4 mt-1 mb-0">
			<div class="flex min-h-[56px] items-center gap-3 px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
						跟随系统
					</div>
					<div class="mt-0.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						{systemSubtitle}
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="跟随系统"
					checked={isSystem}
					onCheckedChange={handleSystemToggle}
				/>
			</div>
		</Card>

		<!-- Section label + Card 2: 2+3+2 7-Theme Visual Preview Grid -->
		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			选择主题
		</div>
		<Card variant="mobile" class="mx-4 p-3.5">
			<RadioGroup.Root
				aria-label="选择主题"
				value={mobileTheme.resolved}
				onValueChange={handleSelectTile}
				class="grid grid-cols-6 gap-3"
			>
				{#each THEME_TILES as opt (opt.id)}
					{@const isActive = mobileTheme.resolved === opt.id}
					{@const isColorTheme = opt.id !== 'light' && opt.id !== 'dark'}
					{@const dimmedForSystem = isSystem && isColorTheme}
					<RadioGroup.Item
						value={opt.id}
						aria-label={opt.label}
						onclick={() => handleSelectTile(opt.id)}
						class="group flex flex-col items-center gap-2 rounded-[12px] transition-[opacity,transform,background-color] duration-150 outline-none active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {opt.span} {dimmedForSystem ? 'opacity-60' : 'opacity-100'}"
					>
						{#snippet children({ checked })}
							{@const selected = checked || isActive}
							<span
								class="relative flex h-[96px] w-full flex-col justify-between overflow-hidden rounded-[12px] p-2.5 text-left transition-shadow duration-150 {selected
									? 'ring-2 ring-m-blue'
									: 'ring-1 ring-m-edge'}"
								style="background: {opt.ground};"
								aria-hidden="true"
							>
								<!-- Mini status bar -->
								<span class="flex items-center justify-between">
									<span
										class="h-[4px] w-1/3 rounded-full opacity-55"
										style="background: {opt.mutedBar};"
									></span>
									{#if selected}
										<span class="grid size-[18px] place-items-center rounded-full bg-m-accent-solid text-white shadow-xs">
											<Check size={12} strokeWidth={2} />
										</span>
									{/if}
								</span>

								<!-- Mini elevated card with 2 text lines -->
								<span
									class="block rounded-[8px] px-2 {opt.pastelSwatches ? 'py-1.5' : 'py-2'}"
									style="background: {opt.card}; box-shadow: 0 0 0 1px {opt.cardBorder};"
								>
									<span
										class="block h-[5px] w-3/5 rounded-full opacity-85"
										style="background: {opt.textBar};"
									></span>
									<span
										class="{opt.pastelSwatches ? 'mt-1' : 'mt-1.5'} block h-[4px] w-4/5 rounded-full opacity-55"
										style="background: {opt.mutedBar};"
									></span>
									{#if opt.pastelSwatches}
										<span class="mt-1.5 flex items-center gap-1">
											{#each opt.pastelSwatches as swatch, swatchIndex (swatchIndex)}
												<span
													class="h-[5px] flex-1 rounded-full"
													style="background: {swatch};"
												></span>
											{/each}
										</span>
									{/if}
								</span>

								<!-- Bottom accent pill (left) + vivid dot (right) -->
								<span class="flex items-center justify-between">
									<span
										class="h-[7px] w-1/2 rounded-full"
										style="background: {opt.accentPill};"
									></span>
									<span
										class="size-[9px] rounded-full"
										style="background: {opt.dot};"
									></span>
								</span>
							</span>

							<span
								class="text-[15px] leading-[20px] font-normal tracking-normal transition-colors {selected
									? 'text-m-text'
									: 'text-m-body'}"
							>
								{opt.label}
							</span>
						{/snippet}
					</RadioGroup.Item>
				{/each}
			</RadioGroup.Root>
		</Card>

		<!-- Live preview card -->
		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			当前效果预览
		</div>
		<Card variant="mobile" class="m-divider-list mx-4">
			<div class="m-divider-row m-divider-inset-badge flex min-h-[60px] items-center gap-2.5 px-4 py-3">
				<RegionBadge name="香港 IEPL 01" size="sm" />
				<div class="min-w-0 flex-1">
					<div class="flex items-center gap-1.5">
						<span class="truncate text-[15px] leading-[20px] font-medium text-m-text">香港 IEPL 01</span>
						<span class="inline-flex h-[18px] flex-none items-center rounded-[var(--m-r-tag)] bg-m-blue-soft px-1.5 text-[11px] leading-none font-medium text-m-blue-text">
							当前使用
						</span>
					</div>
					<div class="mt-0.5 truncate text-[12px] leading-[16px] font-normal text-m-muted">
						VLESS · Reality · TLS
					</div>
				</div>
				<div class="flex flex-none items-baseline gap-0.5">
					<span class="font-num tnum text-[17px] leading-none font-medium text-m-green-text">38</span>
					<span class="text-[11px] leading-none font-normal text-m-muted">ms</span>
				</div>
			</div>

			<div class="m-divider-row m-divider-inset-text flex min-h-[54px] items-center gap-3 px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[15px] leading-[20px] font-normal text-m-text">智能规则分流</div>
					<div class="mt-0.5 truncate text-[12px] leading-[16px] font-normal text-m-muted">
						自动选择低延迟线路并保持直连加速
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="智能规则分流预览开关"
					bind:checked={previewSwitchOn}
				/>
			</div>

			<div class="m-divider-row m-divider-inset-text flex items-center justify-between gap-3 px-4 py-3">
				<span class="inline-flex h-[28px] items-center gap-1.5 rounded-full bg-m-accent-solid px-3 text-[12px] leading-none font-medium text-white">
					<span class="size-1.5 rounded-full bg-white/90" aria-hidden="true"></span>
					{previewSwitchOn ? '已连接 · 规则模式' : '未连接 · 待机状态'}
				</span>
				<div class="flex items-center gap-3 font-num tnum text-[12px] leading-[16px]">
					<span class="inline-flex items-center gap-0.5 text-m-body">
						<ArrowDown size={13} strokeWidth={2} class="text-m-accent-vivid" aria-hidden="true" />
						4.8 MB/s
					</span>
					<span class="inline-flex items-center gap-0.5 text-m-body">
						<ArrowUp size={13} strokeWidth={2} class="text-m-green" aria-hidden="true" />
						1.2 MB/s
					</span>
				</div>
			</div>
		</Card>
	</div>
</div>
