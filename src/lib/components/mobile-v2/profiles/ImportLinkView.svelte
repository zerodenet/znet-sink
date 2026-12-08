<script lang="ts">
	import { Check, ChevronLeft, ChevronRight, ClipboardPaste, QrCode } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import { Textarea } from '$lib/components/ui/textarea';
	import {
		deriveSubscriptionNameFromUrl,
		formatSubscriptionUserAgentLabel,
		MAX_PROFILE_NAME_LENGTH,
		SUBSCRIPTION_USER_AGENT_PRESETS,
	} from '$lib/features/mobile-v2/helpers';
	import { takePendingImportDraft } from '$lib/features/mobile-v2/import-draft';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { detectMobileImportSourceFormat } from '$lib/features/mobile-v2/qr-scanner';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import QrScanSheet from './QrScanSheet.svelte';

	const initialSource = takePendingImportDraft(mobileNav.currentRoute?.params?.draftId) ?? '';
	const initialDerivedName = deriveSubscriptionNameFromUrl(initialSource) ?? '';

	let source = $state(initialSource);
	let name = $state(initialDerivedName);
	let lastAutoFilledName = $state(initialDerivedName);
	let useProxy = $state(false);
	let userAgent = $state('');
	let uaPickerOpen = $state(false);
	let submitting = $state(false);
	let pasting = $state(false);
	let qrScanOpen = $state(false);
	let clipboardError = $state<string | null>(null);

	const detected = $derived(detectMobileImportSourceFormat(source));
	const isRemoteUrlMode = $derived(!detected || detected.kind === 'url');
	const canSubmit = $derived(Boolean(detected?.valid) && !submitting);

	function syncNameFromSource(nextSource: string) {
		const derived = deriveSubscriptionNameFromUrl(nextSource);
		const currentTrimmed = name.trim();
		const canAutoFill =
			currentTrimmed === '' || (lastAutoFilledName !== '' && name === lastAutoFilledName);
		if (!canAutoFill) return;
		if (derived) {
			name = derived;
			lastAutoFilledName = derived;
		} else if (lastAutoFilledName !== '' && name === lastAutoFilledName) {
			name = '';
			lastAutoFilledName = '';
		}
	}

	async function handlePaste() {
		if (pasting) return;
		clipboardError = null;
		if (typeof navigator === 'undefined' || !navigator.clipboard?.readText) {
			clipboardError = '当前环境不支持读取系统剪贴板，请手动粘贴链接或配置内容。';
			mobileApp.showToast('当前环境不支持读取系统剪贴板');
			return;
		}
		pasting = true;
		try {
			const raw = (await navigator.clipboard.readText()).trim();
			if (!raw) {
				clipboardError = '系统剪贴板为空，请先复制订阅链接或配置内容。';
				mobileApp.showToast('系统剪贴板为空');
				return;
			}
			source = raw;
			syncNameFromSource(raw);
			mobileApp.showToast('已从剪贴板粘贴');
		} catch {
			clipboardError = '无法读取系统剪贴板，请检查权限或长按输入框粘贴。';
			mobileApp.showToast('读取剪贴板失败，请检查权限');
		} finally {
			pasting = false;
		}
	}

	function handleQrDetected(text: string) {
		clipboardError = null;
		source = text;
		syncNameFromSource(text);
	}

	async function handleSubmit(event?: Event) {
		event?.preventDefault();
		if (!canSubmit || !detected?.valid) return;
		const trimmed = source.trim();
		if (!trimmed) return;
		submitting = true;
		try {
			if (detected.kind === 'url') {
				await mobileApp.importSubscriptionLink(trimmed, name.trim() || undefined, {
					useProxy,
					userAgent: userAgent.trim() || undefined,
				});
			} else {
				await mobileApp.importLocalConfig(trimmed, name.trim() || '导入配置');
			}
		} finally {
			submitting = false;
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
			订阅链接
		</h1>

		<button
			data-slot="surface-button"
			type="button"
			disabled={!canSubmit}
			class="z-10 flex min-h-11 min-w-11 items-center justify-center rounded-full px-3 text-[16px] font-semibold text-m-blue active:opacity-70 disabled:cursor-not-allowed disabled:opacity-45"
			onclick={() => void handleSubmit()}
		>
			{submitting ? '导入中' : '导入'}
		</button>
	</header>

	<form class="min-h-0 flex-1 overflow-y-auto pt-1 pb-[max(28px,env(safe-area-inset-bottom,0px))]" onsubmit={handleSubmit}>
		<Card variant="mobile" class="mx-4 mb-3 rounded-2xl p-4">
			<label for="mobile-import-sub-url" class="mb-1.5 block text-[13px] leading-[1.3] font-medium tracking-[0.01em] text-m-muted">
				订阅链接或配置内容
			</label>
			<div class="flex items-start gap-1.5">
				<Textarea
					id="mobile-import-sub-url"
					rows={2}
					bind:value={source}
					oninput={() => syncNameFromSource(source)}
					placeholder="https://example.com/subscribe 或节点链接 / YAML / JSON / Base64"
					autocomplete="off"
					autocapitalize="off"
					spellcheck={false}
					class="max-h-36 min-h-11 min-w-0 flex-1 resize-none rounded-xl border-0 bg-m-bg/70 px-3 py-2.5 text-[15px] leading-[1.4] text-m-text shadow-none placeholder:text-m-dim focus-visible:border-transparent focus-visible:shadow-none focus-visible:outline-none"
				/>
				<button
					data-slot="surface-button"
					type="button"
					disabled={pasting || submitting}
					aria-label="从剪贴板粘贴订阅地址"
					class="grid size-11 flex-none place-items-center rounded-xl bg-m-blue-soft text-m-blue transition-opacity duration-150 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => void handlePaste()}
				>
					<ClipboardPaste size={19} strokeWidth={1.75} aria-hidden="true" />
				</button>
				<button
					data-slot="surface-button"
					type="button"
					disabled={submitting}
					aria-label="扫码添加订阅"
					class="grid size-11 flex-none place-items-center rounded-xl bg-m-blue-soft text-m-blue transition-opacity duration-150 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => {
						clipboardError = null;
						qrScanOpen = true;
					}}
				>
					<QrCode size={19} strokeWidth={1.8} aria-hidden="true" />
				</button>
			</div>
			{#if detected}
				<div
					class="mt-2 flex items-center gap-1.5 text-[12px] leading-[1.4] {detected.valid
						? 'text-m-muted'
						: 'text-m-amber'}"
				>
					{#if detected.valid}
						<Check size={14} strokeWidth={1.75} class="flex-none text-m-muted" aria-hidden="true" />
						<span class="font-num tnum min-w-0 truncate">已识别：{detected.label}</span>
					{:else}
						<span class="min-w-0">{detected.label}</span>
					{/if}
				</div>
			{/if}
			{#if clipboardError}
				<p class="mt-2 text-[12px] leading-[1.45] font-medium text-m-red" role="alert">
					{clipboardError}
				</p>
			{/if}
		</Card>

		<Card variant="mobile" class="mx-4 mb-3 rounded-2xl p-4">
			<div class="mb-1.5 flex items-center justify-between gap-2">
				<label for="mobile-import-sub-name" class="block text-[13px] leading-[1.3] font-medium tracking-[0.01em] text-m-muted">
					配置名称（可选）
				</label>
				<span class="font-num tnum text-[11px] leading-[1.3] font-normal text-m-muted">
					{name.length} / {MAX_PROFILE_NAME_LENGTH}
				</span>
			</div>
			<Input
				id="mobile-import-sub-name"
				type="text"
				maxlength={MAX_PROFILE_NAME_LENGTH}
				bind:value={name}
				oninput={() => {
					lastAutoFilledName = '';
				}}
				placeholder="留空自动从链接识别"
				autocomplete="off"
				class="h-11 rounded-xl border-0 bg-m-bg/70 px-3 text-[15px] text-m-text shadow-none placeholder:text-m-dim"
			/>
		</Card>

		{#if isRemoteUrlMode}
			<Card variant="mobile" class="mx-4 mb-3 rounded-2xl">
				<div class="flex min-h-[56px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
					<div class="min-w-0 flex-1">
						<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
							使用代理拉取订阅
						</div>
						<div class="mt-0.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
							开启后优先通过本地或系统代理拉取，关闭则直连
						</div>
					</div>
					<Switch
						size="ios"
						aria-label="使用代理拉取订阅"
						bind:checked={useProxy}
						disabled={submitting}
					/>
				</div>

				<button
					data-slot="surface-button"
					type="button"
					disabled={submitting}
					aria-expanded={uaPickerOpen}
					class="flex min-h-[56px] w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45"
					onclick={() => (uaPickerOpen = !uaPickerOpen)}
				>
					<span class="min-w-0 flex-1">
						<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
							User-Agent
						</span>
						<span class="font-num tnum mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
							{formatSubscriptionUserAgentLabel(userAgent)}
						</span>
					</span>
					<ChevronRight
						size={16}
						strokeWidth={1.75}
						class="flex-none text-m-dim transition-transform duration-150 {uaPickerOpen ? 'rotate-90' : ''}"
						aria-hidden="true"
					/>
				</button>

				{#if uaPickerOpen}
					<div class="border-t-[0.5px] border-m-line bg-m-fill/35">
						{#each SUBSCRIPTION_USER_AGENT_PRESETS as preset (preset.value || '__auto__')}
							{@const selected = userAgent === preset.value}
							<button
								data-slot="surface-button"
								type="button"
								disabled={submitting}
								aria-pressed={selected}
								class="flex min-h-[44px] w-full items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2 text-left text-[14px] last:border-b-0 transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45 {selected
									? 'font-semibold text-m-blue'
									: 'font-normal text-m-text'}"
								onclick={() => {
									userAgent = preset.value;
									uaPickerOpen = false;
								}}
							>
								<span class="min-w-0 flex-1 truncate">{preset.label}</span>
								{#if selected}
									<Check size={16} strokeWidth={1.75} class="flex-none text-m-blue" aria-hidden="true" />
								{/if}
							</button>
						{/each}
					</div>
				{/if}
			</Card>
		{/if}

		<div class="mx-4 mt-4">
			<button
				data-slot="surface-button"
				type="submit"
				disabled={!canSubmit}
				class="flex h-[50px] w-full items-center justify-center rounded-[14px] bg-m-accent-solid text-[16px] font-semibold m-android:font-bold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
			>
				{submitting ? '正在导入…' : isRemoteUrlMode ? '导入订阅' : '导入配置'}
			</button>
		</div>
	</form>
</div>

<QrScanSheet bind:open={qrScanOpen} onDetected={handleQrDetected} />
