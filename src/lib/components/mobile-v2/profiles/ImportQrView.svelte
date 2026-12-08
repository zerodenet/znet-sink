<script lang="ts">
	import { onMount } from 'svelte';
	import { ChevronLeft, ClipboardPaste, FileText, Link2, Plus, QrCode, ScanLine } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { setPendingImportDraft } from '$lib/features/mobile-v2/import-draft';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { detectMobileImportSourceFormat } from '$lib/features/mobile-v2/qr-scanner';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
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
		} finally {
			importing = false;
		}
	}

	onMount(() => {
		qrScanOpen = true;
	});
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
			扫描二维码
		</h1>

		<div class="size-11 flex-none" aria-hidden="true"></div>
	</header>

	<div class="min-h-0 flex-1 overflow-y-auto pt-1 pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		<Card variant="mobile" class="mx-4 mb-3 items-center rounded-2xl px-6 py-7 text-center">
			<span
				class="mb-3 grid size-14 place-items-center rounded-2xl bg-m-blue-soft text-m-blue"
				aria-hidden="true"
			>
				<QrCode size={26} strokeWidth={1.75} />
			</span>

			<p class="text-[16px] leading-[1.35] font-semibold tracking-[-0.015em] text-m-text">
				扫码导入订阅或节点配置
			</p>
			<p class="mt-1.5 text-[13px] leading-[1.5] font-normal text-m-muted">
				识别成功后将自动按订阅链接、节点链接、Clash YAML、sing-box、Surge 或 Base64 校验并导入。
			</p>

			{#if scanError}
				<p
					role="alert"
					class="mt-3 w-full rounded-xl bg-m-red-soft px-3.5 py-2.5 text-left text-[12px] leading-[1.45] font-medium text-m-red"
				>
					{scanError}
				</p>
			{/if}
		</Card>

		<div class="mx-4 flex flex-col gap-2.5">
			<button
				data-slot="surface-button"
				type="button"
				disabled={importing}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[14px] bg-m-accent-solid text-[16px] font-semibold m-android:font-bold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => {
					scanError = null;
					qrScanOpen = true;
				}}
			>
				<ScanLine size={18} strokeWidth={1.85} aria-hidden="true" />
				<span>{importing ? '正在导入扫码结果…' : '开始扫码'}</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importing}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-xl bg-m-card text-[16px] font-semibold text-m-blue shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => mobileNav.replace('import-link')}
			>
				<Link2 size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>粘贴订阅链接或配置</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importing}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-xl bg-m-card text-[16px] font-semibold text-m-blue shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => mobileNav.replace('import-clipboard')}
			>
				<ClipboardPaste size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>从剪贴板导入</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importing}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-xl bg-m-card text-[16px] font-semibold text-m-blue shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => mobileNav.replace('import-file')}
			>
				<FileText size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>从本地文件导入</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importing}
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-xl bg-m-card text-[15px] font-semibold text-m-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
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
