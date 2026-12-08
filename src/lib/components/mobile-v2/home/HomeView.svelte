<script lang="ts">
	import {
		Activity,
		ArrowDown,
		ArrowUp,
		ChevronRight,
		Layers,
		List,
		Plus,
		Shield,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Switch } from '$lib/components/ui/switch';
	import * as SegmentedControl from '$lib/components/AppSegmentedControl';
	import type { ProxyMode } from '$lib/types/gui-api';
	import { mobileApp, resolvePowerOrbTapAction } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import {
		buildSmoothChartPaths,
		cleanNodeDisplayName,
		formatMobileBytes,
		formatProtocolSummary,
		latencyTone,
		splitMobileRate,
		type LatencyTone,
	} from '$lib/features/mobile-v2/helpers';
	import PowerOrb from '../shared/PowerOrb.svelte';
	import RegionBadge from '../shared/RegionBadge.svelte';
	import NodesNetIcon from '../shared/NodesNetIcon.svelte';

	const hasProfile = $derived(mobileApp.profiles.length > 0);
	const isActiveConnection = $derived(mobileApp.isConnected || mobileApp.isConnecting);

	const modeSegActiveTextClass = $derived(
		!isActiveConnection || mobileApp.proxyMode === null
			? 'data-[state=on]:text-m-sub'
			: mobileApp.proxyMode === 'global'
				? 'data-[state=on]:text-[#C83E6E] m-dark:data-[state=on]:text-[#FF8EB4]'
				: mobileApp.proxyMode === 'direct'
					? 'data-[state=on]:text-[#007AFF] m-dark:data-[state=on]:text-[#58ADFF]'
					: 'data-[state=on]:text-[#198539] m-dark:data-[state=on]:text-[#46DE71]',
	);

	const vpnUnsupported = $derived(
		Boolean(mobileApp.platform?.mobile && !(mobileApp.vpnSupported ?? mobileApp.platform.vpnSupported)),
	);

	const tunSubtitle = $derived(
		mobileApp.tunSubtitle ??
			(vpnUnsupported
				? '待内核支持，当前设置暂不生效'
				: !mobileApp.tunEnabled
					? '已关闭 · 仅使用本地代理端口'
					: !mobileApp.isConnected
						? '已开启 · 连接后接管系统流量'
						: '系统代理接管全部流量'),
	);

	function handlePowerToggle() {
		const action = resolvePowerOrbTapAction({
			isConnected: mobileApp.isConnected,
			isBusy: mobileApp.isBusy,
			profileCount: mobileApp.profiles.length,
		});
		if (action === 'open-import') {
			mobileApp.showToast('请先导入配置');
			mobileNav.openProfiles({ openAdd: true });
			return;
		}
		void mobileApp.togglePower();
	}

	const currentNode = $derived(mobileApp.currentNode);
	const currentNodeName = $derived(
		currentNode ? cleanNodeDisplayName(currentNode.tag) : '暂无节点',
	);
	const currentNodeProto = $derived(
		currentNode
			? formatProtocolSummary(currentNode.protocol, currentNode.transport, currentNode.security)
			: '前往节点页查看或导入',
	);
	const currentNodeTone = $derived<LatencyTone>(
		latencyTone(currentNode?.delayMs, currentNode?.alive),
	);
	const hasValidLatency = $derived(
		Boolean(
			currentNode &&
				currentNode.alive !== false &&
				typeof currentNode.delayMs === 'number' &&
				Number.isFinite(currentNode.delayMs) &&
				currentNode.delayMs > 0,
		),
	);
	const isTimedOut = $derived(
		Boolean(
			currentNode &&
				(currentNode.alive === false ||
					(typeof currentNode.delayMs === 'number' && currentNode.delayMs < 0)),
		),
	);

	const latencyColorClass = $derived(
		currentNodeTone === 'ok'
			? 'text-m-green'
			: currentNodeTone === 'mid'
				? 'text-m-amber'
				: currentNodeTone === 'slow'
					? 'text-m-red'
					: 'text-m-muted',
	);

	const downRate = $derived(splitMobileRate(mobileApp.downloadBps));
	const upRate = $derived(splitMobileRate(mobileApp.uploadBps));

	const chartPeak = $derived(
		Math.max(...mobileApp.downHistory, ...mobileApp.upHistory, 1),
	);
	const downPath = $derived(
		buildSmoothChartPaths(mobileApp.downHistory, 360, 60, chartPeak, 8, 8),
	);
	const upPath = $derived(
		buildSmoothChartPaths(mobileApp.upHistory, 360, 60, chartPeak, 8, 8),
	);
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-6">
	<h1 class="sr-only">ZNet Sink 首页</h1>

	<div data-tour-target="power" class="flex-none">
		<PowerOrb
			state={mobileApp.connectionState}
			mode={mobileApp.proxyMode}
			uptimeSeconds={mobileApp.uptimeSeconds}
			statusHint={mobileApp.inlineStatusHint}
			onToggle={handlePowerToggle}
		/>
	</div>

	<!-- Config + Current Node combo card (direct nav to unified Nodes tab + F11 empty CTA) -->
	<Card variant="mobile" data-tour-target="profile" class="mx-4 mb-2.5 flex-none">
		<button
			data-slot="surface-button"
			type="button"
			onclick={() => mobileNav.openProfiles()}
			class="flex min-h-[44px] w-full items-center gap-2.5 px-4 py-2.5 text-left transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
		>
			<span
				class="grid size-[26px] flex-none place-items-center rounded-[7px] bg-m-fill text-m-sub"
				aria-hidden="true"
			>
				<Layers size={15} strokeWidth={1.9} />
			</span>
			<span class="flex-none text-[15px] leading-[20px] font-normal tracking-normal text-m-muted">配置</span>
			<span class="min-w-0 flex-1 truncate text-right text-[15px] leading-[20px] font-normal tracking-normal text-m-body">
				{mobileApp.activeProfile?.name ?? '未选择配置'}
			</span>
			{#if hasProfile}
				<span class="font-num tnum flex-none text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					{Math.max(mobileApp.activeProfile?.nodeCount ?? 0, mobileApp.nodes.length)} 个节点
				</span>
			{/if}
			<ChevronRight size={15} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>

		{#if hasProfile}
			<button
				data-slot="surface-button"
				type="button"
				onclick={() => mobileNav.selectTab('nodes')}
				class="flex min-h-[64px] w-full items-center gap-2.5 border-t-[0.5px] border-m-line px-4 py-3 text-left transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			>
				<RegionBadge name={currentNode?.tag ?? ''} size="md" />
				<div class="min-w-0 flex-1">
					<div class="truncate text-[16px] leading-[22px] font-medium tracking-normal text-m-text">
						{currentNodeName}
					</div>
					<div
						class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted"
					>
						{currentNodeProto}
					</div>
				</div>

				<div class="flex flex-none flex-col items-end">
					{#if hasValidLatency && currentNode?.delayMs}
						<div class="flex items-baseline gap-0.5">
							<span
								class="font-num tnum text-[20px] leading-[1.1] font-medium tracking-normal {latencyColorClass}"
							>
								{Math.round(currentNode.delayMs)}
							</span>
							<span class="text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">ms</span>
						</div>
						{#if !mobileApp.isConnected}
							<span class="mt-0.5 text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">上次延迟</span>
						{/if}
					{:else if isTimedOut}
						<span class="text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">超时</span>
					{:else}
						<span class="font-num tnum text-[20px] leading-[1.1] font-medium tracking-normal text-m-muted">—</span>
					{/if}
				</div>

				<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
			</button>
		{:else}
			<div class="border-t-[0.5px] border-m-line px-4 py-3.5">
				<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">尚未导入配置文件</div>
				<p class="mt-0.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					导入订阅链接或本地配置后，即可选择节点并一键连接。
				</p>
				<button
					data-slot="surface-button"
					type="button"
					onclick={() => mobileNav.openProfiles({ openAdd: true })}
					class="mt-3 flex h-11 w-full items-center justify-center gap-1.5 rounded-[14px] bg-m-accent-solid text-[15px] leading-[20px] font-medium m-android:font-bold tracking-normal text-white transition-transform active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					<Plus size={17} strokeWidth={2.3} aria-hidden="true" />
					<span>导入配置</span>
				</button>
			</div>
		{/if}
	</Card>

	<!-- Proxy Mode Segmented Control -->
	<div data-tour-target="mode" class="mx-4 mb-2.5 flex-none">
		<SegmentedControl.Root
			variant="mobile"
			bind:value={
				() => mobileApp.proxyMode ?? '',
				(v) => {
					if (v === 'rule' || v === 'global' || v === 'direct') {
						void mobileApp.setProxyMode(v as ProxyMode);
					}
				}
			}
			aria-label="代理模式"
		>
			<SegmentedControl.Item value="rule" size="mobile" activeTextClass={modeSegActiveTextClass}>
				规则
			</SegmentedControl.Item>
			<SegmentedControl.Item value="global" size="mobile" activeTextClass={modeSegActiveTextClass}>
				全局
			</SegmentedControl.Item>
			<SegmentedControl.Item value="direct" size="mobile" activeTextClass={modeSegActiveTextClass}>
				直连
			</SegmentedControl.Item>
		</SegmentedControl.Root>
		{#if mobileApp.proxyModeUnconfirmed}
			<p class="mt-1.5 px-1 text-[12px] leading-[16px] font-normal text-m-amber" role="status">
				代理模式：未确认{#if mobileApp.proxyModeMessage}（{mobileApp.proxyModeMessage}）{:else}（请重新选择或刷新核对）{/if}
			</p>
		{/if}
	</div>

	<!-- TUN Mode Card (STRICTLY #007AFF + trailing chevron & truthful status copy) -->
	<Card variant="mobile" class="mx-4 mb-2.5 flex-none flex-row items-center gap-2.5 px-4 py-2.5">
		<button
			data-slot="surface-button"
			type="button"
			onclick={() => mobileNav.open('tun-detail')}
			class="flex min-h-[44px] min-w-0 flex-1 items-center gap-3 rounded-lg text-left transition-colors active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
		>
			<span
				class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-m-accent-solid text-white"
				aria-hidden="true"
			>
				<Shield size={18} strokeWidth={1.9} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block truncate text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
					TUN 模式
				</span>
				<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					{tunSubtitle}
				</span>
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
		<div class="h-6 w-[0.5px] flex-none bg-m-line" aria-hidden="true"></div>
		<Switch
			size="ios"
			aria-label="切换 TUN 模式"
			bind:checked={() => mobileApp.tunEnabled, (v) => void mobileApp.setTunEnabled(v)}
		/>
	</Card>

	<!-- Live Traffic Card (STRICTLY #007AFF download & #34C759 upload + navigable chevron) -->
	<Card variant="mobile" class="mx-4 mb-2.5 flex-none">
		<button
			data-slot="surface-button"
			type="button"
			onclick={() => mobileNav.open('traffic-stats')}
			class="block w-full px-4 pt-2 pb-2.5 text-left transition-colors active:bg-m-bg/40 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
		>
			<div class="mb-1 flex items-center justify-between gap-2">
				<span class="text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">实时流量</span>
				<span class="inline-flex items-center gap-0.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
					<span>统计</span>
					<ChevronRight size={14} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
				</span>
			</div>

			<div class="flex items-start justify-between gap-3">
				<div class="min-w-0">
					<span class="inline-flex items-center gap-1 text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">
						<ArrowDown size={13} strokeWidth={2.4} class="text-m-accent-vivid" aria-hidden="true" />
						下载
					</span>
					<div class="mt-0.5 flex items-baseline gap-1">
						<span
							class="font-num tnum text-[24px] leading-[1.1] font-medium tracking-normal {mobileApp.isConnected
								? 'text-[#1C1C1E] m-dark:text-m-text m-orange:text-m-text m-pink:text-m-text m-lavender:text-m-text'
								: 'text-m-muted'}"
						>
							{downRate.value}
						</span>
						<span class="text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">{downRate.unit}</span>
					</div>
					<span class="font-num tnum mt-0.5 block text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">
						累计 {formatMobileBytes(mobileApp.sessionDownloadBytes)}
					</span>
				</div>

				<div class="min-w-0 text-right">
					<span class="inline-flex items-center gap-1 text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">
						<ArrowUp size={13} strokeWidth={2.4} class="text-m-green" aria-hidden="true" />
						上传
					</span>
					<div class="mt-0.5 flex items-baseline justify-end gap-1">
						<span
							class="font-num tnum text-[24px] leading-[1.1] font-medium tracking-normal {mobileApp.isConnected
								? 'text-[#1C1C1E] m-dark:text-m-text m-orange:text-m-text m-pink:text-m-text m-lavender:text-m-text'
								: 'text-m-muted'}"
						>
							{upRate.value}
						</span>
						<span class="text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">{upRate.unit}</span>
					</div>
					<span class="font-num tnum mt-0.5 block text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">
						累计 {formatMobileBytes(mobileApp.sessionUploadBytes)}
					</span>
				</div>
			</div>

			<svg
				class="mt-1 block h-[60px] w-full overflow-visible"
				viewBox="0 0 360 60"
				aria-hidden="true"
			>
				<defs>
					<linearGradient id="home-traf-grad" x1="0" y1="0" x2="0" y2="1">
						<stop
							offset="0"
							stop-color="var(--m-accent-vivid)"
							stop-opacity={mobileApp.isConnected ? '0.10' : '0.05'}
						/>
						<stop offset="1" stop-color="var(--m-accent-vivid)" stop-opacity="0" />
					</linearGradient>
				</defs>
				<line x1="0" x2="360" y1="15" y2="15" class="stroke-m-fill" stroke-width="1" />
				<line x1="0" x2="360" y1="30" y2="30" class="stroke-m-fill" stroke-width="1" />
				<line x1="0" x2="360" y1="45" y2="45" class="stroke-m-fill" stroke-width="1" />

				{#if mobileApp.isConnected}
					<path d={downPath.area} fill="url(#home-traf-grad)" />
					<path
						d={upPath.line}
						fill="none"
						stroke="var(--m-green)"
						stroke-width="1.5"
						stroke-linecap="round"
						opacity="0.7"
					/>
					<path
						d={downPath.line}
						fill="none"
						stroke="var(--m-accent-vivid)"
						stroke-width="1.75"
						stroke-linecap="round"
					/>
					<circle cx={downPath.lastX} cy={downPath.lastY} r="2.8" fill="var(--m-accent-vivid)" />
				{:else}
					<path d="M0,45 L360,45 L360,60 L0,60 Z" fill="url(#home-traf-grad)" />
					<line
						x1="0"
						x2="360"
						y1="48"
						y2="48"
						stroke="var(--m-green)"
						stroke-width="1.5"
						stroke-linecap="round"
						opacity="0.45"
					/>
					<line
						x1="0"
						x2="360"
						y1="45"
						y2="45"
						stroke="var(--m-accent-vivid)"
						stroke-width="1.75"
						stroke-linecap="round"
						opacity="0.45"
					/>
				{/if}
			</svg>

			<div class="font-num tnum mt-1 flex justify-between text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">
				<span>60 秒前</span>
				<span>30 秒</span>
				<span>现在</span>
			</div>
		</button>
	</Card>

	<!-- 3 Mini Summary Cards -->
	<div
		class="mx-4 mb-2.5 grid flex-none grid-cols-3 gap-2 transition-opacity duration-200 {!hasProfile
			? 'opacity-55'
			: ''}"
	>
		<Card variant="mobile" class="min-w-0">
			<button
				data-slot="surface-button"
				type="button"
				onclick={() => mobileNav.selectTab('nodes')}
				class="block w-full px-2.5 py-2.5 text-left transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			>
				<div class="flex items-center gap-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-text">
					<NodesNetIcon size={15} />
					<span class="truncate">代理</span>
					<ChevronRight size={14} strokeWidth={2} class="ml-auto flex-none text-m-dim" aria-hidden="true" />
				</div>
				<div class="mt-1.5 flex items-baseline gap-0.5 truncate text-[12px] leading-[16px] font-normal tracking-normal text-m-body">
					<strong class="font-num tnum text-[17px] leading-[22px] font-medium tracking-normal text-m-text">
						{mobileApp.nodes.length}
					</strong>
					<span>个节点</span>
				</div>
				<div class="font-num tnum mt-1 truncate text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">
					{mobileApp.groups.length} 个分组
				</div>
			</button>
		</Card>

		<Card variant="mobile" class="min-w-0">
			<button
				data-slot="surface-button"
				type="button"
				onclick={() => mobileNav.open('rules')}
				class="block w-full px-2.5 py-2.5 text-left transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			>
				<div class="flex items-center gap-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-text">
					<List size={15} strokeWidth={1.9} class="flex-none" aria-hidden="true" />
					<span class="truncate">规则</span>
					<ChevronRight size={14} strokeWidth={2} class="ml-auto flex-none text-m-dim" aria-hidden="true" />
				</div>
				<div class="mt-1.5 flex items-baseline gap-0.5 truncate text-[12px] leading-[16px] font-normal tracking-normal text-m-body">
					<strong class="font-num tnum text-[17px] leading-[22px] font-medium tracking-normal text-m-text">
						{mobileApp.ruleCounts.total}
					</strong>
					<span>条规则</span>
				</div>
				<div class="font-num tnum mt-1 truncate text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">
					自动 {mobileApp.ruleCounts.auto} · 直连 {mobileApp.ruleCounts.direct}
				</div>
			</button>
		</Card>

		<Card variant="mobile" class="min-w-0">
			<button
				data-slot="surface-button"
				type="button"
				onclick={() => mobileNav.selectTab('connections')}
				class="block w-full px-2.5 py-2.5 text-left transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			>
				<div class="flex items-center gap-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-text">
					<Activity size={15} strokeWidth={1.9} class="flex-none" aria-hidden="true" />
					<span class="truncate">连接</span>
					<ChevronRight size={14} strokeWidth={2} class="ml-auto flex-none text-m-dim" aria-hidden="true" />
				</div>
				<div class="mt-1.5 flex items-baseline gap-0.5 truncate text-[12px] leading-[16px] font-normal tracking-normal text-m-body">
					<strong class="font-num tnum text-[17px] leading-[22px] font-medium tracking-normal text-m-text">
						{mobileApp.activeConnectionCounts.total}
					</strong>
					<span>条活动</span>
				</div>
				<div class="font-num tnum mt-1 truncate text-[12px] leading-[16px] font-normal tracking-normal text-m-muted">
					代理 {mobileApp.activeConnectionCounts.proxy} · 直连 {mobileApp.activeConnectionCounts.direct}
				</div>
			</button>
		</Card>
	</div>
</div>
