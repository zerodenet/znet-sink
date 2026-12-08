<script lang="ts">
	import { onMount } from 'svelte';
	import {
		Binary,
		ChevronRight,
		LayoutGrid,
		MonitorSmartphone,
		Network,
		Shield,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Switch } from '$lib/components/ui/switch';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const vpnSupported = $derived(
		Boolean(mobileApp.vpnSupported ?? mobileApp.platform?.vpnSupported ?? false),
	);

	const captureScope = $derived(
		mobileApp.appBypassMode === 'whitelist'
			? mobileApp.excludedBypassCount > 0
				? `仅代理已选 ${mobileApp.excludedBypassCount} 个应用`
				: '未选择代理应用'
			: mobileApp.excludedBypassCount > 0
				? '全部流量（已排除应用除外）'
				: '全部流量',
	);

	const bypassSummary = $derived(
		mobileApp.appBypassMode === 'whitelist'
			? `仅代理 ${mobileApp.excludedBypassCount} 个应用`
			: `已排除 ${mobileApp.excludedBypassCount} 个应用`,
	);

	const interfaceModeLabel = $derived(
		mobileApp.tunEnabled
			? 'TUN 虚拟网卡'
			: mobileApp.systemProxySupported && mobileApp.systemProxyEnabled
				? '系统代理'
				: '本地代理端口',
	);

	onMount(() => {
		void mobileApp.refreshProfileSettings();
	});
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="代理设置" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 flex-none">
			<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-green text-m-tile-fg"
					aria-hidden="true"
				>
					<MonitorSmartphone size={18} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div
						class="text-[16px] leading-[22px] font-normal tracking-normal {mobileApp.systemProxySupported
							? 'text-m-text'
							: 'text-m-muted'}"
					>
						系统代理
					</div>
					<div class="truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						{mobileApp.systemProxySupported ? mobileApp.systemProxySubtitle : '暂未开放'}
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="系统代理"
					disabled={!mobileApp.systemProxySupported}
					bind:checked={() => mobileApp.systemProxyEnabled, (v) => void mobileApp.setSystemProxyEnabled(v)}
				/>
			</div>

			<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-blue text-m-tile-fg"
					aria-hidden="true"
				>
					<Shield size={18} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">TUN 模式</div>
					<div class="truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						{mobileApp.tunSubtitle}
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="TUN 模式"
					bind:checked={() => mobileApp.tunEnabled, (v) => void mobileApp.setTunEnabled(v)}
				/>
			</div>

			<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-indigo text-m-tile-fg"
					aria-hidden="true"
				>
					<Network size={18} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">绕过局域网</div>
					<div class="truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">局域网设备直连访问</div>
				</div>
				<Switch
					size="ios"
					aria-label="绕过局域网"
					bind:checked={() => mobileApp.tunBypassLan, (v) => void mobileApp.setTunBypassLan(v)}
				/>
			</div>

			<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-purple text-m-tile-fg"
					aria-hidden="true"
				>
					<Binary size={18} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">IPv6</div>
					<div class="truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">关闭后仅走 IPv4</div>
				</div>
				<Switch
					size="ios"
					aria-label="IPv6"
					bind:checked={() => mobileApp.ipv6Enabled, (v) => void mobileApp.setIpv6Enabled(v)}
				/>
			</div>
		</Card>

		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
			协议栈
		</div>
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 flex-none">
			<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-3 px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">接口模式</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-sub">
					{interfaceModeLabel}
				</span>
			</div>
			<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-3 px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">IPv4</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-sub">已启用</span>
			</div>
			<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-3 px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">IPv6</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-sub">
					{mobileApp.ipv6Enabled ? '已启用' : '已关闭'}
				</span>
			</div>
			<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-3 px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">接管范围</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-sub">
					{captureScope}
				</span>
			</div>
		</Card>

		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
			应用
		</div>
		<Card variant="mobile" class="mx-4 flex-none">
			<button
				data-slot="surface-button"
				type="button"
				onclick={() => mobileNav.open('app-bypass')}
				class="flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			>
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-pink text-m-tile-fg"
					aria-hidden="true"
				>
					<LayoutGrid size={18} strokeWidth={1.75} />
				</span>
				<span class="min-w-0 flex-1">
					<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">分应用代理</span>
					<span class="font-num tnum block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						{bypassSummary}
					</span>
				</span>
				<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
					{mobileApp.excludedBypassCount} 个
				</span>
				<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
			</button>
		</Card>

		{#if !vpnSupported}
			<div
				class="mx-4 mt-3 flex flex-none items-start gap-2 rounded-[var(--m-r-inner)] bg-m-note-bg px-4 py-2.5 text-[12px] leading-[17px] font-normal text-m-note-fg"
			>
				<span
					class="mt-0.5 inline-flex h-[18px] flex-none items-center rounded-[var(--m-r-tag)] bg-m-note-chip px-1.5 text-[11px] leading-[14px] font-medium tracking-[0.02em] text-m-note-fg"
				>
					待内核支持
				</span>
				<span>Android 系统代理与 TUN 接管能力尚未接入，当前设置暂不生效。</span>
			</div>
		{/if}
	</div>
</div>
