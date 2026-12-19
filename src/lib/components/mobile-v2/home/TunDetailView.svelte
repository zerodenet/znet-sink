<script lang="ts">
	import { Binary, ChevronRight, LayoutGrid, Network } from '@lucide/svelte';
	import LanSharing from '../settings/LanSharing.svelte';
	import { Card } from '$lib/components/ui/card';
	import { Switch } from '$lib/components/ui/switch';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const bypassSummary = $derived(mobileApp.appBypassSubtitle);
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="VPN 与网络" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 flex-none">
			{@render perApp()}
			<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5">
				<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-indigo text-m-tile-fg" aria-hidden="true">
					<Network size={18} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">局域网直连</div>
					<div class="text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">直接访问路由器、打印机</div>
				</div>
				<Switch
					size="ios"
					aria-label="局域网直连"
					disabled={mobileApp.isSavingTunBypassLan}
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
					<div class="text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">关闭后仅走 IPv4</div>
				</div>
				<Switch
					size="ios"
					aria-label="IPv6"
					disabled={mobileApp.isSavingIpv6}
					bind:checked={() => mobileApp.ipv6Enabled, (v) => void mobileApp.setIpv6Enabled(v)}
				/>
			</div>
		</Card>

		<LanSharing />
		{#if !mobileApp.vpnSupported}
			<p class="mx-8 mt-3 text-[13px] text-m-sub">当前设备暂不支持 VPN，设置不会生效。</p>
		{/if}
	</div>
</div>

{#snippet perApp()}
	<button
		data-slot="surface-button"
		type="button"
		onclick={() => mobileNav.open('app-bypass')}
		class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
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
			{mobileApp.appBypassSummary}
		</span>
		<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
	</button>
{/snippet}
