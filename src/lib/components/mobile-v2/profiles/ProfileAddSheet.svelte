<script lang="ts">
	import { tick, untrack } from 'svelte';
	import {
		Check,
		ChevronDown,
		ChevronRight,
		ChevronUp,
		Clipboard,
		ClipboardPaste,
		FileText,
		Plus,
		QrCode,
	} from '@lucide/svelte';
	import * as Segmented from '$lib/components/AppSegmentedControl';
	import { Input } from '$lib/components/ui/input';
	import { Textarea } from '$lib/components/ui/textarea';
	import * as Sheet from '$lib/components/ui/sheet';
	import { Switch } from '$lib/components/ui/switch';
	import {
		AUTO_SUBSCRIPTION_USER_AGENT_SUMMARY,
		clampProfileName,
		deriveSubscriptionNameFromUrl,
		formatSubscriptionUserAgentLabel,
		MAX_PROFILE_NAME_LENGTH,
		SUBSCRIPTION_USER_AGENT_PRESETS,
	} from '$lib/features/mobile-v2/helpers';
	import { MobileImportFileTooLarge, readMobileImportFile } from '$lib/features/mobile-v2/import-file';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import {
		detectMobileImportSourceFormat,
		type DetectedImportSourceFormat,
	} from '$lib/features/mobile-v2/qr-scanner';
	import {
		formatMobileErrorMessage,
		mobileApp,
		validateProfileWebsiteUrl,
	} from '$lib/features/mobile-v2/state.svelte';
	import { readTextFromClipboard } from '$lib/services/clipboard';
	import QrScanSheet from './QrScanSheet.svelte';

	type AddTab = 'remote' | 'local';
	type UpdateIntervalOption = 0 | 6 | 12 | 24 | 168;
	type DetectedFormat = DetectedImportSourceFormat;
	type ActiveCardId =
		| 'remote-source'
		| 'remote-name'
		| 'remote-interval'
		| 'remote-proxy'
		| 'remote-advanced'
		| 'remote-summary'
		| 'local-source'
		| 'local-name'
		| 'local-advanced';

	const INTERVAL_OPTIONS: Array<{ value: UpdateIntervalOption; label: string }> = [
		{ value: 0, label: '关闭' },
		{ value: 6, label: '每 6 小时' },
		{ value: 12, label: '每 12 小时' },
		{ value: 24, label: '每 24 小时' },
		{ value: 168, label: '每 7 天' },
	];

	const INLINE_INPUT_CLASS =
		'h-10 w-full rounded-none border-0 bg-transparent p-0 text-[16px] leading-[22px] font-normal text-m-text shadow-none caret-m-blue placeholder:text-m-placeholder focus-visible:border-0 focus-visible:shadow-none focus-visible:ring-0 aria-[invalid=true]:text-m-red-text';

	let {
		open = $bindable(true),
		initialTab = 'remote',
		onOpenChange,
	}: {
		open?: boolean;
		initialTab?: AddTab;
		onOpenChange?: (v: boolean) => void;
	} = $props();

	const REMOTE_SOURCE_MAX_LINES = 4;
	const REMOTE_SOURCE_DEFAULT_LINE_HEIGHT = 24;

	let activeTab = $state<AddTab>(untrack(() => initialTab));
	let activeCard = $state<ActiveCardId | null>(defaultCardForTab(untrack(() => initialTab)));
	let remoteFooterHasBorder = $state(false);
	let localFooterHasBorder = $state(false);
	let remoteSource = $state('');
	let remoteSourceRef = $state<HTMLElement | null>(null);
	let remoteName = $state('');
	let lastAutoFilledRemoteName = $state('');
	let autoUpdateHours = $state<UpdateIntervalOption>(12);
	let useProxy = $state(false);
	let intervalPickerOpen = $state(false);
	let advancedOpen = $state(false);
	let userAgent = $state('');
	let uaPickerOpen = $state(false);
	let nodeFilter = $state('');
	let websiteUrl = $state('');
	let decryptPassword = $state('');
	let reloadAfterUpdate = $state(true);
	let probeAfterUpdate = $state(false);
	let sendDeviceId = $state(false);
	let preserveRules = $state(true);
	let preferProfileDns = $state(false);
	let fetchSiteIcon = $state(false);
	let pendingSubscriptionId = $state<string | null>(null);

	// Local tab state
	let localName = $state('');
	let autoLocalName = '';
	let localAdvancedOpen = $state(false);
	let localPreserveRules = $state(true);
	let localPreferProfileDns = $state(false);
	let pickedFile = $state<{ name: string; content: string; sizeKb: number } | null>(null);
	let fileInputRef = $state<HTMLElement | null>(null);

	// Feedback & busy states
	let pasting = $state(false);
	let qrScanOpen = $state(false);
	let clipboardError = $state<string | null>(null);
	let submitError = $state<string | null>(null);
	let submitting = $state(false);
	let pasteSeq = 0;
	let fileSeq = 0;
	const feedback = $derived(submitError ?? clipboardError);

	function clearFeedback() {
		pasteSeq++;
		pasting = false;
		clipboardError = null;
		submitError = null;
	}

	function clearPickedFile() {
		pickedFile = null;
		if (localName === autoLocalName) localName = '';
		autoLocalName = '';
	}

	function defaultCardForTab(tab: AddTab): ActiveCardId | null {
		return tab === 'local' ? null : 'remote-source';
	}

	function cardRingClass(id: ActiveCardId): string {
		return activeCard === id ? 'shadow-(--m-card-active-ring)' : 'shadow-(--m-card-shadow)';
	}

	function blurOutsideInput(container: EventTarget | null) {
		if (typeof document === 'undefined') return;
		const activeEl = document.activeElement;
		if (!(activeEl instanceof HTMLInputElement || activeEl instanceof HTMLTextAreaElement)) {
			return;
		}
		if (container instanceof Node && container.contains(activeEl)) {
			return;
		}
		activeEl.blur();
	}

	function activateNonInputCard(id: ActiveCardId, event?: Event) {
		activeCard = id;
		blurOutsideInput(event?.currentTarget ?? null);
	}

	function activateInputCard(id: ActiveCardId, inputId: string, event: MouseEvent) {
		activeCard = id;
		const target = event.target;
		if (
			target instanceof Element &&
			target.closest('button, input, textarea, label, [role="switch"], [role="button"]')
		) {
			return;
		}
		if (typeof document !== 'undefined') {
			const field = document.getElementById(inputId);
			if (field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement) {
				field.focus();
			}
		}
	}

	function syncRemoteSourceHeight(el: HTMLElement | null) {
		if (!(el instanceof HTMLTextAreaElement) || typeof window === 'undefined') return;
		if (el.offsetWidth === 0) return;
		const style = window.getComputedStyle(el);
		const lineHeight = parseFloat(style.lineHeight) || REMOTE_SOURCE_DEFAULT_LINE_HEIGHT;
		const padY = (parseFloat(style.paddingTop) || 0) + (parseFloat(style.paddingBottom) || 0);
		const minHeight = lineHeight + padY;
		const maxHeight = lineHeight * REMOTE_SOURCE_MAX_LINES + padY;

		const wasScrollable = el.dataset.scrollable === 'true';
		const prevScrollTop = el.scrollTop;
		const atEndWhileFocused =
			typeof document !== 'undefined' &&
			document.activeElement === el &&
			el.selectionStart === el.value.length &&
			el.selectionEnd === el.value.length;
		const scrollContainer = el.closest('.overflow-y-auto');
		const prevContainerScrollTop = scrollContainer?.scrollTop ?? null;

		delete el.dataset.scrollable;
		el.style.height = '0px';
		const rawScrollHeight = el.scrollHeight;

		const overflows = rawScrollHeight > maxHeight + 1;
		let nextHeight: number;
		if (overflows) {
			nextHeight = maxHeight;
			el.dataset.scrollable = 'true';
		} else {
			const contentHeight = Math.max(0, rawScrollHeight - padY);
			const nearestLines = Math.max(
				1,
				Math.min(REMOTE_SOURCE_MAX_LINES, Math.round(contentHeight / lineHeight)),
			);
			const snapped = nearestLines * lineHeight + padY;
			nextHeight =
				Math.abs(rawScrollHeight - snapped) <= 1.5
					? snapped
					: Math.min(maxHeight, Math.max(minHeight, Math.ceil(rawScrollHeight)));
		}

		el.style.height = `${nextHeight}px`;

		if (overflows) {
			el.scrollTop = !wasScrollable && atEndWhileFocused ? el.scrollHeight : prevScrollTop;
		} else {
			el.scrollTop = 0;
		}

		if (
			scrollContainer &&
			prevContainerScrollTop !== null &&
			scrollContainer.scrollTop !== prevContainerScrollTop
		) {
			scrollContainer.scrollTop = prevContainerScrollTop;
		}
	}

	function trackFooterBorder(node: HTMLElement, onChange: (visible: boolean) => void) {
		let rafId: number | null = null;
		let lastVisible: boolean | null = null;
		const measure = () => {
			const overflow = node.scrollHeight - node.clientHeight;
			const remaining = node.scrollHeight - (node.scrollTop + node.clientHeight);
			const nextVisible =
				lastVisible === true ? overflow > 1 && remaining > 1 : overflow > 2 && remaining > 2;
			if (nextVisible !== lastVisible) {
				lastVisible = nextVisible;
				onChange(nextVisible);
			}
		};
		const scheduleUpdate = () => {
			if (rafId !== null) return;
			if (typeof requestAnimationFrame === 'undefined') {
				measure();
				return;
			}
			rafId = requestAnimationFrame(() => {
				rafId = null;
				measure();
			});
		};
		measure();
		node.addEventListener('scroll', scheduleUpdate, { passive: true });
		const resizeObserver =
			typeof ResizeObserver !== 'undefined' ? new ResizeObserver(scheduleUpdate) : null;
		resizeObserver?.observe(node);
		const mutationObserver =
			typeof MutationObserver !== 'undefined' ? new MutationObserver(scheduleUpdate) : null;
		mutationObserver?.observe(node, {
			childList: true,
			subtree: true,
			attributes: true,
			attributeFilter: ['style'],
		});
		return {
			destroy() {
				if (rafId !== null && typeof cancelAnimationFrame !== 'undefined') {
					cancelAnimationFrame(rafId);
					rafId = null;
				}
				node.removeEventListener('scroll', scheduleUpdate);
				resizeObserver?.disconnect();
				mutationObserver?.disconnect();
				onChange(false);
			},
		};
	}

	$effect(() => {
		const el = remoteSourceRef;
		void remoteSource;
		if (!(el instanceof HTMLTextAreaElement)) return;
		syncRemoteSourceHeight(el);
	});

	$effect(() => {
		const el = remoteSourceRef;
		if (!(el instanceof HTMLTextAreaElement) || typeof ResizeObserver === 'undefined') return;
		let lastWidth = el.offsetWidth;
		const observer = new ResizeObserver(() => {
			const nextWidth = el.offsetWidth;
			if (nextWidth > 0 && nextWidth !== lastWidth) {
				lastWidth = nextWidth;
				syncRemoteSourceHeight(el);
			}
		});
		observer.observe(el);
		return () => observer.disconnect();
	});

	$effect(() => {
		if (open) {
			activeTab = initialTab;
			activeCard = defaultCardForTab(initialTab);
			clearFeedback();
			intervalPickerOpen = false;
			uaPickerOpen = false;
			qrScanOpen = false;
		}
		return () => {
			pasteSeq++;
			fileSeq++;
		};
	});

	function closeSheet() {
		qrScanOpen = false;
		open = false;
		onOpenChange?.(false);
	}

	function formatIntervalLabel(hours: UpdateIntervalOption): string {
		return INTERVAL_OPTIONS.find((item) => item.value === hours)?.label ?? '每 12 小时';
	}

	function syncRemoteNameFromSource(nextSource: string) {
		const derived = deriveSubscriptionNameFromUrl(nextSource);
		const currentTrimmed = remoteName.trim();
		const canAutoFill =
			currentTrimmed === '' ||
			(lastAutoFilledRemoteName !== '' && remoteName === lastAutoFilledRemoteName);
		if (!canAutoFill) return;
		if (derived) {
			remoteName = derived;
			lastAutoFilledRemoteName = derived;
		} else if (lastAutoFilledRemoteName !== '' && remoteName === lastAutoFilledRemoteName) {
			remoteName = '';
			lastAutoFilledRemoteName = '';
		}
	}

	function detectSourceFormat(raw: string): DetectedFormat | null {
		return detectMobileImportSourceFormat(raw);
	}

	const detected = $derived(detectSourceFormat(remoteSource));

	$effect(() => {
		if (detected?.valid && clipboardError) {
			clipboardError = null;
		}
	});
	const isRemoteUrlMode = $derived(!detected || detected.kind === 'url');
	const websiteUrlValidation = $derived(validateProfileWebsiteUrl(websiteUrl));
	const effectiveRemoteName = $derived(
		remoteName.trim() || deriveSubscriptionNameFromUrl(remoteSource) || '新订阅',
	);
	const canSubmitRemote = $derived(Boolean(detected?.valid) && !submitting);
	const canSubmitLocalFile = $derived(Boolean(pickedFile) && !submitting);

	function handleProbeAfterUpdateChange(checked: boolean) {
		probeAfterUpdate = checked;
	}

	function resetForm() {
		remoteSource = '';
		remoteName = '';
		lastAutoFilledRemoteName = '';
		autoUpdateHours = 12;
		useProxy = false;
		userAgent = '';
		uaPickerOpen = false;
		nodeFilter = '';
		websiteUrl = '';
		decryptPassword = '';
		reloadAfterUpdate = true;
		probeAfterUpdate = false;
		sendDeviceId = false;
		preserveRules = true;
		preferProfileDns = false;
		fetchSiteIcon = false;
		pendingSubscriptionId = null;
		mobileApp.clearPendingImportSubscription();
		intervalPickerOpen = false;
		advancedOpen = false;
		localName = '';
		autoLocalName = '';
		localAdvancedOpen = false;
		localPreserveRules = true;
		localPreferProfileDns = false;
		pickedFile = null;
		qrScanOpen = false;
		clearFeedback();
		fileSeq++;
		activeCard = defaultCardForTab(activeTab);
	}

	function setRemoteSource(text: string) {
		if (remoteSource.trim() !== text.trim()) pendingSubscriptionId = null;
		remoteSource = text;
		syncRemoteNameFromSource(text);
		if (remoteSourceRef instanceof HTMLTextAreaElement) {
			remoteSourceRef.scrollTop = 0;
		}
	}

	function handleQrDetected(text: string) {
		clearFeedback();
		setRemoteSource(text);
	}

	async function handlePasteFromClipboard() {
		if (pasting || submitting) return;
		clearFeedback();
		const seq = pasteSeq;
		pasting = true;
		try {
			const result = await readTextFromClipboard();
			if (seq !== pasteSeq) return;
			if (result.status === 'ok') {
				const text = result.text.trim();
				if (!text) {
					clipboardError = '剪贴板为空，请先复制订阅链接或配置内容。';
					return;
				}
				setRemoteSource(text);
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
		} catch (err) {
			if (seq !== pasteSeq) return;
			if (import.meta.env.DEV) {
				console.debug('[profile-add] clipboard read failed', err instanceof Error ? err.name : 'unknown');
			}
			clipboardError = '读取剪贴板失败，请长按输入框手动粘贴。';
		} finally {
			if (seq === pasteSeq) pasting = false;
		}
	}

	async function handleSubmitRemote() {
		if (!canSubmitRemote || !detected) return;
		clearFeedback();
		const trimmed = remoteSource.trim();
		if (detected.kind === 'url' && !websiteUrlValidation.ok) {
			advancedOpen = true;
			activeCard = 'remote-advanced';
			submitError = websiteUrlValidation.error;
			await tick();
			if (typeof document !== 'undefined') {
				const urlField = document.getElementById('profile-add-website-url');
				if (urlField instanceof HTMLInputElement) {
					urlField.scrollIntoView({ block: 'center', behavior: 'smooth' });
					urlField.focus();
				}
			}
			return;
		}
		submitting = true;
		try {
			let ok = false;
			if (detected.kind === 'url') {
				const selectedUserAgent = userAgent.trim() || undefined;
				ok = await mobileApp.importSubscriptionLink(trimmed, remoteName.trim() || undefined, {
					existingSubscriptionId: pendingSubscriptionId ?? undefined,
					updateIntervalSecs: autoUpdateHours > 0 ? autoUpdateHours * 3600 : undefined,
					userAgent: selectedUserAgent,
					useProxy,
					nodeFilter: nodeFilter.trim() || undefined,
					websiteUrl: websiteUrlValidation.ok ? websiteUrlValidation.normalized : undefined,
					decryptPassword: decryptPassword.trim() ? decryptPassword : undefined,
					reloadAfterUpdate,
					probeAfterUpdate,
					sendDeviceId,
					preserveRules,
					preferProfileDns,
					fetchSiteIcon,
				});
				if (!ok) {
					pendingSubscriptionId =
						mobileApp.getPendingImportSubscriptionId(trimmed) ?? pendingSubscriptionId;
				}
			} else {
				ok = await mobileApp.importLocalConfig(trimmed, remoteName.trim() || '导入配置', {
					preserveRules,
					preferProfileDns,
				});
			}
			if (ok) {
				resetForm();
				closeSheet();
			} else {
				submitError =
					mobileApp.lastActionError ||
					'添加配置失败，请检查链接、配置内容或网络连接后重试。';
			}
		} catch (err) {
			submitError = formatMobileErrorMessage(
				err,
				'添加配置失败，请检查链接、配置内容或网络连接后重试。',
			);
		} finally {
			submitting = false;
		}
	}

	async function handleLocalFileChange(event: Event) {
		const input = event.currentTarget as HTMLInputElement;
		const file = input.files?.[0];
		if (!file || submitting) return;
		input.value = '';
		const seq = ++fileSeq;
		clearFeedback();
		clearPickedFile();
		try {
			const selected = await readMobileImportFile(file);
			if (seq !== fileSeq) return;
			pickedFile = selected;
			if (!localName.trim()) {
				autoLocalName = clampProfileName(file.name.replace(/\.(yaml|yml|json|txt)$/i, ''));
				localName = autoLocalName;
			}
			mobileApp.showToast('已选择文件', file.name);
		} catch (cause) {
			if (seq !== fileSeq) return;
			clearPickedFile();
			submitError = cause instanceof MobileImportFileTooLarge
				? cause.message
				: '读取本地文件失败，请重新选择文件。';
		}
	}

	async function handleSubmitLocalFile() {
		if (!pickedFile || submitting) return;
		submitError = null;
		submitting = true;
		try {
			const name = localName.trim() || pickedFile.name;
			const ok = await mobileApp.importLocalConfig(pickedFile.content, name, {
				preserveRules: localPreserveRules,
				preferProfileDns: localPreferProfileDns,
			});
			if (ok) {
				resetForm();
				closeSheet();
			} else {
				submitError =
					mobileApp.lastActionError ||
					'导入本地文件失败，请检查文件格式是否完整。';
			}
		} catch (err) {
			submitError = formatMobileErrorMessage(
				err,
				'导入本地文件失败，请检查文件格式是否完整。',
			);
		} finally {
			submitting = false;
		}
	}

	async function handleCreateEmptyLocal() {
		if (submitting) return;
		fileSeq++;
		submitError = null;
		submitting = true;
		try {
			const name = localName.trim() || '新建本地配置';
			const ok = await mobileApp.createEmptyLocalProfile(name, {
				preserveRules: localPreserveRules,
				preferProfileDns: localPreferProfileDns,
			});
			if (ok) {
				resetForm();
				closeSheet();
			} else {
				submitError = mobileApp.lastActionError || '创建空白本地配置失败，请稍后重试。';
			}
		} catch (err) {
			submitError = formatMobileErrorMessage(err, '创建空白本地配置失败，请稍后重试。');
		} finally {
			submitting = false;
		}
	}
</script>

{#snippet formFeedback()}
	{#if feedback}
		<p class="mb-2 rounded-xl bg-m-red-soft px-3 py-1.5 text-[12px] leading-[17px] font-medium text-m-red-text" role="alert">
			{feedback}
		</p>
	{/if}
{/snippet}

<Sheet.Root
	{open}
	onOpenChange={(next) => {
		if (!next && submitting) return;
		open = next;
		if (!next) {
			resetForm();
		}
		onOpenChange?.(next);
	}}
>
	<!-- Keep the slide animation, but never interpolate the form height when Android resizes for its keyboard. -->
	<Sheet.Content variant="mobile" data-profile-add-sheet="" class="flex h-[88dvh] max-h-none flex-col overflow-hidden transition-none">
		<Sheet.Title class="mb-3 shrink-0 text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">
			导入订阅
		</Sheet.Title>

		<!-- Pinned Remote / Local Segmented Control -->
		<div class="mb-1.5 shrink-0">
			<Segmented.Root
				variant="mobile"
				value={activeTab}
				onValueChange={(val) => {
					if (!submitting && val !== activeTab && (val === 'remote' || val === 'local')) {
						activeTab = val;
						activeCard = defaultCardForTab(val);
						clearFeedback();
						fileSeq++;
					}
				}}
				aria-label="配置来源"
			>
				<Segmented.Item value="remote" size="mobile" disabled={submitting}>远程</Segmented.Item>
				<Segmented.Item value="local" size="mobile" disabled={submitting}>本地</Segmented.Item>
			</Segmented.Root>
		</div>

		{#if activeTab === 'remote'}
			<div
				use:trackFooterBorder={(visible) => (remoteFooterHasBorder = visible)}
				class="-mx-2 min-h-0 flex-1 overflow-y-auto px-2 pt-1.5 pb-8 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
			>
				{#if !advancedOpen}
					<!-- Subscription URL / Content Card -->
					<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
					<div
						data-active-card={activeCard === 'remote-source' ? 'true' : undefined}
						class="mb-3 rounded-[var(--m-r-card-sheet)] bg-m-card px-4 pt-3 pb-3 transition-[box-shadow] duration-180 ease-out {cardRingClass('remote-source')}"
						onfocusin={() => (activeCard = 'remote-source')}
						onclick={(e) => activateInputCard('remote-source', 'profile-add-remote-source', e)}
					>
						<div class="m-add-link-header">
							<label
								for="profile-add-remote-source"
								class="block min-w-0 text-[13px] leading-[18px] font-normal text-m-sub"
							>
								订阅链接或内容
							</label>
							<div class="m-add-link-actions">
								<button
									data-slot="surface-button"
									type="button"
									disabled={pasting || submitting}
									aria-label="从剪贴板粘贴"
									class="m-add-link-action disabled:cursor-not-allowed disabled:text-m-disabled-fg"
									onclick={() => void handlePasteFromClipboard()}
								>
									<ClipboardPaste size={20} strokeWidth={1.75} aria-hidden="true" />
								</button>
								<button
									data-slot="surface-button"
									type="button"
									disabled={submitting}
									aria-label="扫码添加订阅"
									class="m-add-link-action disabled:cursor-not-allowed disabled:text-m-disabled-fg"
									onclick={() => {
										clearFeedback();
										qrScanOpen = true;
									}}
								>
									<QrCode size={20} strokeWidth={1.75} aria-hidden="true" />
								</button>
							</div>
						</div>
						<Textarea
							id="profile-add-remote-source"
							bind:ref={remoteSourceRef}
							rows={1}
							bind:value={remoteSource}
							oninput={() => {
								clearFeedback();
								pendingSubscriptionId = null;
								syncRemoteNameFromSource(remoteSource);
								syncRemoteSourceHeight(remoteSourceRef);
							}}
							disabled={submitting}
							placeholder="https://example.com/sub"
							autocomplete="off"
							autocapitalize="off"
							spellcheck={false}
							class="m-add-link-input mt-2 min-h-6 max-h-24 resize-none border-0 bg-transparent p-0 text-[16px] leading-[24px] font-normal text-m-text shadow-none outline-none placeholder:truncate placeholder:font-normal placeholder:text-m-placeholder focus-visible:border-transparent focus-visible:shadow-none focus-visible:outline-none"
						/>
					</div>

					<!-- Name Card -->
					<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
					<div
						data-active-card={activeCard === 'remote-name' ? 'true' : undefined}
						class="mb-3 rounded-[var(--m-r-card-sheet)] bg-m-card px-4 pt-3 pb-2.5 transition-[box-shadow] duration-180 ease-out {cardRingClass('remote-name')}"
						onfocusin={() => (activeCard = 'remote-name')}
						onclick={(e) => activateInputCard('remote-name', 'profile-add-remote-name', e)}
					>
						<div class="flex items-center justify-between gap-2">
							<label
								for="profile-add-remote-name"
								class="block text-[13px] leading-[18px] font-normal text-m-sub"
							>
								名称
							</label>
							{#if activeCard === 'remote-name' || remoteName.length > 0}
								<span class="font-num tnum text-[12px] leading-[17px] font-normal text-m-muted">
									{remoteName.length} / {MAX_PROFILE_NAME_LENGTH}
								</span>
							{/if}
						</div>
						<Input
							id="profile-add-remote-name"
							type="text"
							maxlength={MAX_PROFILE_NAME_LENGTH}
							bind:value={remoteName}
							oninput={() => {
								lastAutoFilledRemoteName = '';
								submitError = null;
							}}
							placeholder="留空自动从链接识别"
							autocomplete="off"
							class="mt-1 h-7 min-h-7 border-0 bg-transparent px-0 py-0 text-[16px] leading-[22px] font-normal text-m-text shadow-none placeholder:font-normal placeholder:text-m-placeholder focus-visible:border-transparent focus-visible:shadow-none"
						/>
					</div>

					<!-- Auto-update Interval Card -->
					<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
					<div
						data-active-card={activeCard === 'remote-interval' ? 'true' : undefined}
						class="mb-3 overflow-hidden rounded-[var(--m-r-card-sheet)] bg-m-card transition-[box-shadow] duration-180 ease-out {cardRingClass('remote-interval')}"
						onfocusin={() => (activeCard = 'remote-interval')}
						onclick={(e) => activateNonInputCard('remote-interval', e)}
					>
						<button
							data-slot="surface-button"
							type="button"
							aria-expanded={intervalPickerOpen}
							class="flex min-h-[60px] w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
							onclick={() => (intervalPickerOpen = !intervalPickerOpen)}
						>
							<span class="min-w-0 flex-1">
								<span class="block text-[13px] leading-[18px] font-normal text-m-sub">自动更新</span>
								<span class="font-num tnum mt-0.5 block text-[16px] leading-[22px] font-normal text-m-text">
									{formatIntervalLabel(autoUpdateHours)}
								</span>
							</span>
							<ChevronDown
								size={16}
								strokeWidth={2}
								class="flex-none text-m-dim transition-transform duration-150 {intervalPickerOpen ? 'rotate-180' : ''}"
								aria-hidden="true"
							/>
						</button>

						{#if intervalPickerOpen}
							<div class="m-divider-list m-divider-inset-text border-t-[0.5px] border-m-line">
								{#each INTERVAL_OPTIONS as option (option.value)}
									{@const selected = autoUpdateHours === option.value}
									<button
										data-slot="surface-button"
										type="button"
										aria-pressed={selected}
										class="m-divider-row flex min-h-[44px] w-full items-center justify-between px-4 py-2 text-left text-[15px] leading-[20px] transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 {selected
											? 'font-medium text-m-blue-text'
											: 'font-normal text-m-text'}"
										onclick={() => {
											autoUpdateHours = option.value;
											intervalPickerOpen = false;
										}}
									>
										<span class="font-num tnum">{option.label}</span>
										{#if selected}
											<Check size={16} strokeWidth={2} class="text-m-blue" aria-hidden="true" />
										{/if}
									</button>
								{/each}
							</div>
						{/if}
					</div>

					<!-- Use Proxy Switch Card -->
					<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
					<div
						data-active-card={activeCard === 'remote-proxy' ? 'true' : undefined}
						class="mb-3 overflow-hidden rounded-[var(--m-r-card-sheet)] bg-m-card transition-[box-shadow] duration-180 ease-out {cardRingClass('remote-proxy')}"
						onfocusin={() => (activeCard = 'remote-proxy')}
						onclick={(e) => activateNonInputCard('remote-proxy', e)}
					>
						<div class="flex min-h-[60px] items-center justify-between gap-3 px-4 py-2.5">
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
								onCheckedChange={() => {
									submitError = null;
								}}
								disabled={submitting}
							/>
						</div>
					</div>

					<!-- Format Recognition Row -->
					{#if detected}
						<div
							class="mb-3 flex items-center gap-1.5 px-1.5 text-[12px] leading-[17px] {detected.valid
								? 'text-m-muted'
								: 'text-m-amber-text'}"
						>
							{#if detected.valid}
								<Check size={14} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
								<span class="font-num tnum min-w-0 truncate">已识别：{detected.label}</span>
							{:else}
								<span class="min-w-0 truncate">{detected.label}</span>
							{/if}
						</div>
					{/if}

					<!-- Collapsed Advanced Options Card -->
					<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
					<div
						data-active-card={activeCard === 'remote-advanced' ? 'true' : undefined}
						class="mb-3 overflow-hidden rounded-[var(--m-r-card-sheet)] bg-m-card transition-[box-shadow] duration-180 ease-out {cardRingClass('remote-advanced')}"
						onfocusin={() => (activeCard = 'remote-advanced')}
						onclick={(e) => activateNonInputCard('remote-advanced', e)}
					>
						<button
							data-slot="surface-button"
							type="button"
							aria-expanded={false}
							class="flex min-h-[48px] w-full items-center justify-between gap-2 px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
							onclick={() => {
								advancedOpen = true;
								activeCard = 'remote-advanced';
							}}
						>
							<span class="text-[16px] leading-[22px] font-normal text-m-text">高级选项</span>
							<span class="flex items-center gap-1 text-[13px] leading-[18px] font-normal text-m-sub">
								<span>不常用设置</span>
								<ChevronDown size={16} strokeWidth={2} class="text-m-dim" aria-hidden="true" />
							</span>
						</button>
					</div>

					<p class="px-1.5 pb-1 text-[12px] leading-[17px] font-normal text-m-muted">
						支持订阅链接、Clash YAML、sing-box、Surge、节点链接与 Base64。
					</p>
				{:else}
					<!-- Compact Top Summary Card -->
					<button
						data-slot="surface-button"
						data-active-card={activeCard === 'remote-summary' ? 'true' : undefined}
						type="button"
						class="mb-3 flex min-h-[60px] w-full items-center justify-between gap-3 rounded-[var(--m-r-card-sheet)] bg-m-card px-4 py-2.5 text-left transition-[box-shadow,opacity] duration-180 ease-out {cardRingClass('remote-summary')} active:bg-m-bg/60 active:opacity-75"
						onfocusin={() => (activeCard = 'remote-summary')}
						onclick={(e) => {
							blurOutsideInput(e.currentTarget);
							advancedOpen = false;
							activeCard = 'remote-source';
						}}
					>
						<span class="min-w-0 flex-1">
							<span class="block truncate text-[16px] leading-[22px] font-medium text-m-text">
								{effectiveRemoteName}
							</span>
							<span class="font-num tnum block truncate text-[13px] leading-[18px] font-normal text-m-sub">
								{remoteSource.trim() || '未填写订阅链接'} · {formatIntervalLabel(autoUpdateHours)}{detected?.valid
									? ` · ${detected.label}`
									: ''}
							</span>
						</span>
						<ChevronDown size={16} strokeWidth={2} class="flex-none text-m-muted" aria-hidden="true" />
					</button>

					<!-- Expanded Advanced Options Card -->
					<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
					<div
						data-active-card={activeCard === 'remote-advanced' ? 'true' : undefined}
						class="mb-3 overflow-hidden rounded-[var(--m-r-card-sheet)] bg-m-card transition-[box-shadow] duration-180 ease-out {cardRingClass('remote-advanced')}"
						onfocusin={() => (activeCard = 'remote-advanced')}
						onclick={(e) => activateNonInputCard('remote-advanced', e)}
					>
						<button
							data-slot="surface-button"
							type="button"
							aria-expanded={true}
							class="flex min-h-[48px] w-full items-center justify-between gap-2 border-b-[0.5px] border-m-line px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
							onclick={() => {
								advancedOpen = false;
								activeCard = 'remote-source';
							}}
						>
							<span class="text-[16px] leading-[22px] font-normal text-m-text">高级选项</span>
							<span class="flex items-center gap-1 text-[13px] leading-[18px] font-normal text-m-sub">
								<span>收起</span>
								<ChevronUp size={16} strokeWidth={2} class="text-m-dim" aria-hidden="true" />
							</span>
						</button>

						{#if isRemoteUrlMode}
						<!-- User-Agent -->
						<div class="border-b-[0.5px] border-m-line">
							<button
								data-slot="surface-button"
								type="button"
								aria-expanded={uaPickerOpen}
								class="flex min-h-[52px] w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
								onclick={() => (uaPickerOpen = !uaPickerOpen)}
							>
								<span class="min-w-0 flex-1">
									<span class="block text-[16px] leading-[22px] font-normal text-m-text">User-Agent</span>
									<span class="font-num tnum block truncate text-[13px] leading-[18px] font-normal text-m-sub">
										{formatSubscriptionUserAgentLabel(userAgent, { url: remoteSource })}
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
											aria-pressed={selected}
											class="m-divider-row flex min-h-[48px] w-full items-center justify-between gap-3 px-4 py-2 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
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
						</div>

						<!-- 1. Node Filter -->
						<label class="block min-h-[52px] border-b-[0.5px] border-m-line px-4 py-2 transition-colors focus-within:bg-m-fill/60">
							<span class="block text-[13px] leading-[18px] font-normal text-m-sub">节点过滤</span>
							<Input
								id="profile-add-node-filter"
								type="text"
								bind:value={nodeFilter}
								placeholder="关键词或排除规则，如 香港|日本,!过期"
								autocomplete="off"
								autocapitalize="off"
								spellcheck={false}
								class={INLINE_INPUT_CLASS}
							/>
						</label>

						<!-- 2. Website URL -->
						<div class="min-h-[52px] border-b-[0.5px] border-m-line px-4 py-2 transition-colors focus-within:bg-m-fill/60">
							<label for="profile-add-website-url" class="block text-[13px] leading-[18px] font-normal text-m-sub">
								官网
							</label>
							<Input
								id="profile-add-website-url"
								type="url"
								inputmode="url"
								bind:value={websiteUrl}
								oninput={() => {
									submitError = null;
								}}
								placeholder="https://example.com"
								autocomplete="off"
								autocapitalize="off"
								spellcheck={false}
								aria-invalid={!websiteUrlValidation.ok}
								class={`${INLINE_INPUT_CLASS} font-num tnum`}
							/>
							{#if !websiteUrlValidation.ok}
								<p class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-red-text" role="alert">
									{websiteUrlValidation.error}
								</p>
							{/if}
						</div>

						<!-- 3. Decrypt Password -->
						<label class="block min-h-[52px] border-b-[0.5px] border-m-line px-4 py-2 transition-colors focus-within:bg-m-fill/60">
							<span class="block text-[13px] leading-[18px] font-normal text-m-sub">解密密码</span>
							<Input
								id="profile-add-decrypt-password"
								type="password"
								bind:value={decryptPassword}
								placeholder="留空表示未加密"
								autocomplete="new-password"
								autocapitalize="off"
								spellcheck={false}
								class={INLINE_INPUT_CLASS}
							/>
						</label>

						<!-- 4. Reload After Update -->
						<div class="flex min-h-[52px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
							<div class="min-w-0 flex-1">
								<div class="text-[15px] leading-[21px] font-normal text-m-text">更新后重新加载</div>
								<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
									当前配置更新后自动生效
								</div>
							</div>
							<Switch
								size="ios"
								aria-label="更新后重新加载"
								bind:checked={reloadAfterUpdate}
								disabled={submitting}
							/>
						</div>

						<!-- 5. Probe After Update -->
						<div class="flex min-h-[52px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
							<div class="min-w-0 flex-1">
								<div class="text-[15px] leading-[21px] font-normal text-m-text">更新后测延迟</div>
								<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
									更新完自动测一次节点速度
								</div>
							</div>
							<Switch
								size="ios"
								aria-label="更新后测延迟"
								checked={probeAfterUpdate}
								onCheckedChange={handleProbeAfterUpdateChange}
								disabled={submitting}
							/>
						</div>

						<!-- 6. Send Device ID -->
						<div class="flex min-h-[52px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
							<div class="min-w-0 flex-1">
								<div class="text-[15px] leading-[21px] font-normal text-m-text">发送设备标识</div>
								<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
									仅发送匿名随机标识，不含个人信息
								</div>
							</div>
							<Switch
								size="ios"
								aria-label="发送设备标识"
								bind:checked={sendDeviceId}
								disabled={submitting}
							/>
						</div>

						<!-- 7. Fetch Site Icon -->
						<div class="flex min-h-[52px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
							<div class="min-w-0 flex-1">
								<div class="text-[15px] leading-[21px] font-normal text-m-text">获取网站图标</div>
								<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
									开启后自动获取订阅网站图标，失败时使用默认图标
								</div>
							</div>
							<Switch
								size="ios"
								aria-label="获取网站图标"
								bind:checked={fetchSiteIcon}
								disabled={submitting}
							/>
						</div>
						{/if}

						<!-- 8. Preserve Subscription Rules -->
						<div class="flex min-h-[52px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
							<div class="min-w-0 flex-1">
								<div class="text-[15px] leading-[21px] font-normal text-m-text">保留订阅自带分流规则</div>
								<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
									关闭则改用客户端默认规则
								</div>
							</div>
							<Switch
								size="ios"
								aria-label="保留订阅自带分流规则"
								bind:checked={preserveRules}
								disabled={submitting}
							/>
						</div>

						<!-- 9. Prefer Profile DNS -->
						<div class="flex min-h-[52px] items-center justify-between gap-3 px-4 py-2.5">
							<div class="min-w-0 flex-1">
								<div class="text-[15px] leading-[21px] font-normal text-m-text">优先使用配置自带 DNS</div>
								<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
									开启后优先使用订阅里的 DNS
								</div>
							</div>
							<Switch
								size="ios"
								aria-label="优先使用配置自带 DNS"
								bind:checked={preferProfileDns}
								disabled={submitting}
							/>
						</div>
					</div>
				{/if}
			</div>

			<!-- Sticky Primary Submit Footer with Smooth Fade & Scroll Hairline (P-01, P-06) -->
			<div
				class="relative shrink-0 border-t-[0.5px] {remoteFooterHasBorder
					? 'border-m-edge'
					: 'border-transparent'} bg-m-sheet pt-3 transition-colors duration-150"
			>
				{#if remoteFooterHasBorder}
					<div
						class="pointer-events-none absolute inset-x-0 -top-4 h-4 bg-gradient-to-b from-transparent to-m-sheet"
						aria-hidden="true"
					></div>
				{/if}
				{@render formFeedback()}
				<button
					data-slot="surface-button"
					type="button"
					disabled={!canSubmitRemote}
					class="flex h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
					onclick={() => void handleSubmitRemote()}
				>
					{submitting ? (mobileApp.activeImportStageLabel ?? '正在导入…') : '导入订阅'}
				</button>
			</div>
		{:else}
			<div
				use:trackFooterBorder={(visible) => (localFooterHasBorder = visible)}
				class="-mx-2 min-h-0 flex-1 overflow-y-auto px-2 pt-1.5 pb-8 [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
			>
				<!-- Local Tab: 3-Row Action Group (P-03: entry list, no active ring) -->
				<div
					class="m-divider-list m-divider-inset-text mb-3 overflow-hidden rounded-[var(--m-r-card-sheet)] bg-m-card shadow-(--m-card-shadow)"
				>
					<button
						data-slot="surface-button"
						type="button"
						class="m-divider-row flex min-h-[60px] w-full items-center gap-3.5 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						disabled={submitting}
						onclick={() => fileInputRef?.click()}
					>
						<span
							class="grid size-10 flex-none place-items-center rounded-xl bg-m-fill text-m-body"
							aria-hidden="true"
						>
							<FileText size={20} strokeWidth={1.75} />
						</span>
						<span class="min-w-0 flex-1">
							<span class="block text-[16px] leading-[22px] font-normal text-m-text">从文件导入</span>
							<span class="font-num tnum block truncate text-[13px] leading-[18px] font-normal text-m-sub">
								{#if pickedFile}
									已选：{pickedFile.name}（{pickedFile.sizeKb} KB）
								{:else}
									YAML 配置或 Zero JSON 文件
								{/if}
							</span>
						</span>
						<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
					</button>

					<button
						data-slot="surface-button"
						type="button"
						class="m-divider-row flex min-h-[60px] w-full items-center gap-3.5 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={() => {
							const preserve = localPreserveRules;
							const preferDns = localPreferProfileDns;
							mobileNav.open('import-clipboard', {
								preserveRules: preserve ? '1' : '0',
								preferProfileDns: preferDns ? '1' : '0',
							});
						}}
					>
						<span
							class="grid size-10 flex-none place-items-center rounded-xl bg-m-fill text-m-body"
							aria-hidden="true"
						>
							<Clipboard size={20} strokeWidth={1.75} />
						</span>
						<span class="min-w-0 flex-1">
							<span class="block text-[16px] leading-[22px] font-normal text-m-text">从剪贴板</span>
							<span class="block truncate text-[13px] leading-[18px] font-normal text-m-sub">
								已复制的链接、YAML 或 Zero JSON
							</span>
						</span>
						<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
					</button>

					<button
						data-slot="surface-button"
						type="button"
						disabled={submitting}
						class="m-divider-row flex min-h-[60px] w-full items-center gap-3.5 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
						onclick={() => void handleCreateEmptyLocal()}
					>
						<span
							class="grid size-10 flex-none place-items-center rounded-xl bg-m-fill text-m-body"
							aria-hidden="true"
						>
							<Plus size={20} strokeWidth={1.75} />
						</span>
						<span class="min-w-0 flex-1">
							<span class="block text-[16px] leading-[22px] font-normal text-m-text">新建空配置</span>
							<span class="block truncate text-[13px] leading-[18px] font-normal text-m-sub">
								先创建一个本地配置，稍后再加节点
							</span>
						</span>
						<ChevronRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
					</button>
				</div>

				<Input
					bind:ref={fileInputRef}
					type="file"
					accept=".yaml,.yml,.json,.txt"
					aria-label="选择本地配置文件"
					onchange={handleLocalFileChange}
					class="sr-only"
				/>

				<!-- Local Name Card -->
				<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
				<div
					data-active-card={activeCard === 'local-name' ? 'true' : undefined}
					class="mb-3 rounded-[var(--m-r-card-sheet)] bg-m-card px-4 pt-3 pb-2.5 transition-[box-shadow] duration-180 ease-out {cardRingClass('local-name')}"
					onfocusin={() => (activeCard = 'local-name')}
					onclick={(e) => activateInputCard('local-name', 'profile-add-local-name', e)}
				>
					<div class="flex items-center justify-between gap-2">
						<label
							for="profile-add-local-name"
							class="block text-[13px] leading-[18px] font-normal text-m-sub"
						>
							名称
						</label>
						{#if activeCard === 'local-name' || localName.length > 0}
							<span class="font-num tnum text-[12px] leading-[17px] font-normal text-m-muted">
								{localName.length} / {MAX_PROFILE_NAME_LENGTH}
							</span>
						{/if}
					</div>
					<Input
						id="profile-add-local-name"
						type="text"
						maxlength={MAX_PROFILE_NAME_LENGTH}
						bind:value={localName}
						oninput={() => { autoLocalName = ''; submitError = null; }}
						placeholder="可选，选文件后默认使用文件名"
						autocomplete="off"
						class="mt-1 h-7 min-h-7 border-0 bg-transparent px-0 py-0 text-[16px] leading-[22px] font-normal text-m-text shadow-none placeholder:font-normal placeholder:text-m-placeholder focus-visible:border-transparent focus-visible:shadow-none"
					/>
				</div>

				<!-- Local Collapsible Advanced Options -->
				<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
				<div
					data-active-card={activeCard === 'local-advanced' ? 'true' : undefined}
					class="mb-3 overflow-hidden rounded-[var(--m-r-card-sheet)] bg-m-card transition-[box-shadow] duration-180 ease-out {cardRingClass('local-advanced')}"
					onfocusin={() => (activeCard = 'local-advanced')}
					onclick={(e) => activateNonInputCard('local-advanced', e)}
				>
					<button
						data-slot="surface-button"
						type="button"
						aria-expanded={localAdvancedOpen}
						class="flex min-h-[48px] w-full items-center justify-between gap-2 px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={() => (localAdvancedOpen = !localAdvancedOpen)}
					>
						<span class="text-[16px] leading-[22px] font-normal text-m-text">高级选项</span>
						<span class="flex items-center gap-1 text-[13px] leading-[18px] font-normal text-m-sub">
							<span>{localAdvancedOpen ? '收起' : '不常用设置'}</span>
							{#if localAdvancedOpen}
								<ChevronUp size={16} strokeWidth={2} class="text-m-dim" aria-hidden="true" />
							{:else}
								<ChevronDown size={16} strokeWidth={2} class="text-m-dim" aria-hidden="true" />
							{/if}
						</span>
					</button>

					{#if localAdvancedOpen}
						<div class="m-divider-list m-divider-inset-text border-t-[0.5px] border-m-line">
							<div class="m-divider-row flex min-h-[52px] items-center justify-between gap-3 px-4 py-2.5">
								<div class="min-w-0 flex-1">
									<div class="text-[15px] leading-[20px] font-normal text-m-text">保留配置自带分流规则</div>
									<div class="text-[12px] leading-[17px] font-normal text-m-muted">
										关闭则改用客户端默认规则
									</div>
								</div>
								<Switch
									size="ios"
									aria-label="保留配置自带分流规则"
									bind:checked={localPreserveRules}
									disabled={submitting}
								/>
							</div>
							<div class="m-divider-row flex min-h-[52px] items-center justify-between gap-3 px-4 py-2.5">
								<div class="min-w-0 flex-1">
									<div class="text-[15px] leading-[20px] font-normal text-m-text">优先使用配置自带 DNS</div>
									<div class="text-[12px] leading-[17px] font-normal text-m-muted">
										开启后优先使用配置里的 DNS
									</div>
								</div>
								<Switch
									size="ios"
									aria-label="优先使用配置自带 DNS"
									bind:checked={localPreferProfileDns}
									disabled={submitting}
								/>
							</div>
						</div>
					{/if}
				</div>

				<p class="px-1.5 pb-1 text-[12px] leading-[17px] font-normal text-m-muted">
					本地配置不会自动更新。<br />
					支持导入 YAML 或 Zero JSON 文件。
				</p>
			</div>

			{#if pickedFile || feedback}
				<div
					class="relative shrink-0 border-t-[0.5px] {localFooterHasBorder
						? 'border-m-edge'
						: 'border-transparent'} bg-m-sheet pt-3 transition-colors duration-150"
				>
					{#if localFooterHasBorder}
						<div
							class="pointer-events-none absolute inset-x-0 -top-4 h-4 bg-gradient-to-b from-transparent to-m-sheet"
							aria-hidden="true"
						></div>
					{/if}
					{@render formFeedback()}
					{#if pickedFile}
						<button
							data-slot="surface-button"
							type="button"
							disabled={!canSubmitLocalFile}
							class="flex h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
							onclick={() => void handleSubmitLocalFile()}
						>
							{submitting ? (mobileApp.activeImportStageLabel ?? '正在导入…') : '添加所选文件'}
						</button>
					{/if}
				</div>
			{/if}
		{/if}
	</Sheet.Content>
</Sheet.Root>

<QrScanSheet bind:open={qrScanOpen} onDetected={handleQrDetected} />
