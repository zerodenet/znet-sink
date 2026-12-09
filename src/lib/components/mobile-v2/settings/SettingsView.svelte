<script lang="ts">
	import { onMount } from 'svelte';
	import {
		Activity,
		BatteryCharging,
		Bell,
		ChartColumn,
		ChevronRight,
		CirclePlay,
		Compass,
		Dog,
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
		ScanSearch,
		ShieldCheck,
		SlidersHorizontal,
		Waypoints,
		Wrench,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Switch } from '$lib/components/ui/switch';
	import * as SegmentedControl from '$lib/components/AppSegmentedControl';
	import {
		formatMixedEndpointSummary,
		formatMobileDnsSummary,
		getConnectionDogLabel,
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
	const advancedNetworkSummary = $derived.by(() => {
		const mtuCustomized = mobileApp.tunMtu !== 1500;
		const bypassCount = mobileApp.tunCustomBypassRules.length;
		const sniffCustomized = !mobileApp.tunSniffEnabled || !mobileApp.tunSniffOverrideDestination;
		const customKinds = [mtuCustomized, bypassCount > 0, sniffCustomized].filter(Boolean).length;
		if (customKinds > 1) return '已自定义';
		if (mtuCustomized) return `MTU ${mobileApp.tunMtu}`;
		if (bypassCount > 0) return `${bypassCount} 条绕过`;
		if (sniffCustomized) return !mobileApp.tunSniffEnabled ? '嗅探关' : '仅分流';
		return '默认';
	});
	const autoStartSupported = $derived(Boolean(mobileApp.autoStartSupported ?? false));
	const autoStartBackgroundLaunchRestricted = $derived(
		Boolean(mobileApp.autoStartBackgroundLaunchRestricted ?? false),
	);
	const batteryOptimizationSupported = $derived(Boolean(mobileApp.batteryOptimizationSupported ?? false));
	const ignoringBatteryOptimizations = $derived(Boolean(mobileApp.ignoringBatteryOptimizations ?? false));
	const oemAutoStartSettingsSupported = $derived(Boolean(mobileApp.oemAutoStartSettingsSupported ?? false));
	const canOpenAutoStartSettings = $derived(
		autoStartSupported && (oemAutoStartSettingsSupported || autoStartBackgroundLaunchRestricted),
	);
	const notificationPermissionStatus = $derived(mobileApp.notificationPermissionStatus);
	const notificationSupported = $derived(notificationPermissionStatus !== 'unsupported');
	const notificationStatusLabel = $derived(
		notificationPermissionStatus === 'granted'
			? '已开启'
			: notificationPermissionStatus === 'permanently_denied'
				? '前往设置'
				: notificationPermissionStatus === 'denied'
					? '重新授权'
					: '去授权',
	);
	const notificationSubtitle = $derived(
		notificationPermissionStatus === 'granted'
			? '已允许展示 VPN 状态栏与运行通知'
			: notificationPermissionStatus === 'permanently_denied'
				? '通知权限已被系统禁止，点击前往系统设置'
				: notificationPermissionStatus === 'denied'
					? '通知权限被拒绝，点击重新向系统申请'
					: '允许系统展示 VPN 隧道运行状态通知',
	);

	onMount(() => {
		const handleReturn = () => {
			if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
			void mobileApp.refreshMobileSystemStatus();
		};
		window.addEventListener('focus', handleReturn);
		document.addEventListener('visibilitychange', handleReturn);
		return () => {
			window.removeEventListener('focus', handleReturn);
			document.removeEventListener('visibilitychange', handleReturn);
		};
	});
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
	const connectionDogLabel = $derived(getConnectionDogLabel(mobileApp.connectionDogStyle));
	let scrolled = $state(false);
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<header
		class="relative z-10 shrink-0 bg-m-bg px-4 pt-[env(safe-area-inset-top,0px)] transition-shadow duration-150 {scrolled
			? 'shadow-[0_0.5px_0_var(--m-line)]'
			: ''}"
	>
		<div class="relative flex h-[48px] items-center justify-center">
			<h1 class="truncate text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">设置</h1>
		</div>
	</header>

	<div
		onscroll={(e) => {
			scrolled = e.currentTarget.scrollTop > 0;
		}}
		class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-6 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
	>
		<!-- 当前会话 -->
		<div class="shrink-0 px-8 pt-2 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
			当前会话
		</div>
	<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 mb-0">
		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.selectTab('connections')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-blue text-m-tile-fg" aria-hidden="true">
				<Activity size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">活动连接</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					查看实时联网请求、目标地址与所走节点
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{mobileApp.activeConnectionCounts.total} 个连接
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('traffic-stats')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-green text-m-tile-fg" aria-hidden="true">
				<ChartColumn size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">流量统计</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					累计上传下载流量、实时速率与连接统计
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{totalSessionTraffic}
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>

	<!-- 网络 -->
	<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
		网络
	</div>
	<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 mb-0">
		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('tun-detail')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-blue text-m-tile-fg" aria-hidden="true">
				<SlidersHorizontal size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">代理设置</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					TUN 虚拟网卡、绕过局域网、IPv6 与分应用代理
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{mobileApp.tunEnabled ? 'TUN 已开启' : mobileApp.systemProxyEnabled ? '系统代理' : '未开启'}
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('static-exit-proxy')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-purple text-m-tile-fg" aria-hidden="true">
				<Waypoints size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">静态出口代理</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					链式或直连固定落地出口，适配 AI 场景
				</span>
			</span>
			<span class="flex-none text-[15px] leading-[20px] font-normal text-m-sub">
				{staticExitDraftStore.summary}
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('mixed-port')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-indigo text-m-tile-fg" aria-hidden="true">
				<Plug size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">混合端口</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					本机监听地址、端口与局域网代理共享
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{mixedEndpointLabel}
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('url-test')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-green text-m-tile-fg" aria-hidden="true">
				<Gauge size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">测速设置</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					测速源链接与自动选节点延迟容差
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{mobileApp.urlTestToleranceMs} ms
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('dns')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-cyan text-m-tile-fg" aria-hidden="true">
				<Globe size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">DNS</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					Fake-IP 模式、远程与直连上游服务器
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">{dnsSummary.modeLabel}</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('app-bypass')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-pink text-m-tile-fg" aria-hidden="true">
				<LayoutGrid size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">分应用代理</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					设置全部、直连绕过或指定应用代理
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{mobileApp.appBypassSummary}
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('settings-advanced')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-gray text-m-tile-fg" aria-hidden="true">
				<Wrench size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">高级设置</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					流量嗅探、MTU 与自定义绕过网段
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{advancedNetworkSummary}
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>

	<!-- 工具 -->
	<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
		工具
	</div>
	<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 mb-0">
		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('leak-check', { tab: 'dns' })}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-teal text-m-tile-fg" aria-hidden="true">
				<ShieldCheck size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">DNS 泄漏检测</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					检测域名解析是否走代理，防 DNS 泄漏
				</span>
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('leak-check', { tab: 'proxy' })}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-indigo text-m-tile-fg" aria-hidden="true">
				<ScanSearch size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">代理泄漏检测</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					核对公网出口 IP、WebRTC 与流量接管
				</span>
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('logs')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-gray text-m-tile-fg" aria-hidden="true">
				<FileText size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">日志</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					查看内核运行记录、按级别筛选与复制
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{mobileApp.logs.length} 条
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>

	<!-- 系统 -->
	<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
		系统
	</div>
	<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 mb-0">
		<div class="m-divider-row flex min-h-[60px] items-center gap-2.5 px-4 py-2.5 {!autoStartSupported ? 'opacity-65' : ''}">
			{#if canOpenAutoStartSettings}
				<button
					data-slot="surface-button"
					type="button"
					class="flex min-h-[44px] min-w-0 flex-1 items-center gap-3 rounded-[8px] text-left transition-colors duration-150 active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => void mobileApp.openAutoStartSettings()}
				>
					<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-green text-m-tile-fg" aria-hidden="true">
						<Power size={18} strokeWidth={1.75} />
					</span>
					<span class="min-w-0 flex-1">
						<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">开机自启</span>
						<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
							{oemAutoStartSettingsSupported
								? autoStartBackgroundLaunchRestricted
									? '重启自动启动，前往系统开启权限'
									: '重启自动启动，点此管理自启权限'
								: '重启自动启动，需在系统设置中开启'}
						</span>
					</span>
					<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
				</button>
				<div class="h-6 w-[0.5px] flex-none bg-m-line" aria-hidden="true"></div>
			{:else}
				<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-green text-m-tile-fg" aria-hidden="true">
					<Power size={18} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">开机自启</div>
					<div class="truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						{!autoStartSupported
							? '仅 Android 设备支持开机自动启动'
							: '设备重启后自动启动客户端'}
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

		<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5">
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-indigo text-m-tile-fg" aria-hidden="true">
				<CirclePlay size={18} strokeWidth={1.75} />
			</span>
			<div class="min-w-0 flex-1">
				<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">启动后自动连接</div>
				<div class="truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					打开客户端时自动发起代理连接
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
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('battery')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-orange text-m-tile-fg" aria-hidden="true">
				<BatteryCharging size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">电池优化</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					{ignoringBatteryOptimizations ? '已放行后台运行，锁屏不易断连' : '放行后台耗电限制，防锁屏断连'}
				</span>
			</span>
			{#if ignoringBatteryOptimizations}
				<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-green-text">已忽略</span>
			{:else if batteryOptimizationSupported}
				<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-blue-text">去设置</span>
			{:else}
				<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-blue-text">手动引导</span>
			{/if}
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		{#if notificationSupported}
			<button
				data-slot="surface-button"
				type="button"
				class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				onclick={() => void mobileApp.requestNotificationPermissionOrOpenSettings()}
			>
				<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-blue text-m-tile-fg" aria-hidden="true">
					<Bell size={18} strokeWidth={1.75} />
				</span>
				<span class="min-w-0 flex-1">
					<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">系统通知</span>
					<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						{notificationSubtitle}
					</span>
				</span>
				<span
					class="flex-none font-num tnum text-[15px] leading-[20px] font-normal {notificationPermissionStatus === 'granted'
						? 'text-m-green-text'
						: 'text-m-blue-text'}"
				>
					{notificationStatusLabel}
				</span>
				<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
			</button>
		{/if}

		<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5">
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-blue text-m-tile-fg" aria-hidden="true">
				<Compass size={18} strokeWidth={1.75} />
			</span>
			<div class="min-w-0 flex-1">
				<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">新手引导</div>
				<div class="truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					开启后返回首页，逐步引导完成配置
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
	<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
		外观
	</div>
	<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 mb-0">
		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('theme-settings')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-purple text-m-tile-fg" aria-hidden="true">
				<Palette size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">主题设置</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					支持浅色、深色等 7 套配色
				</span>
			</span>
			<span class="flex-none text-[15px] leading-[20px] font-normal text-m-sub">
				{mobileTheme.label}
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5">
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-indigo text-m-tile-fg" aria-hidden="true">
				<Flag size={18} strokeWidth={1.75} />
			</span>
			<div class="min-w-0 flex-1">
				<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">节点图标</div>
				<div class="truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					字母或国旗，未识别显示默认图标
				</div>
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

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('connection-animation-settings')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-orange text-m-tile-fg" aria-hidden="true">
				<Dog size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">连接动画</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					选择连接页的跑动动画
				</span>
			</span>
			<span class="flex-none text-[15px] leading-[20px] font-normal text-m-sub">
				{connectionDogLabel}
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>

	<!-- 关于 -->
	<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
		关于
	</div>
	<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 mb-0">
		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('client-update')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-blue text-m-tile-fg" aria-hidden="true">
				<Download size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">检查更新</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					检查客户端与内核新版本、切换发布通道
				</span>
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('about')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-gray text-m-tile-fg" aria-hidden="true">
				<Info size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">关于我们</span>
				<span class="block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					客户端与内核版本、项目仓库与开源许可
				</span>
			</span>
			<span class="max-w-[96px] flex-none truncate font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{aboutVersionLabel}
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>
	</div>
</div>
