<script lang="ts">
	import { Eye, EyeOff } from '@lucide/svelte';
	import { homeExit } from '$lib/features/mobile-v2/home-exit.svelte';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import type { NetworkProbeResult } from '$lib/services/core';

	const badges = {
		hosting: ['机房', 'bg-m-blue-soft text-m-blue-text'],
		residential: ['住宅', 'bg-m-green/10 text-m-green-text'],
		mobile: ['移动网络', 'bg-m-note-bg text-m-note-fg'],
		business: ['企业', 'bg-violet-500/10 text-violet-700 m-dark:text-violet-300'],
		isp: ['运营商', 'bg-m-blue-soft text-m-blue-text'],
		education: ['教育', 'bg-m-green/10 text-m-green-text'],
		government: ['政府', 'bg-m-note-bg text-m-note-fg'],
		unknown: ['属性未知', 'bg-m-fill text-m-sub'],
	} as const;
	const regions = new Intl.DisplayNames(['zh-CN'], { type: 'region' });
	function location(result: NetworkProbeResult) {
		const code = result.country?.toUpperCase();
		if (code === 'HK') return '中国香港';
		if (code === 'MO') return '中国澳门';
		return code && /^[A-Z]{2}$/.test(code) ? regions.of(code) : result.city;
	}

	const route = $derived(mobileApp.platform?.platform === 'android' && mobileApp.isConnected && mobileApp.isLiveBackend && homeExit.enabled
		? JSON.stringify([mobileApp.runtimeContextRevision, mobileApp.activeProfile?.id,
			mobileApp.activeProfile?.revision, mobileApp.proxyMode, mobileApp.currentNode?.tag])
		: null);
	let result = $state<NetworkProbeResult | null>(null);
	let failed = $state(false);
	$effect(() => {
		const key = route;
		result = null;
		failed = false;
		if (!key) return;
		let active = true;
		const timer = window.setTimeout(async () => {
			try {
				const sample = await homeExit.read(key);
				if (active && route === key) {
					if (sample?.ip) result = sample;
					else failed = true;
				}
			} catch {
				if (active && route === key) failed = true;
			}
		}, 400);
		return () => { active = false; window.clearTimeout(timer); };
	});
</script>

{#if route && result}
	{@const [label, color] = badges[result.networkType ?? 'unknown'] ?? badges.unknown}
	{@const ipv6 = result.ip.includes(':')}
	<div class="mt-3.5 min-w-0" data-home-exit="">
		<button type="button" data-slot="surface-button" aria-label={homeExit.masked ? '显示出口 IP' : '隐藏出口 IP'}
			class="-my-1.5 flex min-h-11 w-full items-center gap-2 rounded-lg text-left active:opacity-70 focus-visible:outline-m-blue"
			onclick={() => homeExit.toggleMask()}>
			<span class="font-num tnum min-w-0 font-semibold tracking-tight text-m-text {ipv6 && !homeExit.masked
				? 'break-all text-[15px] leading-5'
				: result.ip.length > 13 ? 'text-[clamp(16px,5vw,21px)] leading-7' : 'text-[clamp(17px,5.8vw,23px)] leading-7'}">
				{homeExit.masked ? '••••••••' : result.ip}
			</span>
			{#if homeExit.masked}
				<EyeOff size={17} class="flex-none text-m-muted" aria-hidden="true" />
			{:else}
				<Eye size={17} class="flex-none text-m-muted" aria-hidden="true" />
			{/if}
		</button>
		<div class="mt-1 truncate text-[12px] leading-[17px] text-m-sub">
			{[location(result), result.org || result.isp].filter(Boolean).join(' · ') || '归属地未知'}
		</div>
		<div class="mt-2 flex flex-wrap gap-1.5 text-[11px] leading-[18px] font-medium">
			<span class="rounded-md px-1.5 {color}">{label}</span>
			<span class="rounded-md bg-m-fill px-1.5 text-m-sub">{ipv6 ? 'IPv6' : 'IPv4'}</span>
		</div>
	</div>
{:else}
	<p class="mt-2 text-[13px] leading-5 text-m-sub">
		{!mobileApp.isConnected ? '连接后显示出口信息' : !homeExit.enabled ? '出口 IP 检测已关闭' : !route || failed ? '出口信息暂不可用' : '正在检测出口 IP…'}
	</p>
{/if}
