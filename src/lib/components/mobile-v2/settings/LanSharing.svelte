<script lang="ts">
	import { onMount } from 'svelte';
	import { Wifi } from '@lucide/svelte';
	import { Button } from '$lib/components/ui/button';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import { androidKernel } from '$lib/services/android-kernel';
	import {
		DEFAULT_LOCAL_PROXY_HOST,
		DEFAULT_LOCAL_PROXY_PORT,
		mobileApp,
		validateLocalProxyEndpoint,
	} from '$lib/features/mobile-v2/state.svelte';

	let loaded = $state(false);
	let busy = $state(false);
	let error = $state('');
	let draft = $state<string | null>(null);
	let address = $state<string | null>(null);
	let reading = $state(false);
	const host = $derived(mobileApp.localProxyHost);
	const enabled = $derived(loaded && !/^(?:127\.|localhost$|::1$)/.test(host));
	const port = $derived(draft ?? String(mobileApp.mixedPort));
	const parsed = $derived(validateLocalProxyEndpoint(DEFAULT_LOCAL_PROXY_HOST, port));
	const changed = $derived(parsed.ok && parsed.port !== mobileApp.mixedPort);
	const android = $derived(mobileApp.platform?.platform === 'android');

	async function load() {
		error = '';
		const result = await mobileApp.loadAuthoritativeProfileSettings();
		loaded = result.ok;
		if (!result.ok) error = result.error;
	}
	onMount(() => { void load(); });

	$effect(() => {
		if (!enabled || !android) return;
		let active = true;
		let seq = 0;
		async function refresh() {
			if (document.hidden) return;
			const request = ++seq;
			reading = true;
			address = null;
			try {
				const result = await androidKernel.lanAddress();
				if (active && seq === request) address = result.address;
			} catch {
				if (active && seq === request) address = null;
			} finally {
				if (active && seq === request) reading = false;
			}
		}
		void refresh();
		document.addEventListener('visibilitychange', refresh);
		const timer = window.setInterval(refresh, 15000);
		return () => {
			active = false;
			document.removeEventListener('visibilitychange', refresh);
			window.clearInterval(timer);
		};
	});

	async function save(patch: { host?: string; port?: number }) {
		if (!loaded || busy) return;
		busy = true;
		error = '';
		try {
			if (await mobileApp.saveLocalProxySettings(patch)) {
				draft = null;
			} else {
				const failure = mobileApp.lastActionError || '未能确认共享设置，请检查后重试';
				await load();
				if (loaded) error = failure;
			}
		} finally {
			busy = false;
		}
	}
</script>

<Card variant="mobile" class="m-divider-list mx-4 mt-5 flex-none">
	<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-3">
		<span class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-green text-m-tile-fg" aria-hidden="true">
			<Wifi size={18} strokeWidth={1.75} />
		</span>
		<div class="min-w-0 flex-1">
			<p class="text-[16px] leading-[22px] text-m-text">允许局域网设备共享</p>
			<p class="text-[13px] leading-[18px] text-m-sub">仅在可信网络开启，其他设备无需密码即可使用</p>
		</div>
		<Switch
			size="ios"
			aria-label="允许局域网设备共享"
			disabled={!loaded || busy}
			bind:checked={() => enabled, (v) => void save({ host: v ? '0.0.0.0' : DEFAULT_LOCAL_PROXY_HOST })}
		/>
	</div>
	{#if enabled}
		<form class="m-divider-row px-4 py-3" onsubmit={(event) => {
			event.preventDefault();
			if (parsed.ok && changed) void save({ port: parsed.port });
		}}>
			<div class="flex flex-wrap justify-between gap-2 text-[15px] text-m-text">
				<span>本机地址</span>
				<span class="font-num tnum select-text" role="status">
					{!android ? '请在 Wi-Fi 设置中查看' : reading ? '正在读取…' : address || '请检查 Wi-Fi 连接'}
				</span>
			</div>
			<div class="mt-2 flex items-center gap-3">
				<label for="sharing-port" class="flex-1 text-[15px] text-m-text">端口</label>
				<Input data-mobile-theme-bridge id="sharing-port" type="text" inputmode="numeric" autocomplete="off"
					class="min-h-10 w-24 font-num tnum text-right text-base" value={port} disabled={busy}
					oninput={(event) => { draft = event.currentTarget.value; error = ''; }}
					aria-invalid={!parsed.ok} aria-describedby="sharing-hint" />
				<Button type="submit" variant="link" disabled={busy || !changed} class="min-h-11 px-1 text-m-blue-text">保存</Button>
			</div>
			<p id="sharing-hint" class="mt-1 text-[13px] leading-[18px] {parsed.ok ? 'text-m-sub' : 'text-m-red-text'}">
				{!parsed.ok ? '请输入 1 到 65535 之间的整数' : '连接 VPN 后，在其他设备的代理设置中填写本机地址和端口。支持 HTTP 和 SOCKS。'}
			</p>
			{#if port !== String(DEFAULT_LOCAL_PROXY_PORT)}
				<Button type="button" variant="link" class="min-h-11 px-0 text-m-blue-text" disabled={busy}
					onclick={() => mobileApp.mixedPort === DEFAULT_LOCAL_PROXY_PORT ? draft = null : void save({ port: DEFAULT_LOCAL_PROXY_PORT })}>
					恢复默认端口
				</Button>
			{/if}
		</form>
	{/if}
	{#if error}
		<div role="alert" class="px-4 pb-3 text-[13px] text-m-red-text">
			{error}
			{#if !loaded}<Button type="button" variant="link" onclick={load}>重新读取</Button>{/if}
		</div>
	{/if}
</Card>
