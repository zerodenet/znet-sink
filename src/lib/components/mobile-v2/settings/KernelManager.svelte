<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import { onMount } from 'svelte';
	import { Card } from '$lib/components/ui/card';
	import type { ReleaseBrowserState } from '$lib/features/mobile/release-browser';
	import { androidKernel, type KernelStatus } from '$lib/services/android-kernel';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';

	let { catalog, check }: { catalog: ReleaseBrowserState; check: () => Promise<void> } = $props();
	let status = $state<KernelStatus>();
	let busy = $state('');
	let message = $state('');
	const release = $derived(catalog.catalogCurrent && catalog.phase === 'ready'
		? catalog.catalog?.releases.find((item) => item.androidAssets?.length) : undefined);
	const asset = $derived(release?.androidAssets?.[0]);
	const action = 'min-h-11 shrink-0 px-0 text-[15px] text-m-blue-text disabled:text-m-disabled-fg';
	let pendingRefresh = false;

	async function refresh(source?: string) {
		if (busy) {
			if (!source) pendingRefresh = true;
			return;
		}
		busy = source ? '正在切换…' : '正在检测…';
		message = '';
		const wasConnected = mobileApp.isConnected;
		try {
			if (source && wasConnected && !await mobileApp.togglePower()) {
				throw new Error('stop-unconfirmed');
			}
			status = await androidKernel.status(source);
			if (!status?.version || !status.path) throw new Error('load-unconfirmed');
			if (source && source === status.source) {
				message = '切换成功';
				if (wasConnected) {
					message = await mobileApp.togglePower(true) ? '已切换并重新连接' : '已切换，请在首页重新连接';
				}
			} else if (source) {
				message = '未能启用所选内核，请核对当前状态';
			}
		} catch {
			status = undefined;
			message = '无法确认内核状态，请重新检测';
		} finally {
			busy = '';
			if (pendingRefresh) { pendingRefresh = false; void refresh(); }
		}
	}

	async function install() {
		if (!asset || busy) return;
		busy = '正在下载并校验…';
		message = '';
		try {
			const result = await androidKernel.install(catalog.channel, asset);
			message = result.installer === 'permission'
				? '请允许安装此来源的应用，返回后再点下载安装'
				: '请在系统安装器中确认，安装后可切换到插件内核';
		} catch {
			message = '未能打开安装器，请检查网络、签名及安装权限';
		} finally {
			busy = '';
			if (pendingRefresh) { pendingRefresh = false; void refresh(); }
		}
	}

	onMount(() => {
		const resume = () => { if (!document.hidden) void refresh(); };
		resume();
		document.addEventListener('visibilitychange', resume);
		window.addEventListener('focus', resume);
		return () => {
			document.removeEventListener('visibilitychange', resume);
			window.removeEventListener('focus', resume);
		};
	});
</script>

<Card variant="mobile" class="m-divider-list mx-4 mb-0">
	<div class="m-divider-row px-4 py-3" aria-live="polite">
		<div class="flex items-center justify-between gap-3">
			<p class="text-[16px] text-m-text">{status ? status.source === 'bundled' ? '内置内核' : '插件内核' : 'Zero Core'}</p>
			<Button variant="link" type="button" class={action} disabled={!!busy} onclick={() => refresh()}>重新检测</Button>
		</div>
		{#if status}
			<p class="break-all text-[14px] text-m-sub">已加载 v{status.version} · PID {status.pid}</p>
			<p class="mt-1 break-all font-mono text-[12px] text-m-muted">{status.path}</p>
			{#if status.warning}<p role="alert" class="mt-2 text-[14px] text-m-red-text">{status.warning}</p>{/if}
		{/if}
		{#if busy || message}<p class="mt-2 text-[14px] text-m-sub">{busy || message}</p>{/if}
	</div>
	{#if status}
		<div class="m-divider-row px-4 py-3">
			{#if status.plugin}
				<p class="break-all text-[14px] text-m-text">{status.plugin.id.slice(7)} · v{status.plugin.version}</p>
				<p class="mt-1 break-all text-[12px] text-m-sub">签名已核对 · {status.plugin.build}</p>
				<p class="mt-1 text-[13px] text-m-sub">切换会停止当前 VPN 并尝试重新连接。</p>
			{:else}
				<p class="text-[14px] text-m-sub">未发现可用的同签名插件</p>
			{/if}
			{#if status.source !== 'bundled'}
				<Button variant="link" type="button" class={action} disabled={!!busy || mobileApp.isBusy} onclick={() => refresh('bundled')}>切回内置内核</Button>
			{:else if status.plugin}
				<Button variant="link" type="button" class={action} disabled={!!busy || mobileApp.isBusy} onclick={() => refresh(status?.plugin?.id)}>切换到插件内核</Button>
			{/if}
		</div>
	{/if}
	<div class="m-divider-row px-4 py-3">
		<Button variant="link" type="button" class={action} disabled={!!busy || catalog.phase === 'checking'} onclick={check}>
			{catalog.phase === 'checking' ? '正在检查…' : '检查插件更新'}
		</Button>
		{#if asset && release}
			<p class="break-all text-[13px] text-m-sub">{asset.name} · v{release.version}</p>
			<Button variant="link" type="button" class={action} disabled={!!busy} onclick={install}>下载安装插件</Button>
		{:else if catalog.phase === 'ready'}
			<p class="text-[13px] text-m-sub">当前渠道暂无匹配此设备的插件 APK</p>
		{:else if catalog.phase === 'error'}
			<p role="alert" class="text-[13px] text-m-red-text">插件目录读取失败，请重试</p>
		{/if}
	</div>
</Card>
