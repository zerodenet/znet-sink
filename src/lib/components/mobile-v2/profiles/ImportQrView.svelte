<script lang="ts">
	import { onMount } from 'svelte';
	import { ClipboardPaste, FileText, Link2, Plus, QrCode, ScanLine } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { setPendingImportDraft } from '$lib/features/mobile-v2/import-draft';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { detectMobileImportSourceFormat } from '$lib/features/mobile-v2/qr-scanner';
	import { formatMobileErrorMessage, mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import QrScanSheet from './QrScanSheet.svelte';

	let qrScanOpen = $state(false);
	let importing = $state(false);
	let scanError = $state<string | null>(null);

	async function handleQrDetected(text: string) {
		if (importing) return;
		scanError = null;
		const trimmed = text.trim();
		if (!trimmed) return;

		const detected = detectMobileImportSourceFormat(trimmed);
		if (!detected?.valid) {
			const draftId = setPendingImportDraft(trimmed);
			mobileNav.replace('import-link', { draftId });
			return;
		}

		importing = true;
		try {
			const ok =
				detected.kind === 'url'
					? await mobileApp.importSubscriptionLink(trimmed)
					: await mobileApp.importLocalConfig(trimmed, '扫码配置');
			if (!ok) {
				scanError = mobileApp.lastActionError || '扫码导入失败，请检查二维码内容或网络后重试。';
			}
		} catch (err) {
			if (import.meta.env.DEV) {
				console.debug('[import-qr] import failed', err instanceof Error ? err.name : 'unknown');
			}
			scanError = formatMobileErrorMessage(err, '扫码导入失败，请检查二维码内容或网络后重试。');
		} finally {
			importing = false;
		}
	}

	onMount(() => {
		qrScanOpen = true;
	});
</script>

<div class="flex min-h-0 flex-1 flex-col bg-m-bg">
	<MobileSubHeader title="扫描二维码" />

	<div class="min-h-0 flex-1 overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<Card variant="mobile" class="mx-4 mb-3 items-center px-6 py-7 text-center">
			<span
				class="mb-3 grid size-14 place-items-center rounded-2xl bg-m-blue-soft text-m-blue"
				aria-hidden="true"
			>
				<QrCode size={24} strokeWidth={1.75} />
			</span>

			<p class="text-[16px] leading-[22px] font-medium text-m-text">
				扫码导入订阅或节点配置
			</p>
			<p class="mt-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
				识别成功后将自动按订阅链接、节点链接、Clash YAML、sing-box、Surge 或 Base64 校验并导入。
			</p>

			{#if scanError}
				<p
					role="alert"
					class="mt-3 w-full rounded-xl bg-m-red-soft px-3.5 py-2.5 text-left text-[12px] leading-[17px] font-medium text-m-red-text"
				>
					{scanError}
				</p>
			{/if}
		</Card>

		<div class="mx-4 flex flex-col gap-3">
			<button
				data-slot="surface-button"
				type="button"
				disabled={importing}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
				onclick={() => {
					scanError = null;
					qrScanOpen = true;
				}}
			>
				<ScanLine size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>{importing ? '正在导入扫码结果…' : '开始扫码'}</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importing}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
				onclick={() => mobileNav.replace('import-link')}
			>
				<Link2 size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>粘贴订阅链接或配置</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importing}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
				onclick={() => mobileNav.replace('import-clipboard')}
			>
				<ClipboardPaste size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>从剪贴板导入</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importing}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
				onclick={() => mobileNav.replace('import-file')}
			>
				<FileText size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>从本地文件导入</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importing}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
				onclick={() => mobileNav.openProfiles({ openAdd: true, tab: 'remote' })}
			>
				<Plus size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>打开远程添加弹窗</span>
			</button>
		</div>
	</div>
</div>

<QrScanSheet
	bind:open={qrScanOpen}
	onDetected={(text) => void handleQrDetected(text)}
	fallbackActionLabel="改用粘贴链接或配置"
	onFallbackAction={() => mobileNav.replace('import-link')}
/>
