<script lang="ts">
	import { onDestroy } from 'svelte';
	import { Check, ChevronRight, ClipboardPaste, QrCode } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import { Textarea } from '$lib/components/ui/textarea';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import {
		AUTO_SUBSCRIPTION_USER_AGENT_SUMMARY,
		deriveSubscriptionNameFromUrl,
		formatSubscriptionUserAgentLabel,
		MAX_PROFILE_NAME_LENGTH,
		SUBSCRIPTION_USER_AGENT_PRESETS,
	} from '$lib/features/mobile-v2/helpers';
	import { takePendingImportDraft } from '$lib/features/mobile-v2/import-draft';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { detectMobileImportSourceFormat } from '$lib/features/mobile-v2/qr-scanner';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { readTextFromClipboard } from '$lib/services/clipboard';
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
	let pasteSeq = 0;

	function clearClipboardFeedback() {
		pasteSeq++;
		pasting = false;
		clipboardError = null;
	}

	onDestroy(() => { pasteSeq++; });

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
		if (pasting || submitting) return;
		clearClipboardFeedback();
		const seq = pasteSeq;
		pasting = true;
		try {
			const result = await readTextFromClipboard();
			if (seq !== pasteSeq) return;
			if (result.status === 'ok') {
				const raw = result.text.trim();
				if (!raw) {
					clipboardError = '剪贴板为空，请先复制订阅链接或配置内容。';
					return;
				}
				source = raw;
				syncNameFromSource(raw);
				return;
			}
			if (result.status === 'empty') {
				clipboardError = '剪贴板为空，请先复制订阅链接或配置内容。';
				return;
			}
			if (result.status === 'unsupported') {
				clipboardError = '当前环境不支持自动读取剪贴板，请长按输入框手动粘贴。';
				return;
			}
			clipboardError =
				result.reason === 'clipboard-too-large'
					? '剪贴板内容过大，请改用本地文件导入。'
					: '系统限制了剪贴板读取，请长按输入框手动粘贴。';
		} catch {
			if (seq === pasteSeq) clipboardError = '读取剪贴板失败，请长按输入框手动粘贴。';
		} finally {
			if (seq === pasteSeq) pasting = false;
		}
	}

	function handleQrDetected(text: string) {
		clearClipboardFeedback();
		source = text;
		syncNameFromSource(text);
	}

	async function handleSubmit(event?: Event) {
		event?.preventDefault();
		if (!canSubmit || !detected?.valid) return;
		const trimmed = source.trim();
		if (!trimmed) return;
		clearClipboardFeedback();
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
	{#snippet importBtn()}
		<button
			data-slot="surface-button"
			type="button"
			disabled={!canSubmit}
			class="flex min-h-11 min-w-11 items-center justify-center rounded-full px-3 text-[16px] leading-[22px] font-medium text-m-blue-text active:opacity-70 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
			onclick={() => void handleSubmit()}
		>
			{submitting ? '导入中' : '导入'}
		</button>
	{/snippet}

	<MobileSubHeader title="订阅链接" right={importBtn} />

	<form class="min-h-0 flex-1 overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]" onsubmit={handleSubmit}>
		<Card variant="mobile" class="mx-4 mb-3 p-4">
			<label for="mobile-import-sub-url" class="mb-1.5 block text-[13px] leading-[18px] font-normal text-m-sub">
				订阅链接或配置内容
			</label>
			<div class="flex items-start gap-1.5">
				<Textarea
					id="mobile-import-sub-url"
					rows={2}
					bind:value={source}
					oninput={() => {
						clearClipboardFeedback();
						syncNameFromSource(source);
					}}
					disabled={submitting}
					placeholder="https://example.com/subscribe 或节点链接 / YAML / JSON / Base64"
					autocomplete="off"
					autocapitalize="off"
					spellcheck={false}
					class="max-h-36 min-h-11 min-w-0 flex-1 resize-none rounded-[var(--m-r-field)] border-0 bg-m-fill px-3 py-2.5 text-[16px] leading-[22px] text-m-text shadow-none placeholder:text-m-placeholder focus-visible:border-transparent focus-visible:shadow-none focus-visible:outline-none"
				/>
				<button
					data-slot="surface-button"
					type="button"
					disabled={pasting || submitting}
					aria-label="从剪贴板粘贴订阅地址"
					class="grid size-11 flex-none place-items-center rounded-[var(--m-r-field)] bg-m-blue-soft text-m-blue transition-opacity duration-150 active:opacity-75 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => void handlePaste()}
				>
					<ClipboardPaste size={20} strokeWidth={1.75} aria-hidden="true" />
				</button>
				<button
					data-slot="surface-button"
					type="button"
					disabled={submitting}
					aria-label="扫码添加订阅"
					class="grid size-11 flex-none place-items-center rounded-[var(--m-r-field)] bg-m-blue-soft text-m-blue transition-opacity duration-150 active:opacity-75 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => {
						clearClipboardFeedback();
						qrScanOpen = true;
					}}
				>
					<QrCode size={20} strokeWidth={1.75} aria-hidden="true" />
				</button>
			</div>
			{#if clipboardError}
				<p class="mt-2 text-[12px] leading-[17px] font-medium text-m-red-text" role="alert">
					{clipboardError}
				</p>
			{:else if detected}
				<div
					class="mt-2 flex items-center gap-1.5 text-[12px] leading-[17px] {detected.valid
						? 'text-m-muted'
						: 'text-m-amber-text'}"
				>
					{#if detected.valid}
						<Check size={14} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
						<span class="font-num tnum min-w-0 truncate">已识别：{detected.label}</span>
					{:else}
						<span class="min-w-0">{detected.label}</span>
					{/if}
				</div>
			{/if}
		</Card>

		<Card variant="mobile" class="mx-4 mb-3 p-4">
			<div class="mb-1.5 flex items-center justify-between gap-2">
				<label for="mobile-import-sub-name" class="block text-[13px] leading-[18px] font-normal text-m-sub">
					配置名称（可选）
				</label>
				<span class="font-num tnum text-[12px] leading-[17px] font-normal text-m-muted">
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
				class="h-11 rounded-[var(--m-r-field)] border-0 bg-m-fill px-3 text-[16px] leading-[22px] text-m-text shadow-none placeholder:text-m-placeholder"
			/>
		</Card>

		{#if isRemoteUrlMode}
			<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3">
				<div class="m-divider-row flex min-h-[60px] items-center justify-between gap-3 px-4 py-2.5">
					<div class="min-w-0 flex-1">
						<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
							使用代理拉取订阅
						</div>
						<div class="text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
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
					class="m-divider-row flex min-h-[60px] w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
					onclick={() => (uaPickerOpen = !uaPickerOpen)}
				>
					<span class="min-w-0 flex-1">
						<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
							User-Agent
						</span>
						<span class="font-num tnum block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
							{formatSubscriptionUserAgentLabel(userAgent, { url: source })}
						</span>
						{#if !userAgent.trim()}
							<span class="mt-0.5 block text-[12px] leading-[17px] font-normal text-m-muted">
								可识别：{AUTO_SUBSCRIPTION_USER_AGENT_SUMMARY}
							</span>
						{/if}
					</span>
					<ChevronRight
						size={16}
						strokeWidth={2}
						class="flex-none text-m-dim transition-transform duration-150 {uaPickerOpen ? 'rotate-90' : ''}"
						aria-hidden="true"
					/>
				</button>

				{#if uaPickerOpen}
					<div class="m-divider-list m-divider-inset-text border-t-[0.5px] border-m-line bg-m-fill/35">
						{#each SUBSCRIPTION_USER_AGENT_PRESETS as preset (preset.value || '__auto__')}
							{@const selected = userAgent === preset.value}
							<button
								data-slot="surface-button"
								type="button"
								disabled={submitting}
								aria-pressed={selected}
								class="m-divider-row flex min-h-[48px] w-full items-center justify-between gap-3 px-4 py-2 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
								onclick={() => {
									userAgent = preset.value;
									uaPickerOpen = false;
								}}
							>
								<span class="min-w-0 flex-1">
									<span
										class="block truncate text-[14px] leading-[20px] {selected
											? 'font-medium text-m-blue-text'
											: 'font-normal text-m-text'}"
									>
										{preset.label}
									</span>
									<span class="font-num tnum mt-0.5 block text-[12px] leading-[17px] font-normal text-m-muted">
										{preset.description}
									</span>
								</span>
								{#if selected}
									<Check size={16} strokeWidth={2} class="flex-none text-m-blue" aria-hidden="true" />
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
				class="flex h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
			>
				{submitting ? (mobileApp.activeImportStageLabel ?? '正在导入…') : isRemoteUrlMode ? '导入订阅' : '导入配置'}
			</button>
		</div>
	</form>
</div>

<QrScanSheet bind:open={qrScanOpen} onDetected={handleQrDetected} />
