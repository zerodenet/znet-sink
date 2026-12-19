<script lang="ts">
	import MobileDisclosure from '../shared/MobileDisclosure.svelte';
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
			<p class="min-w-0 text-[16px] font-medium text-m-text">
				Zero Core
				{#if status}
					<span class="block break-all text-[14px] font-normal text-m-sub">v{status.version?.replace(/^v/, '')}</span>
				{/if}
			</p>
			{#if status}
				<span class="shrink-0 rounded-[var(--m-r-tag)] bg-m-blue-soft px-2 py-1 text-[13px] text-m-blue-text">
					{status.source === 'bundled' ? '内置' : '独立插件'}
				</span>
			{/if}
		</div>
		{#if status?.warning}
			<p role="alert" class="mt-2 text-[14px] text-m-red-text">插件不可用，请查看技术诊断详情。</p>
		{/if}
		{#if busy || message}<p class="mt-2 text-[14px] text-m-sub">{busy || message}</p>{/if}
		{#if !status && !busy}
			<Button variant="link" type="button" class={action} onclick={() => refresh()}>重新检测</Button>
		{/if}
	</div>
	{#if status && (status.plugin || status.source !== 'bundled')}
		<div class="m-divider-row px-4 py-2">
			{#if status.source !== 'bundled'}
				<Button variant="link" type="button" class={action} disabled={!!busy || mobileApp.isBusy} onclick={() => refresh('bundled')}>切回内置内核</Button>
			{:else}
				<Button variant="link" type="button" class={action} disabled={!!busy || mobileApp.isBusy} onclick={() => refresh(status?.plugin?.id)}>切换到插件内核</Button>
			{/if}
			<p class="mb-1 text-[13px] text-m-sub">切换内核会断开 VPN 并尝试重连。若未恢复，请回到首页重新连接。</p>
		</div>
	{/if}
	<div class="m-divider-row flex flex-wrap items-center justify-between gap-x-3 px-4 py-1">
		<Button variant="link" type="button" class={action} disabled={!!busy || catalog.phase === 'checking'} onclick={check}>
			{catalog.phase === 'checking' ? '正在检查…' : '检查内核更新'}
		</Button>
		{#if asset && release}
			<Button variant="link" type="button" class={action} disabled={!!busy} onclick={install}>下载安装插件</Button>
			<p class="mb-2 w-full break-all text-[13px] text-m-sub">可用插件 v{release.version}</p>
		{:else if catalog.phase === 'ready'}
			<p class="mb-2 w-full text-[13px] text-m-sub">暂无适合此设备的插件</p>
		{:else if catalog.phase === 'error'}
			<p role="alert" class="mb-2 w-full text-[13px] text-m-red-text">检查失败，请重试</p>
		{/if}
	</div>
	{#if status}
		<MobileDisclosure title="技术诊断详情">
			<div class="m-divider-row px-4 pt-3 pb-1 text-[13px] text-m-sub">
				<dl class="grid min-w-0 grid-cols-[auto_minmax(0,1fr)] gap-x-3 gap-y-2 [&_dd]:select-text [&_dd]:break-all [&_dd]:text-m-text">
					<dt>VPN 进程</dt><dd>:vpn · PID {status.pid}</dd>
					<dt>加载路径</dt><dd>{status.path}</dd>
					<dt>当前来源</dt><dd>{status.source}</dd>
					{#if status.plugin}
						<dt>插件包名</dt><dd>{status.plugin.id.replace(/^plugin:/, '')}</dd>
						<dt>插件版本</dt><dd>{status.plugin.version}</dd>
						<dt>构建标识</dt><dd>{status.plugin.build}</dd>
						<dt>签名校验</dt><dd>通过，与主应用证书一致</dd>
					{:else}
						<dt>签名校验</dt><dd>未发现通过校验的插件</dd>
					{/if}
					{#if asset}<dt>更新文件</dt><dd>{asset.name}</dd>{/if}
				</dl>
				{#if status.warning}<p class="mt-2 text-m-red-text">{status.warning}</p>{/if}
				<Button variant="link" type="button" class={action} disabled={!!busy} onclick={() => refresh()}>重新检测</Button>
			</div>
		</MobileDisclosure>
	{/if}
</Card>
