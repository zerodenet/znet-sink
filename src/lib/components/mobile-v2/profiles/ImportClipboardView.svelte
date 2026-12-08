<script lang="ts">
	import { ChevronLeft, ClipboardPaste } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Switch } from '$lib/components/ui/switch';
	import { maskSubscriptionUrl } from '$lib/features/mobile-v2/helpers';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { detectMobileImportSourceFormat } from '$lib/features/mobile-v2/qr-scanner';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';

	let clipText = $state(mobileApp.clipboardSample);
	let preserveRules = $state(mobileNav.currentRoute?.params?.preserveRules !== '0');
	let preferProfileDns = $state(mobileNav.currentRoute?.params?.preferProfileDns === '1');
	let reading = $state(false);
	let importing = $state(false);
	let readError = $state<string | null>(null);

	const detected = $derived(detectMobileImportSourceFormat(clipText));
	const detectedUrl = $derived(detected?.valid && detected.kind === 'url' ? clipText.trim() : '');
	const detectedRawConfig = $derived(
		detected?.valid && detected.kind !== 'url' ? clipText.trim() : '',
	);

	const hasValidContent = $derived(Boolean(detected?.valid));
	const canImport = $derived(hasValidContent && !importing);

	async function handleReadClipboard() {
		if (reading) return;
		readError = null;
		if (typeof navigator === 'undefined' || !navigator.clipboard?.readText) {
			readError = '当前环境不支持读取系统剪贴板，请改用手动粘贴或文件导入。';
			mobileApp.showToast('当前环境不支持读取系统剪贴板');
			return;
		}
		reading = true;
		try {
			const raw = await navigator.clipboard.readText();
			clipText = raw.trim();
			const nextDetected = detectMobileImportSourceFormat(clipText);
			if (!clipText) {
				readError = '系统剪贴板为空，请先复制订阅链接或配置内容。';
				mobileApp.showToast('系统剪贴板为空');
			} else if (!nextDetected?.valid) {
				readError = '剪贴板中未发现有效的订阅链接、节点链接、Base64、Clash YAML、sing-box、Surge 或 Zero JSON。';
				mobileApp.showToast('未发现有效配置内容');
			} else {
				mobileApp.showToast('已识别剪贴板配置内容');
			}
		} catch {
			readError = '无法读取系统剪贴板，请检查系统剪贴板读取权限后重试。';
			mobileApp.showToast('无法读取系统剪贴板，请检查权限');
		} finally {
			reading = false;
		}
	}

	async function handleImport() {
		if (!canImport) return;
		importing = true;
		try {
			if (detectedUrl) {
				await mobileApp.importSubscriptionLink(detectedUrl, undefined, {
					preserveRules,
					preferProfileDns,
				});
			} else if (detectedRawConfig) {
				await mobileApp.importLocalConfig(detectedRawConfig, '剪贴板配置', {
					preserveRules,
					preferProfileDns,
				});
			}
		} finally {
			importing = false;
		}
	}
</script>

<div class="flex min-h-0 flex-1 flex-col bg-m-bg">
	<header class="relative flex min-h-[56px] flex-none items-center justify-between bg-m-bg px-4 pt-2 pb-2.5">
		<button
			data-slot="surface-button"
			type="button"
			aria-label="返回"
			class="z-10 grid size-11 flex-none place-items-center rounded-full bg-m-card text-m-blue shadow-[0_1px_2px_rgba(0,0,0,0.05)] active:scale-95 m-dark:shadow-none m-dark:ring-1 m-dark:ring-m-edge m-orange:shadow-(--m-card-shadow) m-pink:shadow-(--m-card-shadow) m-lavender:shadow-(--m-card-shadow)"
			onclick={() => mobileNav.back()}
		>
			<ChevronLeft size={20} strokeWidth={1.75} aria-hidden="true" />
		</button>

		<h1 class="pointer-events-none absolute inset-x-16 truncate text-center text-[17px] leading-[1.25] font-semibold m-android:font-bold tracking-[-0.015em] text-m-text">
			从剪贴板
		</h1>

		<button
			data-slot="surface-button"
			type="button"
			disabled={!canImport}
			class="z-10 flex min-h-11 min-w-11 items-center justify-center rounded-full px-3 text-[16px] font-semibold text-m-blue active:opacity-70 disabled:cursor-not-allowed disabled:opacity-45"
			onclick={() => void handleImport()}
		>
			{importing ? '导入中' : '导入'}
		</button>
	</header>

	<div class="min-h-0 flex-1 overflow-y-auto pt-1 pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		<Card variant="mobile" class="mx-4 mb-3 rounded-2xl p-4">
			<div class="mb-2 text-[13px] leading-[1.3] font-medium tracking-[0.01em] text-m-muted">
				{detected?.valid ? `已识别：${detected.label}` : '剪贴板内容'}
			</div>
			{#if detectedUrl}
				<p class="break-all font-mono text-[13px] leading-[1.45] font-normal text-m-text">
					{maskSubscriptionUrl(detectedUrl)}
				</p>
			{:else if detectedRawConfig}
				<pre class="max-h-36 overflow-auto rounded-xl bg-m-bg p-2.5 font-mono text-[12px] leading-[1.45] whitespace-pre-wrap break-all text-m-body">{detectedRawConfig.slice(0, 400)}</pre>
			{:else}
				<p class="text-[14px] leading-[1.45] font-normal text-m-muted">
					剪贴板中未发现有效订阅链接、节点链接、Base64、Clash YAML、sing-box、Surge 或 Zero JSON
				</p>
			{/if}

			{#if readError}
				<p class="mt-2.5 text-[12px] leading-[1.45] font-medium text-m-red" role="alert">
					{readError}
				</p>
			{/if}
		</Card>

		<Card variant="mobile" class="mx-4 mb-3 rounded-2xl">
			<div class="flex min-h-[52px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[15px] leading-[21px] font-normal text-m-text">保留配置自带分流规则</div>
					<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
						关闭则改用客户端默认规则
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="保留配置自带分流规则"
					bind:checked={preserveRules}
					disabled={importing}
				/>
			</div>
			<div class="flex min-h-[52px] items-center justify-between gap-3 px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[15px] leading-[21px] font-normal text-m-text">优先使用配置自带 DNS</div>
					<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
						开启后优先使用配置里的 DNS
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="优先使用配置自带 DNS"
					bind:checked={preferProfileDns}
					disabled={importing}
				/>
			</div>
		</Card>

		<div class="mx-4 flex flex-col gap-2.5">
			<button
				data-slot="surface-button"
				type="button"
				disabled={reading}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-xl bg-m-card text-[16px] font-semibold text-m-blue shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => void handleReadClipboard()}
			>
				<ClipboardPaste size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>{reading ? '正在读取…' : '重新读取剪贴板'}</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={!canImport}
				class="flex h-[50px] w-full items-center justify-center rounded-[14px] bg-m-accent-solid text-[16px] font-semibold m-android:font-bold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => void handleImport()}
			>
				{importing ? '正在导入…' : '导入配置'}
			</button>
		</div>

		{#if !hasValidContent}
			<p class="px-7 pt-2.5 text-[12px] leading-[1.45] font-normal text-m-muted">
				复制 HTTP/HTTPS 订阅链接、节点链接、Base64、Clash YAML、sing-box、Surge 或 Zero JSON 后，点击上方按钮读取系统剪贴板。
			</p>
		{/if}
	</div>
</div>
