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
		ScanSearch,
		ShieldCheck,
		SlidersHorizontal,
		Waypoints,
		Wrench,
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

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<header class="shrink-0 bg-m-bg px-4 pt-[env(safe-area-inset-top,0px)]">
		<div class="relative flex h-[48px] items-center justify-center">
			<h1 class="truncate text-center text-[17px] leading-[1.25] font-semibold m-android:font-bold tracking-[-0.015em] text-m-text">设置</h1>
		</div>
	</header>

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-6 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<!-- 当前会话 -->
		<div class="shrink-0 px-7 pt-1 pb-1.5 text-[13px] leading-[18px] font-medium tracking-normal text-m-sub">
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					查看实时联网请求、目标地址与所走节点
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					累计上传下载流量、实时速率与连接统计
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{totalSessionTraffic}
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>

	<!-- 网络 -->
	<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-medium tracking-normal text-m-sub">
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					TUN 虚拟网卡、绕过局域网、IPv6 与分应用代理
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					链式或直连固定家宽出口，适配 AI 场景
				</span>
			</span>
			<span class="flex-none text-[15px] leading-[20px] font-normal text-m-sub">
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					本机监听地址、端口与局域网代理共享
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					测速源链接与自动选节点延迟容差
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					Fake-IP 模式、远程与直连上游服务器
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">{dnsSummary.modeLabel}</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					按软件黑白名单设置走代理或直连绕过
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{mobileApp.excludedBypassCount} 个
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<button
			data-slot="surface-button"
			type="button"
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('settings-advanced')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#636366] text-white" aria-hidden="true">
				<Wrench size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">高级设置</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					流量嗅探、MTU 与自定义绕过网段
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{advancedNetworkSummary}
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>

	<!-- 工具 -->
	<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-medium tracking-normal text-m-sub">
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					检测域名解析是否走代理，防 DNS 泄漏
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					核对公网出口 IP、WebRTC 与流量接管
				</span>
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					查看内核运行记录、按级别筛选与复制
				</span>
			</span>
			<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{mobileApp.logs.length} 条
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>

	<!-- 系统 -->
	<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-medium tracking-normal text-m-sub">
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
						<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
							{autoStartBackgroundLaunchRestricted
								? '重启自动启动，前往系统开启权限'
								: '重启自动启动，点此管理自启权限'}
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
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						{!autoStartSupported
							? '仅 Android 设备支持开机自动启动'
							: autoStartBackgroundLaunchRestricted
								? '重启自动启动，需在系统设置中开启'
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

		<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 last:border-b-0">
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#5856D6] text-white" aria-hidden="true">
				<Zap size={16} strokeWidth={1.75} />
			</span>
			<div class="min-w-0 flex-1">
				<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">启动后自动连接</div>
				<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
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
			class="flex min-h-[56px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			onclick={() => mobileNav.open('battery')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#FF9500] text-white" aria-hidden="true">
				<BatteryCharging size={16} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">电池优化</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					{ignoringBatteryOptimizations ? '已放行后台运行，锁屏不易断连' : '放行后台耗电限制，防锁屏断连'}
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
				<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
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
	<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-medium tracking-normal text-m-sub">
		外观
	</div>
	<Card variant="mobile" class="mx-4 mb-0">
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					浅色、深色、暖橙、柔粉、薰衣草 5 套配色
				</span>
			</span>
			<span class="flex-none text-[15px] leading-[20px] font-normal text-m-sub">
				{mobileTheme.label}
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 last:border-b-0">
			<span class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#5856D6] text-white" aria-hidden="true">
				<Flag size={16} strokeWidth={1.75} />
			</span>
			<div class="min-w-0 flex-1">
				<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">节点图标</div>
				<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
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
	</Card>

	<!-- 关于 -->
	<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-medium tracking-normal text-m-sub">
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					检查客户端与内核新版本、切换发布通道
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
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					客户端与内核版本、项目仓库与开源许可
				</span>
			</span>
			<span class="max-w-[96px] flex-none truncate font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
				{aboutVersionLabel}
			</span>
			<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>
	</div>
</div>
