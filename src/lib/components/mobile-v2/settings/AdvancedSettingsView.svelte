<script lang="ts">
	import { ChevronRight, Globe, Waypoints } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Switch } from '$lib/components/ui/switch';
	import { homeExit } from '$lib/features/mobile-v2/home-exit.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { formatMobileDnsSummary, mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { staticExitDraftStore } from '$lib/features/mobile-v2/static-exit-draft.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const dnsSummary = $derived(
		formatMobileDnsSummary(mobileApp.dnsMode, mobileApp.remoteDns, mobileApp.directDns),
	);
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-y-auto bg-m-bg">
	<MobileSubHeader title="高级设置" />
	<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 mt-2 flex-none">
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
				<span class="block text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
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
			onclick={() => mobileNav.open('static-exit-proxy')}
		>
			<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-purple text-m-tile-fg" aria-hidden="true">
				<Waypoints size={18} strokeWidth={1.75} />
			</span>
			<span class="min-w-0 flex-1">
				<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">静态出口代理</span>
				<span class="block text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
					链式或直连固定落地出口，适配 AI 场景
				</span>
			</span>
			<span class="flex-none text-[15px] leading-[20px] font-normal text-m-sub">
				{staticExitDraftStore.summary}
			</span>
			<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
		</button>
	</Card>
	<Card variant="mobile" class="mx-4 mt-3 flex-none">
		<div class="flex min-h-[60px] items-center gap-3 px-4 py-3">
			<div class="min-w-0 flex-1">
				<div class="text-[16px] leading-[22px] text-m-text">首页出口 IP 检测</div>
				<p class="mt-0.5 text-[13px] leading-[18px] text-m-sub">
					连接后通过当前规则访问 ident.me。仅显示本次请求的出口，不代表所有应用。
				</p>
			</div>
			<Switch size="ios" aria-label="首页出口 IP 检测" bind:checked={() => homeExit.enabled, value => homeExit.setEnabled(value)} />
		</div>
	</Card>
</div>
