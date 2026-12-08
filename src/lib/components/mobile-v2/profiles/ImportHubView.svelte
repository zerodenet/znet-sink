<script lang="ts">
	import { ChevronLeft, ClipboardPaste, FileText, Link2, QrCode } from '@lucide/svelte';
	import { setPendingImportDraft } from '$lib/features/mobile-v2/import-draft';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { detectMobileImportSourceFormat } from '$lib/features/mobile-v2/qr-scanner';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import QrScanSheet from './QrScanSheet.svelte';

	let qrScanOpen = $state(false);
	let importingQr = $state(false);

	async function handleQrDetected(text: string) {
		if (importingQr) return;
		const trimmed = text.trim();
		if (!trimmed) return;
		const detected = detectMobileImportSourceFormat(trimmed);
		if (!detected?.valid) {
			const draftId = setPendingImportDraft(trimmed);
			mobileNav.open('import-link', { draftId });
			return;
		}
		importingQr = true;
		try {
			const ok =
				detected.kind === 'url'
					? await mobileApp.importSubscriptionLink(trimmed)
					: await mobileApp.importLocalConfig(trimmed, '扫码配置');
			if (ok && mobileNav.currentRoute?.page === 'import') {
				mobileNav.back();
			}
		} finally {
			importingQr = false;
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
			导入配置
		</h1>

		<div class="size-11 flex-none" aria-hidden="true"></div>
	</header>

	<div class="min-h-0 flex-1 overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		<div class="mx-4 mt-2 grid grid-cols-2 gap-3">
			<button
				data-slot="surface-button"
				type="button"
				disabled={importingQr}
				class="flex min-h-[132px] flex-col items-center justify-center gap-2.5 rounded-2xl bg-m-card px-3.5 py-5 shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => mobileNav.open('import-link')}
			>
				<span class="grid size-12 flex-none place-items-center rounded-xl bg-[#007AFF] text-white" aria-hidden="true">
					<Link2 size={22} strokeWidth={1.75} />
				</span>
				<span class="flex flex-col items-center gap-1">
					<span class="text-[15px] leading-[1.35] font-semibold tracking-[-0.01em] text-m-text">订阅链接</span>
					<span class="text-center text-[12px] leading-[1.45] font-normal text-m-muted">
						粘贴链接或配置内容
					</span>
				</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importingQr}
				class="flex min-h-[132px] flex-col items-center justify-center gap-2.5 rounded-2xl bg-m-card px-3.5 py-5 shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => {
					qrScanOpen = true;
				}}
			>
				<span class="grid size-12 flex-none place-items-center rounded-xl bg-[#34C759] text-white" aria-hidden="true">
					<QrCode size={22} strokeWidth={1.75} />
				</span>
				<span class="flex flex-col items-center gap-1">
					<span class="text-[15px] leading-[1.35] font-semibold tracking-[-0.01em] text-m-text">
						{importingQr ? '正在导入…' : '扫描二维码'}
					</span>
					<span class="text-center text-[12px] leading-[1.45] font-normal text-m-muted">
						相机扫码或相册识别
					</span>
				</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importingQr}
				class="flex min-h-[132px] flex-col items-center justify-center gap-2.5 rounded-2xl bg-m-card px-3.5 py-5 shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => mobileNav.open('import-file')}
			>
				<span class="grid size-12 flex-none place-items-center rounded-xl bg-[#FF9500] text-white" aria-hidden="true">
					<FileText size={22} strokeWidth={1.75} />
				</span>
				<span class="flex flex-col items-center gap-1">
					<span class="text-[15px] leading-[1.35] font-semibold tracking-[-0.01em] text-m-text">从文件导入</span>
					<span class="text-center text-[12px] leading-[1.45] font-normal text-m-muted">
						选择本地 YAML / JSON
					</span>
				</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={importingQr}
				class="flex min-h-[132px] flex-col items-center justify-center gap-2.5 rounded-2xl bg-m-card px-3.5 py-5 shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => mobileNav.open('import-clipboard')}
			>
				<span class="grid size-12 flex-none place-items-center rounded-xl bg-[#5856D6] text-white" aria-hidden="true">
					<ClipboardPaste size={22} strokeWidth={1.75} />
				</span>
				<span class="flex flex-col items-center gap-1">
					<span class="text-[15px] leading-[1.35] font-semibold tracking-[-0.01em] text-m-text">从剪贴板</span>
					<span class="text-center text-[12px] leading-[1.45] font-normal text-m-muted">
						识别链接、YAML 或 JSON
					</span>
				</span>
			</button>
		</div>

		<p class="px-7 pt-2.5 text-center text-[12px] leading-[1.45] font-normal text-m-muted">
			导入后将先校验配置结构，确认无误再应用。
		</p>
	</div>
</div>

<QrScanSheet
	bind:open={qrScanOpen}
	onDetected={(text) => void handleQrDetected(text)}
	fallbackActionLabel="改用粘贴链接或配置"
	onFallbackAction={() => mobileNav.open('import-link')}
/>
