<script lang="ts">
	import { Eye, EyeOff } from '@lucide/svelte';
	import { homeExit } from '$lib/features/mobile-v2/home-exit.svelte';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';

	const modeLabels = { rule: '规则模式', global: '全局模式', direct: '直连模式' } as const;
	const mode = $derived(mobileApp.proxyMode ? modeLabels[mobileApp.proxyMode] : '模式未确认');
	const capture = $derived.by(() => {
		if (mobileApp.tunEnabled && mobileApp.systemProxyEnabled) return '系统代理 + TUN';
		if (mobileApp.tunEnabled) return 'TUN 已开启';
		if (mobileApp.systemProxyEnabled) return '系统代理';
		return null;
	});

	const route = $derived(mobileApp.platform?.platform === 'android' && mobileApp.isConnected && mobileApp.isLiveBackend && homeExit.enabled
		? JSON.stringify([mobileApp.runtimeContextRevision, mobileApp.activeProfile?.id,
			mobileApp.activeProfile?.revision, mobileApp.proxyMode, mobileApp.currentNode?.tag])
		: null);
	let failed = $state(false);
	let ip = $state('');
	$effect(() => {
		const key = route;
		ip = '';
		failed = false;
		if (!key) return;
		let active = true;
		const timer = window.setTimeout(async () => {
			try {
				const sample = await homeExit.read(key);
				if (active && route === key) {
					ip = sample;
					failed = !sample;
				}
			} catch {
				if (active && route === key) failed = true;
			}
		}, 400);
		return () => { active = false; window.clearTimeout(timer); };
	});
</script>

{#if route && ip}
	{@const ipv6 = ip.includes(':') && !homeExit.masked}
	<div class="mt-3 min-w-0" data-home-exit="">
		<button type="button" data-slot="surface-button" aria-label={homeExit.masked ? '显示出口 IP' : '隐藏出口 IP'}
			class="flex min-h-11 w-full items-center gap-2 rounded-lg text-left active:opacity-70 focus-visible:outline-m-blue {ipv6 ? 'my-0' : '-my-1.5'}"
			onclick={() => homeExit.toggleMask()}>
			<span data-exit-address="" class="min-w-0 font-semibold tracking-tight text-m-text [overflow-wrap:anywhere] {ipv6
				? 'font-mono text-[clamp(14px,3.85vw,16px)] leading-5 text-balance'
				: 'font-num tnum leading-7 ' + (ip.length > 13 ? 'text-[clamp(16px,5vw,21px)]' : 'text-[clamp(17px,5.8vw,23px)]')}">
				{#if homeExit.masked}
					••••••••
				{:else if ipv6}
					{#each ip.split(/(?<=:)(?!:)/) as part}{part}<wbr />{/each}
				{:else}
					{ip}
				{/if}
			</span>
			{#if homeExit.masked}
				<EyeOff size={17} class="flex-none text-m-muted" aria-hidden="true" />
			{:else}
				<Eye size={17} class="flex-none text-m-muted" aria-hidden="true" />
			{/if}
		</button>
	</div>
{:else}
	<p class="mt-2 text-[13px] leading-5 text-m-sub">
		{!mobileApp.isConnected ? '连接后显示出口 IP' : !homeExit.enabled ? '出口 IP 检测已关闭' : !route || failed ? '出口信息暂不可用' : '正在检测出口 IP…'}
	</p>
{/if}
{#if mobileApp.isConnected || !capture}
	<p data-home-capture="" class="mt-1 text-[13px] leading-[18px] text-m-sub">
		{mode} · <span class="inline-block whitespace-nowrap {capture ? '' : 'font-medium text-m-amber-text'}">{capture ?? '系统代理未开启'}</span>
	</p>
{/if}
