<script lang="ts">
	import { Button } from '$lib/components/ui/button';
	import { onMount } from 'svelte';
	import { Check } from '@lucide/svelte';
	import { RadioGroup } from 'bits-ui';
	import { androidKernel, type CaptureMode, type CaptureSettings } from '$lib/services/android-kernel';

	const modes = [
		{ value: 'auto', label: '智能接管（推荐）', hint: 'TUN + HTTP' },
		{ value: 'tun', label: '仅 TUN', hint: '' },
		{ value: 'http', label: '仅 HTTP（兼容模式）', hint: '' },
	] as const;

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
	<p class="mb-3 text-[13px] text-m-sub">默认设置已针对 Android 自动优化，通常无需调整。</p>
	<p class="text-[16px] text-m-text">流量接管方式</p>
	{#if error}
		<Button variant="link" type="button" class="min-h-11 text-m-red-text" onclick={() => update()}>未确认设置，点此重新读取</Button>
	{:else if settings?.supported}
		<RadioGroup.Root
			aria-label="流量接管方式"
			disabled={busy}
			bind:value={() => settings?.mode ?? '', (value) => {
				const mode = modes.find((item) => item.value === value);
				if (mode && mode.value !== settings?.mode) void update(mode.value);
			}}
		>
			{#each modes as mode (mode.value)}
				<RadioGroup.Item
					value={mode.value}
					class="flex min-h-11 w-full items-center gap-2 text-left text-[15px] text-m-text focus-visible:outline-m-blue"
				>
					<span class="flex-1">{mode.label}</span>
					{#if mode.hint}<span class="text-[13px] text-m-sub">{mode.hint}</span>{/if}
					<span class="size-5 text-m-blue-text">
						{#if settings.mode === mode.value}<Check size={20} aria-hidden="true" />{/if}
					</span>
				</RadioGroup.Item>
			{/each}
		</RadioGroup.Root>
		<p class="text-[13px] text-m-sub">
			下次连接生效。{#if settings.mode === 'http'}仅接管遵循系统代理的应用，其他流量不经过 TUN。{/if}
		</p>
	{:else if settings}
		<p class="mt-1 text-[13px] text-m-sub">当前系统仅使用 TUN，HTTP 代理需要 Android 10 或更高版本。</p>
	{:else}
		<p class="mt-1 text-[13px] text-m-sub">正在读取…</p>
	{/if}
</div>
