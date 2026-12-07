<script lang="ts">
	import {
		Activity,
		BatteryCharging,
		ChartColumn,
		ChevronRight,
		Compass,
		Download,
		FileText,
		Flag,
		Gauge,
		Globe,
		Info,
		LayoutGrid,
		Palette,
		Plug,
		Power,
		Radar,
		ScanSearch,
		ShieldCheck,
		SlidersHorizontal,
		Waypoints,
		Zap,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Switch } from '$lib/components/ui/switch';
	import * as SegmentedControl from '$lib/components/AppSegmentedControl';
	import {
		formatMixedEndpointSummary,
		formatMobileDnsSummary,
		mobileApp,
		type NodeIconStyle,
	} from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { mobileOnboarding } from '$lib/features/mobile-v2/onboarding.svelte';
	import { staticExitDraftStore } from '$lib/features/mobile-v2/static-exit-draft.svelte';
	import { mobileTheme } from '$lib/features/mobile-v2/theme.svelte';
	import { formatMobileBytes } from '$lib/features/mobile-v2/helpers';

	const totalSessionTraffic = $derived(
		formatMobileBytes(mobileApp.sessionDownloadBytes + mobileApp.sessionUploadBytes),
	);
	const dnsSummary = $derived(
		formatMobileDnsSummary(mobileApp.dnsMode, mobileApp.remoteDns, mobileApp.directDns),
	);
	const mixedEndpointLabel = $derived(
		formatMixedEndpointSummary(mobileApp.localProxyHost, mobileApp.mixedPort),
	);
	const sniffingSupported = $derived(Boolean(mobileApp.sniffingSupported ?? false));
	const autoStartSupported = $derived(Boolean(mobileApp.autoStartSupported ?? false));
	const autoStartBackgroundLaunchRestricted = $derived(
		Boolean(mobileApp.autoStartBackgroundLaunchRestricted ?? false),
	);
	const batteryOptimizationSupported = $derived(Boolean(mobileApp.batteryOptimizationSupported ?? false));
	const ignoringBatteryOptimizations = $derived(Boolean(mobileApp.ignoringBatteryOptimizations ?? false));
	const oemAutoStartSettingsSupported = $derived(Boolean(mobileApp.oemAutoStartSettingsSupported ?? false));
	const aboutVersionLabel = $derived.by(() => {
		const formatShortVersion = (raw: string | null | undefined): string | null => {
			const trimmed = raw?.trim();
			if (!trimmed || trimmed === '未知') return null;
			const stripped = trimmed.replace(/^v/i, '').split(/[-+]/)[0]?.trim();
			if (stripped && /^\d/.test(stripped)) return `v${stripped}`;
			return trimmed;
		};
		return (
			formatShortVersion(mobileApp.appVersion) ??
			formatShortVersion(mobileApp.coreVersion) ??
			'内核未接入'
		);
	});
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-6 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
	<header class="shrink-0 px-4 pt-4 pb-2">
		<h1 class="text-[22px] leading-[28px] font-semibold tracking-normal text-m-text">设置</h1>
	</header>

	<!-- 当前会话 -->
	<div class="shrink-0 px-7 pt-2 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
		当前会话
	</div>
	<Card variant="mobile" class="mx-4 mb-0">
		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.selectTab('connections')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#007AFF] text-white" aria-hidden="true">
				<Activity size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">活动连接</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					看看现在有哪些软件在联网
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-muted">
				{mobileApp.activeConnectionCounts.total} 条
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('traffic-stats')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#34C759] text-white" aria-hidden="true">
				<ChartColumn size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">流量统计</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					看看一共用了多少流量
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-muted">
				{totalSessionTraffic}
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>

	<!-- 网络 -->
	<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
		网络
	</div>
	<Card variant="mobile" class="mx-4 mb-0">
		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('tun-detail')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#007AFF] text-white" aria-hidden="true">
				<SlidersHorizontal size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">代理设置</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					设置手机上网怎么走代理
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-muted">
				{mobileApp.tunEnabled ? 'TUN 已开启' : mobileApp.systemProxyEnabled ? '系统代理' : '未开启'}
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('static-exit-proxy')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#AF52DE] text-white" aria-hidden="true">
				<Waypoints size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">静态出口代理</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					为 AI 等场景固定出口
				</span>
			</span>
			<span class="flex-none text-[15px] leading-[20px] font-normal text-m-muted">
				{staticExitDraftStore.summary}
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('mixed-port')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#5856D6] text-white" aria-hidden="true">
				<Plug size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">混合端口</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					给本机或同网设备借用代理
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-body">
				{mixedEndpointLabel}
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('url-test')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#34C759] text-white" aria-hidden="true">
				<Gauge size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">测速设置</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					设置怎么测哪个节点更快
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-muted">
				{mobileApp.urlTestToleranceMs} ms
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('dns')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#32ADE6] text-white" aria-hidden="true">
				<Globe size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">DNS</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					帮手机找网站地址的设置
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-muted">{dnsSummary.modeLabel}</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 last:border-b-0 {!sniffingSupported ? 'opacity-65' : ''}">
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#FF9500] text-white" aria-hidden="true">
				<Radar size={16} strokeWidth={1.75} />
			</span>
			<div class="min-w-0 flex-1">
				<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">嗅探</div>
				<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					{sniffingSupported ? '帮系统认出访问的网站' : '认出访问的网站（暂未开放）'}
				</div>
			</div>
			<Switch
				size="ios"
				aria-label={sniffingSupported ? '嗅探' : '嗅探（待内核支持）'}
				disabled={!sniffingSupported}
				bind:checked={
					() => (sniffingSupported ? mobileApp.sniffEnabled : false),
					(v) => {
						if (sniffingSupported) mobileApp.setSniffEnabled(v);
					}
				}
			/>
		</div>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('app-bypass')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#FF2D55] text-white" aria-hidden="true">
				<LayoutGrid size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">分应用代理</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					选哪些软件走代理、哪些不走
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-muted">
				{mobileApp.excludedBypassCount} 个
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>

	<!-- 工具 -->
	<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
		工具
	</div>
	<Card variant="mobile" class="mx-4 mb-0">
		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('leak-check', { tab: 'dns' })}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#30B0C7] text-white" aria-hidden="true">
				<ShieldCheck size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">DNS 泄漏检测</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					检查域名解析是否绕过代理直连
				</span>
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('leak-check', { tab: 'proxy' })}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#5856D6] text-white" aria-hidden="true">
				<ScanSearch size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">代理泄漏检测</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					对比出口 IP、路由接管与 WebRTC 泄漏
				</span>
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>

	<!-- 系统 -->
	<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
		系统
	</div>
	<Card variant="mobile" class="mx-4 mb-0">
		<div class="flex min-h-[56px] items-center gap-2.5 border-b-[0.5px] border-m-line px-4 py-2.5 last:border-b-0 {!autoStartSupported ? 'opacity-65' : ''}">
			{#if oemAutoStartSettingsSupported}
				<button
					data-slot="surface-button"
					type="button"
					class="flex min-h-[44px] min-w-0 flex-1 items-center gap-3 rounded-[8px] text-left transition-colors duration-150 active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => void mobileApp.openAutoStartSettings()}
				>
					<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#34C759] text-white" aria-hidden="true">
						<Power size={16} strokeWidth={1.75} />
					</span>
					<span class="min-w-0 flex-1">
						<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">开机自启</span>
						<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
							{autoStartBackgroundLaunchRestricted
								? '开机自动打开，点此去系统开'
								: '开机自动打开，点此可管理'}
						</span>
					</span>
					<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
				</button>
				<div class="h-6 w-[0.5px] flex-none bg-m-line" aria-hidden="true"></div>
			{:else}
				<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#34C759] text-white" aria-hidden="true">
					<Power size={16} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">开机自启</div>
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						{!autoStartSupported
							? '仅安卓手机支持开机自动打开'
							: autoStartBackgroundLaunchRestricted
								? '开机自动打开，需去系统里开'
								: '手机重启后自动打开软件'}
					</div>
				</div>
			{/if}
			<Switch
				size="ios"
				aria-label={!autoStartSupported
					? '开机自启（仅 Android 设备支持）'
					: autoStartBackgroundLaunchRestricted
						? '开机自启（Android 10+ 限制后台自启）'
						: '开机自启'}
				disabled={!autoStartSupported || autoStartBackgroundLaunchRestricted}
				bind:checked={
					() => (autoStartSupported && !autoStartBackgroundLaunchRestricted ? mobileApp.autoStartEnabled : false),
					(v) => {
						if (autoStartSupported && !autoStartBackgroundLaunchRestricted) {
							void mobileApp.setAutoStartEnabled(v);
						}
					}
				}
			/>
		</div>

		<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 last:border-b-0">
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#5856D6] text-white" aria-hidden="true">
				<Zap size={16} strokeWidth={1.75} />
			</span>
			<div class="min-w-0 flex-1">
				<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">启动后自动连接</div>
				<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					一打开软件就自动帮你连上网
				</div>
			</div>
			<Switch
				size="ios"
				aria-label="启动后自动连接"
				bind:checked={() => mobileApp.autoConnectEnabled, (v) => void mobileApp.setAutoConnectEnabled(v)}
			/>
		</div>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('battery')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#FF9500] text-white" aria-hidden="true">
				<BatteryCharging size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">电池优化</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					{ignoringBatteryOptimizations ? '已放行，锁屏后不容易断网' : '防止锁屏后被手机关掉断网'}
				</span>
			</span>
			{#if ignoringBatteryOptimizations}
				<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-green">已忽略</span>
			{:else if batteryOptimizationSupported}
				<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-blue">去设置</span>
			{:else}
				<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-blue">手动引导</span>
			{/if}
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 last:border-b-0">
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#007AFF] text-white" aria-hidden="true">
				<Compass size={16} strokeWidth={1.75} />
			</span>
			<div class="min-w-0 flex-1">
				<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">新手引导</div>
				<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					打开后回首页一步步教你怎么用
				</div>
			</div>
			<Switch
				size="ios"
				aria-label="新手引导"
				checked={mobileOnboarding.enabled}
				onCheckedChange={(v) => {
					if (v) {
						mobileNav.selectTab('home', { resetStack: true });
					}
					mobileOnboarding.setEnabled(v);
				}}
			/>
		</div>
	</Card>

	<!-- 外观 -->
	<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
		外观
	</div>
	<Card variant="mobile" class="mx-4 mb-1.5">
		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('theme-settings')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#AF52DE] text-white" aria-hidden="true">
				<Palette size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">主题设置</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					换一个你喜欢的界面颜色
				</span>
			</span>
			<span class="flex-none text-[15px] leading-[20px] font-normal text-m-muted">
				{mobileTheme.label}
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<div class="flex min-h-[52px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 last:border-b-0">
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#5856D6] text-white" aria-hidden="true">
				<Flag size={16} strokeWidth={1.75} />
			</span>
			<div class="min-w-0 flex-1">
				<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">节点图标</div>
			</div>
			<SegmentedControl.Root
				variant="mobile"
				compact={true}
				value={mobileApp.nodeIconStyle}
				onValueChange={(v) => mobileApp.setNodeIconStyle(v as NodeIconStyle)}
				aria-label="节点图标"
			>
				<SegmentedControl.Item size="mobile-compact" value="letter">字母</SegmentedControl.Item>
				<SegmentedControl.Item size="mobile-compact" value="flag">国旗</SegmentedControl.Item>
			</SegmentedControl.Root>
		</div>
	</Card>
	<p class="shrink-0 px-7 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
		认不出地区的节点，会显示默认小图标。
	</p>

	<!-- 关于 -->
	<div class="shrink-0 px-7 pt-5 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
		关于
	</div>
	<Card variant="mobile" class="mx-4 mb-0">
		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('client-update')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#007AFF] text-white" aria-hidden="true">
				<Download size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">检查更新</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					看看软件和内核有没有新版
				</span>
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('about')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#8E8E93] text-white" aria-hidden="true">
				<Info size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">关于我们</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					看看官网、版本和开源说明
				</span>
			</span>
			<span class="max-w-[96px] flex-none truncate font-num tnum text-[15px] leading-[20px] font-normal text-m-muted">
				{aboutVersionLabel}
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('logs')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#636366] text-white" aria-hidden="true">
				<FileText size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">日志</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					出问题时用来看运行记录
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-muted">
				{mobileApp.logs.length} 条
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>
</div>
