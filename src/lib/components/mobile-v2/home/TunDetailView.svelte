<script lang="ts">
	import { onMount } from 'svelte';
	import {
		ChevronRight,
		Globe,
		LayoutGrid,
		Network,
		Shield,
		Waypoints,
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

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<Card variant="mobile" class="mx-4 flex-none">
			<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#34C759] text-white"
					aria-hidden="true"
				>
					<Waypoints size={16} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">系统代理</div>
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						{mobileApp.systemProxySubtitle}
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="系统代理"
					bind:checked={() => mobileApp.systemProxyEnabled, (v) => void mobileApp.setSystemProxyEnabled(v)}
				/>
			</div>

			<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#007AFF] text-white"
					aria-hidden="true"
				>
					<Shield size={16} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">TUN 模式</div>
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						{mobileApp.tunSubtitle}
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="TUN 模式"
					bind:checked={() => mobileApp.tunEnabled, (v) => void mobileApp.setTunEnabled(v)}
				/>
			</div>

			<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#5856D6] text-white"
					aria-hidden="true"
				>
					<Network size={16} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">绕过局域网</div>
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">局域网设备直连访问</div>
				</div>
				<Switch
					size="ios"
					aria-label="绕过局域网"
					bind:checked={() => mobileApp.tunBypassLan, (v) => void mobileApp.setTunBypassLan(v)}
				/>
			</div>

			<div class="flex min-h-[56px] items-center gap-3 px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#AF52DE] text-white"
					aria-hidden="true"
				>
					<Globe size={16} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">IPv6</div>
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">关闭后仅走 IPv4</div>
				</div>
				<Switch
					size="ios"
					aria-label="IPv6"
					bind:checked={() => mobileApp.ipv6Enabled, (v) => void mobileApp.setIpv6Enabled(v)}
				/>
			</div>
		</Card>

		<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-medium tracking-normal text-m-sub">
			协议栈
		</div>
		<Card variant="mobile" class="mx-4 flex-none">
			<div class="flex min-h-[48px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">接口模式</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-sub">
					{interfaceModeLabel}
				</span>
			</div>
			<div class="flex min-h-[48px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">IPv4</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-sub">已启用</span>
			</div>
			<div class="flex min-h-[48px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">IPv6</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-sub">
					{mobileApp.ipv6Enabled ? '已启用' : '已关闭'}
				</span>
			</div>
			<div class="flex min-h-[48px] items-center justify-between gap-3 px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">接管范围</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-sub">
					{captureScope}
				</span>
			</div>
		</Card>

		<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-medium tracking-normal text-m-sub">
			应用
		</div>
		<Card variant="mobile" class="mx-4 flex-none">
			<button
				data-slot="surface-button"
				type="button"
				onclick={() => mobileNav.open('app-bypass')}
				class="flex min-h-[56px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			>
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#FF9500] text-white"
					aria-hidden="true"
				>
					<LayoutGrid size={16} strokeWidth={1.75} />
				</span>
				<span class="min-w-0 flex-1">
					<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">分应用代理</span>
					<span class="font-num tnum mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						{bypassSummary}
					</span>
				</span>
				<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
					{mobileApp.excludedBypassCount} 个
				</span>
				<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
			</button>
		</Card>

		{#if !vpnSupported}
			<div
				class="mx-4 mt-3 flex flex-none items-start gap-2 rounded-[14px] bg-m-note-bg px-4 py-2.5 text-[12px] leading-[1.45] font-normal text-m-note-fg"
			>
				<span
					class="mt-0.5 inline-flex h-[18px] flex-none items-center rounded-[6px] bg-[#FFE8BC] px-1.5 text-[11px] leading-[1.25] font-medium tracking-[0.02em] text-[#8A5A00] m-dark:bg-[#3E2F16] m-dark:text-m-note-fg m-orange:bg-[#F3DFB5] m-orange:text-m-note-fg m-pink:bg-[#F3DFB5] m-pink:text-m-note-fg m-lavender:bg-[#F6E2CF] m-lavender:text-m-note-fg"
				>
					待内核支持
				</span>
				<span>Android 系统代理与 TUN 接管能力尚未接入，当前设置暂不生效。</span>
			</div>
		{/if}
	</div>
</div>
