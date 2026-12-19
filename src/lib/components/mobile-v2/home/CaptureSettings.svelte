<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import { onMount } from 'svelte';
	import { Switch } from '$lib/components/ui/switch';
	import { androidKernel, type CaptureMode, type CaptureSettings } from '$lib/services/android-kernel';

	let settings = $state<CaptureSettings>();
	let busy = $state(false);
	let error = $state(false);

	async function update(mode?: CaptureMode) {
		if (busy) return;
		busy = true;
		error = false;
		try {
			settings = await androidKernel.capture(mode);
			if (!settings || (mode && settings.mode !== mode)) error = true;
		} catch {
			error = true;
		} finally {
			busy = false;
		}
	}
	onMount(() => { void update(); });
</script>

<div class="m-divider-row px-4 py-3">
	<p class="text-[16px] text-m-text">VPN 接管方式</p>
	<p class="mt-1 text-[13px] text-m-sub">下次连接生效。默认使用 TUN，Android 10 及以上同时附带 HTTP 代理。</p>
	{#if error}
		<Button variant="link" type="button" class="min-h-11 text-m-red-text" onclick={() => update()}>未确认设置，点此重新读取</Button>
	{/if}
	{#if settings?.supported}
		<div class="mt-2 flex min-h-11 items-center justify-between gap-3">
			<span class="text-[15px] text-m-text">附带系统 HTTP 代理</span>
			<Switch size="ios" aria-label="附带系统 HTTP 代理" disabled={busy || settings.mode === 'http'}
				bind:checked={() => settings?.mode !== 'tun', (v) => void update(v ? 'auto' : 'tun')} />
		</div>
		<div class="flex min-h-11 items-center justify-between gap-3">
			<span class="text-[15px] text-m-text">仅 HTTP 代理兼容模式</span>
			<Switch size="ios" aria-label="仅 HTTP 代理兼容模式" disabled={busy}
				bind:checked={() => settings?.mode === 'http', (v) => void update(v ? 'http' : 'auto')} />
		</div>
		{#if settings.mode === 'http'}
			<p class="text-[13px] text-m-sub">仅接管遵循系统代理的应用，其他流量不经过 TUN。</p>
		{/if}
	{/if}
</div>
