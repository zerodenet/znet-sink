<script lang="ts">
	import type { ProxyDnsPreference } from '$lib/types/domain';
	import DnsPreferenceSelect from './DnsPreferenceSelect.svelte';
	import { ClipboardPaste } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Switch } from '$lib/components/ui/switch';
	import { maskSubscriptionUrl } from '$lib/features/mobile-v2/helpers';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { detectMobileImportSourceFormat } from '$lib/features/mobile-v2/qr-scanner';
	import { formatMobileErrorMessage, mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { readTextFromClipboard } from '$lib/services/clipboard';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	let clipText = $state(mobileApp.clipboardSample);
	let preserveRules = $state(mobileNav.currentRoute?.params?.preserveRules !== '0');
	const requestedDns = mobileNav.currentRoute?.params?.dnsPreference;
	let dnsPreference = $state<ProxyDnsPreference>(
		requestedDns === 'use-client' || requestedDns === 'use-profile' ? requestedDns : 'auto',
	);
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
		reading = true;
		try {
			const result = await readTextFromClipboard();
			if (result.status === 'empty') {
				clipText = '';
				readError = '剪贴板为空，请先复制订阅链接或配置内容。';
				mobileApp.showToast('剪贴板为空');
				return;
			}
			if (result.status === 'unsupported') {
				readError = '当前环境不支持自动读取剪贴板，请改用「订阅链接」页面长按输入框粘贴或文件导入。';
				mobileApp.showToast('请改用手动粘贴或文件导入');
				return;
			}
			if (result.status === 'denied') {
				readError =
					result.reason === 'clipboard-too-large'
						? '剪贴板内容过大，请改用本地文件导入。'
						: '系统限制了剪贴板读取，请前往「订阅链接」页面长按输入框粘贴。';
				mobileApp.showToast(
					result.reason === 'clipboard-too-large'
						? '剪贴板内容过大，请改用文件导入'
						: '系统限制剪贴板读取，请长按输入框粘贴',
				);
				return;
			}
			clipText = result.text.trim();
			const nextDetected = detectMobileImportSourceFormat(clipText);
			if (!clipText) {
				readError = '剪贴板为空，请先复制订阅链接或配置内容。';
				mobileApp.showToast('剪贴板为空');
			} else if (!nextDetected?.valid) {
				readError = '剪贴板中未发现有效的订阅链接、节点链接、Base64、Clash YAML、sing-box、Surge 或 Zero JSON。';
				mobileApp.showToast('未发现有效配置内容');
			} else {
				mobileApp.showToast('已识别剪贴板配置内容');
			}
		} catch (err) {
			if (import.meta.env.DEV) {
				console.debug('[import-clipboard] read failed', err instanceof Error ? err.name : 'unknown');
			}
			readError = '读取剪贴板失败，请前往「订阅链接」页面长按输入框粘贴。';
			mobileApp.showToast('读取剪贴板失败', { tone: 'error' });
		} finally {
			reading = false;
		}
	}

	async function handleImport() {
		if (!canImport) return;
		readError = null;
		importing = true;
		try {
			if (detectedUrl) {
				await mobileApp.importSubscriptionLink(detectedUrl, undefined, {
					preserveRules,
					dnsPreference,
				});
			} else if (detectedRawConfig) {
				await mobileApp.importLocalConfig(detectedRawConfig, '剪贴板配置', {
					preserveRules,
					dnsPreference,
				});
			}
		} catch (err) {
			if (import.meta.env.DEV) {
				console.debug('[import-clipboard] import failed', err instanceof Error ? err.name : 'unknown');
			}
			readError = formatMobileErrorMessage(err, '导入剪贴板配置失败，请检查内容后重试。');
			mobileApp.showToast('导入失败', { tone: 'error' });
		} finally {
			importing = false;
		}
	}
</script>

<div class="flex min-h-0 flex-1 flex-col bg-m-bg">
	{#snippet importBtn()}
		<button
			data-slot="surface-button"
			type="button"
			disabled={!canImport}
			class="flex min-h-11 min-w-11 items-center justify-center rounded-full px-3 text-[16px] leading-[22px] font-medium text-m-blue-text active:opacity-70 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
			onclick={() => void handleImport()}
		>
			{importing ? '导入中' : '导入'}
		</button>
	{/snippet}

	<MobileSubHeader title="从剪贴板" right={importBtn} />

	<div class="min-h-0 flex-1 overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<Card variant="mobile" class="mx-4 mb-3 p-4">
			<div class="mb-2 text-[13px] leading-[18px] font-normal text-m-sub">
				{detected?.valid ? `已识别：${detected.label}` : '剪贴板内容'}
			</div>
			{#if detectedUrl}
				<p class="break-all font-mono text-[13px] leading-[18px] font-normal text-m-text">
					{maskSubscriptionUrl(detectedUrl)}
				</p>
			{:else if detectedRawConfig}
				<pre class="max-h-36 overflow-auto rounded-xl bg-m-bg p-2.5 font-mono text-[12px] leading-[17px] whitespace-pre-wrap break-all text-m-body">{detectedRawConfig.slice(0, 400)}</pre>
			{:else}
				<p class="text-[14px] leading-[20px] font-normal text-m-muted">
					剪贴板中未发现有效订阅链接、节点链接、Base64、Clash YAML、sing-box、Surge 或 Zero JSON
				</p>
			{/if}

			{#if readError}
				<p class="mt-2.5 text-[12px] leading-[17px] font-medium text-m-red-text" role="alert">
					{readError}
				</p>
			{/if}
		</Card>

		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3">
			<div class="m-divider-row flex min-h-[60px] items-center justify-between gap-3 px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal text-m-text">保留配置自带分流规则</div>
					<div class="text-[13px] leading-[18px] font-normal text-m-sub">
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
			<div class="m-divider-row flex min-h-[60px] items-center justify-between gap-3 px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal text-m-text">DNS 来源</div>
					<div class="text-[13px] leading-[18px] font-normal text-m-sub">
						自动模式下，已自定义的客户端 DNS 优先
					</div>
				</div>
				<DnsPreferenceSelect bind:value={dnsPreference} disabled={importing} />
			</div>
		</Card>

		<div class="mx-4 flex flex-col gap-3">
			<button
				data-slot="surface-button"
				type="button"
				disabled={reading}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
				onclick={() => void handleReadClipboard()}
			>
				<ClipboardPaste size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>{reading ? '正在读取…' : '重新读取剪贴板'}</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={!canImport}
				class="flex h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
				onclick={() => void handleImport()}
			>
				{importing ? '正在导入…' : '导入配置'}
			</button>
		</div>

		{#if !hasValidContent}
			<p class="px-8 pt-2.5 text-[12px] leading-[17px] font-normal text-m-muted">
				复制 HTTP/HTTPS 订阅链接、节点链接、Base64、Clash YAML、sing-box、Surge 或 Zero JSON 后，点击上方按钮读取系统剪贴板。
			</p>
		{/if}
	</div>
</div>
