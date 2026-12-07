<script lang="ts">
	import {
		Check,
		ChevronDown,
		ChevronRight,
		ChevronUp,
		Clipboard,
		ClipboardPaste,
		FileText,
		Plus,
		ScanLine,
	} from '@lucide/svelte';
	import * as Segmented from '$lib/components/AppSegmentedControl';
	import { Input } from '$lib/components/ui/input';
	import { Textarea } from '$lib/components/ui/textarea';
	import * as Sheet from '$lib/components/ui/sheet';
	import { Switch } from '$lib/components/ui/switch';
	import {
		clampProfileName,
		deriveSubscriptionNameFromUrl,
		formatSubscriptionUserAgentLabel,
		MAX_PROFILE_NAME_LENGTH,
		SUBSCRIPTION_USER_AGENT_PRESETS,
	} from '$lib/features/mobile-v2/helpers';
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
	import QrScanSheet from './QrScanSheet.svelte';

	type AddTab = 'remote' | 'local';
	type UpdateIntervalOption = 0 | 6 | 12 | 24 | 168;
	type DetectedFormat = DetectedImportSourceFormat;

	const INTERVAL_OPTIONS: Array<{ value: UpdateIntervalOption; label: string }> = [
		{ value: 0, label: '关闭' },
		{ value: 6, label: '每 6 小时' },
		{ value: 12, label: '每 12 小时' },
		{ value: 24, label: '每 24 小时' },
		{ value: 168, label: '每 7 天' },
	];

	const INLINE_INPUT_CLASS =
		'h-10 w-full rounded-none border-0 bg-transparent p-0 text-[15px] leading-[22px] font-normal text-m-text shadow-none caret-m-blue placeholder:text-m-dim focus-visible:border-0 focus-visible:shadow-none focus-visible:ring-0 aria-[invalid=true]:text-m-red';

	let {
		open = $bindable(true),
		initialTab = 'remote',
		onOpenChange,
	}: {
		open?: boolean;
		initialTab?: AddTab;
		onOpenChange?: (v: boolean) => void;
	} = $props();

	let activeTab = $state<AddTab>('remote');
	let remoteSource = $state('');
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
	let removeFailedNodesAfterProbe = $state(false);
	let sendDeviceId = $state(false);
	let preserveRules = $state(true);
	let preferProfileDns = $state(false);
	let fetchSiteIcon = $state(false);
	let pendingSubscriptionId = $state<string | null>(null);

	// Local tab state
	let localName = $state('');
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

	$effect(() => {
		if (open) {
			activeTab = initialTab;
			clipboardError = null;
			submitError = null;
			intervalPickerOpen = false;
			uaPickerOpen = false;
			qrScanOpen = false;
		}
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
	const isRemoteUrlMode = $derived(!detected || detected.kind === 'url');
	const websiteUrlValidation = $derived(validateProfileWebsiteUrl(websiteUrl));
	const effectiveRemoteName = $derived(
		remoteName.trim() || deriveSubscriptionNameFromUrl(remoteSource) || '新订阅',
	);
	const canSubmitRemote = $derived(
		Boolean(detected?.valid) &&
			(detected?.kind !== 'url' || websiteUrlValidation.ok) &&
			!submitting,
	);
	const canSubmitLocalFile = $derived(Boolean(pickedFile) && !submitting);

	function handleProbeAfterUpdateChange(checked: boolean) {
		probeAfterUpdate = checked;
		if (!checked) {
			removeFailedNodesAfterProbe = false;
		}
	}

	function handleRemoveFailedNodesChange(checked: boolean) {
		removeFailedNodesAfterProbe = checked;
		if (checked) {
			probeAfterUpdate = true;
		}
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
		removeFailedNodesAfterProbe = false;
		sendDeviceId = false;
		preserveRules = true;
		preferProfileDns = false;
		fetchSiteIcon = false;
		pendingSubscriptionId = null;
		mobileApp.clearPendingImportSubscription();
		intervalPickerOpen = false;
		advancedOpen = false;
		localName = '';
		localAdvancedOpen = false;
		localPreserveRules = true;
		localPreferProfileDns = false;
		pickedFile = null;
		qrScanOpen = false;
		clipboardError = null;
		submitError = null;
	}

	function handleQrDetected(text: string) {
		clipboardError = null;
		submitError = null;
		remoteSource = text;
		syncRemoteNameFromSource(text);
	}

	async function handlePasteFromClipboard() {
		if (pasting) return;
		clipboardError = null;
		submitError = null;
		if (typeof navigator === 'undefined' || !navigator.clipboard?.readText) {
			clipboardError = '当前环境不支持读取系统剪贴板，请手动粘贴。';
			mobileApp.showToast('当前环境不支持读取系统剪贴板');
			return;
		}
		pasting = true;
		try {
			const text = (await navigator.clipboard.readText()).trim();
			if (!text) {
				clipboardError = '系统剪贴板为空，请先复制订阅链接或配置内容。';
				mobileApp.showToast('系统剪贴板为空');
				return;
			}
			remoteSource = text;
			syncRemoteNameFromSource(text);
			mobileApp.showToast('已从剪贴板粘贴');
		} catch {
			clipboardError = '无法读取系统剪贴板，请检查权限或长按输入框粘贴。';
			mobileApp.showToast('读取剪贴板失败，请检查权限');
		} finally {
			pasting = false;
		}
	}

	async function handleSubmitRemote() {
		if (!canSubmitRemote || !detected) return;
		const trimmed = remoteSource.trim();
		if (detected.kind === 'url' && !websiteUrlValidation.ok) {
			submitError = websiteUrlValidation.error;
			return;
		}
		submitError = null;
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
					removeFailedNodesAfterProbe: probeAfterUpdate ? removeFailedNodesAfterProbe : false,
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
		const input = event.currentTarget as HTMLInputElement | null;
		const file = input?.files?.[0];
		if (!file) return;
		submitError = null;
		try {
			const content = await file.text();
			const sizeKb = Math.max(1, Math.round(file.size / 1024));
			pickedFile = { name: file.name, content, sizeKb };
			if (!localName.trim()) {
				localName = clampProfileName(file.name.replace(/\.(yaml|yml|json|txt)$/i, ''));
			}
			mobileApp.showToast('已选择文件', file.name);
		} catch {
			submitError = '读取本地文件失败，请重新选择文件。';
			mobileApp.showToast('读取本地文件失败，请重试');
		} finally {
			if (input) input.value = '';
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
	<Sheet.Content variant="mobile" class="flex max-h-[88dvh] flex-col overflow-hidden">
		<Sheet.Title class="mb-3 text-center text-[20px] leading-[1.3] font-semibold tracking-[-0.02em] text-m-text">
			添加配置
		</Sheet.Title>

		<!-- Pinned Remote / Local Segmented Control -->
		<div class="mb-3 shrink-0">
			<Segmented.Root
				variant="mobile"
				value={activeTab}
				onValueChange={(val) => {
					if (val === 'remote' || val === 'local') {
						activeTab = val;
						clipboardError = null;
						submitError = null;
					}
				}}
				aria-label="配置来源"
			>
				<Segmented.Item value="remote" size="mobile">远程</Segmented.Item>
				<Segmented.Item value="local" size="mobile">本地</Segmented.Item>
			</Segmented.Root>
		</div>

		{#if submitError}
			<p
				class="mb-2.5 shrink-0 rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[1.45] font-medium text-m-red"
				role="alert"
			>
				{submitError}
			</p>
		{/if}

		{#if activeTab === 'remote'}
			<div class="min-h-0 flex-1 overflow-y-auto pb-8">
				{#if !advancedOpen}
					<!-- Blue-ringed Subscription URL / Content Card -->
					<div
						class="mb-3 rounded-2xl border-[1.5px] border-m-blue/45 bg-m-card px-4 pt-3 pb-2 shadow-[0_0_0_3px_rgba(0,122,255,0.08)] focus-within:border-m-blue m-dark:shadow-[0_0_0_3px_rgba(61,155,255,0.14)] m-orange:shadow-[0_0_0_3px_rgba(191,63,10,0.08)] m-pink:shadow-[0_0_0_3px_rgba(176,36,90,0.08)] m-lavender:shadow-[0_0_0_3px_rgba(82,66,184,0.08)]"
					>
						<label
							for="profile-add-remote-source"
							class="block text-[12px] leading-[1.3] font-medium text-m-muted"
						>
							订阅链接或内容
						</label>
						<div class="mt-0.5 -mr-1.5 flex items-center gap-0.5">
							<Textarea
								id="profile-add-remote-source"
								rows={1}
								bind:value={remoteSource}
								oninput={() => syncRemoteNameFromSource(remoteSource)}
								placeholder="https://example.com/sub"
								autocomplete="off"
								autocapitalize="off"
								spellcheck={false}
								class="max-h-24 min-h-11 min-w-0 flex-1 resize-none border-0 bg-transparent px-0 py-2.5 text-[15px] leading-[1.4] font-medium text-m-text shadow-none outline-none placeholder:truncate placeholder:font-normal placeholder:text-m-dim focus-visible:border-transparent focus-visible:shadow-none focus-visible:outline-none"
							/>
							<button
								data-slot="surface-button"
								type="button"
								disabled={pasting || submitting}
								aria-label="从剪贴板粘贴"
								class="grid size-11 flex-none place-items-center rounded-xl text-m-blue transition-opacity duration-150 active:bg-m-blue-soft/60 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
								onclick={() => void handlePasteFromClipboard()}
							>
								<ClipboardPaste size={19} strokeWidth={1.75} aria-hidden="true" />
							</button>
							<button
								data-slot="surface-button"
								type="button"
								disabled={submitting}
								aria-label="扫码添加订阅"
								class="grid size-11 flex-none place-items-center rounded-xl text-m-blue transition-opacity duration-150 active:bg-m-blue-soft/60 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
								onclick={() => {
									clipboardError = null;
									submitError = null;
									qrScanOpen = true;
								}}
							>
								<ScanLine size={19} strokeWidth={1.75} aria-hidden="true" />
							</button>
						</div>
					</div>

					{#if clipboardError}
						<p class="mb-2.5 px-1.5 text-[12px] leading-[1.4] font-medium text-m-red" role="alert">
							{clipboardError}
						</p>
					{/if}

					<!-- Name Card -->
					<div class="mb-3 rounded-2xl bg-m-card px-4 pt-3 pb-2 shadow-(--m-card-shadow)">
						<div class="flex items-center justify-between gap-2">
							<label
								for="profile-add-remote-name"
								class="block text-[12px] leading-[1.3] font-medium text-m-muted"
							>
								名称
							</label>
							<span class="font-num tnum text-[11px] leading-[1.3] font-normal text-m-muted">
								{remoteName.length} / {MAX_PROFILE_NAME_LENGTH}
							</span>
						</div>
						<Input
							id="profile-add-remote-name"
							type="text"
							maxlength={MAX_PROFILE_NAME_LENGTH}
							bind:value={remoteName}
							oninput={() => {
								lastAutoFilledRemoteName = '';
							}}
							placeholder="留空自动从链接识别"
							autocomplete="off"
							class="mt-0.5 h-11 border-0 bg-transparent px-0 text-[15px] font-medium text-m-text shadow-none placeholder:font-normal placeholder:text-m-dim focus-visible:border-transparent focus-visible:shadow-none"
						/>
					</div>

					<!-- Auto-update Interval Card -->
					<div class="mb-3 overflow-hidden rounded-2xl bg-m-card shadow-(--m-card-shadow)">
						<button
							data-slot="surface-button"
							type="button"
							aria-expanded={intervalPickerOpen}
							class="flex min-h-[60px] w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
							onclick={() => (intervalPickerOpen = !intervalPickerOpen)}
						>
							<span class="min-w-0 flex-1">
								<span class="block text-[12px] leading-[1.3] font-medium text-m-muted">自动更新</span>
								<span class="font-num tnum mt-0.5 block text-[15px] leading-[1.35] font-medium text-m-text">
									{formatIntervalLabel(autoUpdateHours)}
								</span>
							</span>
							<ChevronRight
								size={17}
								strokeWidth={1.75}
								class="flex-none text-m-dim transition-transform duration-150 {intervalPickerOpen ? 'rotate-90' : ''}"
								aria-hidden="true"
							/>
						</button>

						{#if intervalPickerOpen}
							<div class="border-t-[0.5px] border-m-line">
								{#each INTERVAL_OPTIONS as option (option.value)}
									{@const selected = autoUpdateHours === option.value}
									<button
										data-slot="surface-button"
										type="button"
										aria-pressed={selected}
										class="flex min-h-[44px] w-full items-center justify-between border-b-[0.5px] border-m-line px-4 py-2 text-left text-[14px] last:border-b-0 transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 {selected
											? 'font-semibold text-m-blue'
											: 'font-normal text-m-text'}"
										onclick={() => {
											autoUpdateHours = option.value;
											intervalPickerOpen = false;
										}}
									>
										<span class="font-num tnum">{option.label}</span>
										{#if selected}
											<Check size={16} strokeWidth={1.75} class="text-m-blue" aria-hidden="true" />
										{/if}
									</button>
								{/each}
							</div>
						{/if}
					</div>

					<!-- Use Proxy Switch Card -->
					<div class="mb-3 overflow-hidden rounded-2xl bg-m-card shadow-(--m-card-shadow)">
						<div class="flex min-h-[56px] items-center justify-between gap-3 px-4 py-2.5">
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
							/>
						</div>
					</div>

					<!-- Format Recognition Row -->
					{#if detected}
						<div
							class="mb-3 flex items-center gap-1.5 px-1.5 text-[12px] leading-[1.4] {detected.valid
								? 'text-m-muted'
								: 'text-m-amber'}"
						>
							{#if detected.valid}
								<Check size={14} strokeWidth={1.75} class="flex-none text-m-muted" aria-hidden="true" />
								<span class="font-num tnum min-w-0 truncate">已识别：{detected.label}</span>
							{:else}
								<span class="min-w-0 truncate">{detected.label}</span>
							{/if}
						</div>
					{/if}

					<!-- Collapsed Advanced Options Card -->
					<div class="mb-3 overflow-hidden rounded-2xl bg-m-card shadow-(--m-card-shadow)">
						<button
							data-slot="surface-button"
							type="button"
							aria-expanded={false}
							class="flex min-h-[52px] w-full items-center justify-between gap-2 px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
							onclick={() => (advancedOpen = true)}
						>
							<span class="text-[15px] leading-[1.35] font-semibold text-m-text">高级选项</span>
							<span class="flex items-center gap-1 text-[13px] font-normal text-m-muted">
								<span>不常用设置</span>
								<ChevronDown size={16} strokeWidth={1.75} aria-hidden="true" />
							</span>
						</button>
					</div>

					<p class="px-1.5 pb-1 text-[12px] leading-[1.45] font-normal text-m-muted">
						支持订阅链接、Clash YAML、sing-box、Surge、节点链接与 Base64。
					</p>
				{:else}
					<!-- Compact Top Summary Card -->
					<button
						data-slot="surface-button"
						type="button"
						class="mb-3 flex min-h-[56px] w-full items-center justify-between gap-3 rounded-2xl bg-m-card px-4 py-3 text-left shadow-(--m-card-shadow) transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={() => (advancedOpen = false)}
					>
						<span class="min-w-0 flex-1">
							<span class="block truncate text-[15px] leading-[1.3] font-semibold text-m-text">
								{effectiveRemoteName}
							</span>
							<span class="font-num tnum mt-0.5 block truncate text-[12px] leading-[1.35] font-normal text-m-muted">
								{remoteSource.trim() || '未填写订阅链接'} · {formatIntervalLabel(autoUpdateHours)}{detected?.valid
									? ` · ${detected.label}`
									: ''}
							</span>
						</span>
						<ChevronDown size={16} strokeWidth={1.75} class="flex-none text-m-muted" aria-hidden="true" />
					</button>

					<!-- Expanded Advanced Options Card -->
					<div class="mb-3 overflow-hidden rounded-2xl bg-m-card shadow-(--m-card-shadow)">
						<button
							data-slot="surface-button"
							type="button"
							aria-expanded={true}
							class="flex min-h-[48px] w-full items-center justify-between gap-2 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
							onclick={() => (advancedOpen = false)}
						>
							<span class="text-[15px] leading-[1.35] font-semibold text-m-text">高级选项</span>
							<span class="flex items-center gap-1 text-[13px] font-normal text-m-muted">
								<span>收起</span>
								<ChevronUp size={16} strokeWidth={1.75} aria-hidden="true" />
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
									<span class="block text-[15px] leading-[1.35] font-normal text-m-text">User-Agent</span>
									<span class="font-num tnum mt-0.5 block truncate text-[12px] leading-[1.35] font-normal text-m-muted">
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
											aria-pressed={selected}
											class="flex min-h-[44px] w-full items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2 text-left text-[14px] last:border-b-0 transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 {selected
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
						</div>

						<!-- 1. Node Filter -->
						<label class="block min-h-[52px] border-b-[0.5px] border-m-line px-4 py-2 transition-colors focus-within:bg-m-fill/60">
							<span class="block text-[12px] leading-[1.3] font-medium text-m-muted">节点过滤</span>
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
							<label for="profile-add-website-url" class="block text-[12px] leading-[1.3] font-medium text-m-muted">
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
								<p class="mt-0.5 text-[12px] leading-[1.35] font-normal text-m-red" role="alert">
									{websiteUrlValidation.error}
								</p>
							{/if}
						</div>

						<!-- 3. Decrypt Password -->
						<label class="block min-h-[52px] border-b-[0.5px] border-m-line px-4 py-2 transition-colors focus-within:bg-m-fill/60">
							<span class="block text-[12px] leading-[1.3] font-medium text-m-muted">解密密码</span>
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

						<!-- 6. Remove Failed Nodes After Probe -->
						<div class="flex min-h-[52px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
							<div class="min-w-0 flex-1">
								<div class="text-[15px] leading-[21px] font-normal text-m-text">自动移除延迟失败的节点</div>
								<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
									测完自动删掉连不上的节点
								</div>
							</div>
							<Switch
								size="ios"
								aria-label="自动移除延迟失败的节点"
								checked={removeFailedNodesAfterProbe}
								onCheckedChange={handleRemoveFailedNodesChange}
								disabled={submitting}
							/>
						</div>

						<!-- 7. Send Device ID -->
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

						<!-- 8. Fetch Site Icon -->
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

			<!-- Sticky Primary Submit Footer with Crisp Hairline -->
			<div class="shrink-0 border-t-[0.5px] border-black/[0.08] m-dark:border-m-edge m-orange:border-m-edge m-pink:border-m-edge m-lavender:border-m-edge bg-m-bg/95 pt-3">
				<button
					data-slot="surface-button"
					type="button"
					disabled={!canSubmitRemote}
					class="flex h-[50px] w-full items-center justify-center rounded-xl bg-m-accent-solid text-[16px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
					onclick={() => void handleSubmitRemote()}
				>
					{submitting ? '正在添加…' : '添加'}
				</button>
			</div>
		{:else}
			<div class="min-h-0 flex-1 overflow-y-auto pb-8">
				<!-- Local Tab: 3-Row Action Group -->
				<div class="mb-3 overflow-hidden rounded-2xl bg-m-card shadow-(--m-card-shadow)">
					<button
						data-slot="surface-button"
						type="button"
						class="flex min-h-[66px] w-full items-center gap-3.5 border-b-[0.5px] border-m-line px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={() => fileInputRef?.click()}
					>
						<span
							class="grid size-10 flex-none place-items-center rounded-xl bg-m-bg text-m-body"
							aria-hidden="true"
						>
							<FileText size={20} strokeWidth={1.75} />
						</span>
						<span class="min-w-0 flex-1">
							<span class="block text-[15px] leading-[1.35] font-medium text-m-text">从文件导入</span>
							<span class="font-num tnum mt-0.5 block truncate text-[12px] leading-[1.4] font-normal text-m-muted">
								{#if pickedFile}
									已选：{pickedFile.name}（{pickedFile.sizeKb} KB）
								{:else}
									YAML 配置或 Zero JSON 文件
								{/if}
							</span>
						</span>
						<ChevronRight size={17} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
					</button>

					<button
						data-slot="surface-button"
						type="button"
						class="flex min-h-[66px] w-full items-center gap-3.5 border-b-[0.5px] border-m-line px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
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
							class="grid size-10 flex-none place-items-center rounded-xl bg-m-bg text-m-body"
							aria-hidden="true"
						>
							<Clipboard size={20} strokeWidth={1.75} />
						</span>
						<span class="min-w-0 flex-1">
							<span class="block text-[15px] leading-[1.35] font-medium text-m-text">从剪贴板</span>
							<span class="mt-0.5 block truncate text-[12px] leading-[1.4] font-normal text-m-muted">
								已复制的链接、YAML 或 Zero JSON
							</span>
						</span>
						<ChevronRight size={17} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
					</button>

					<button
						data-slot="surface-button"
						type="button"
						disabled={submitting}
						class="flex min-h-[66px] w-full items-center gap-3.5 px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45"
						onclick={() => void handleCreateEmptyLocal()}
					>
						<span
							class="grid size-10 flex-none place-items-center rounded-xl bg-m-bg text-m-body"
							aria-hidden="true"
						>
							<Plus size={20} strokeWidth={1.75} />
						</span>
						<span class="min-w-0 flex-1">
							<span class="block text-[15px] leading-[1.35] font-medium text-m-text">新建空配置</span>
							<span class="mt-0.5 block truncate text-[12px] leading-[1.4] font-normal text-m-muted">
								先创建一个本地配置，稍后再加节点
							</span>
						</span>
						<ChevronRight size={17} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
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
				<div class="mb-3 rounded-2xl bg-m-card px-4 pt-3 pb-2 shadow-(--m-card-shadow)">
					<div class="flex items-center justify-between gap-2">
						<label
							for="profile-add-local-name"
							class="block text-[12px] leading-[1.3] font-medium text-m-muted"
						>
							名称
						</label>
						<span class="font-num tnum text-[11px] leading-[1.3] font-normal text-m-muted">
							{localName.length} / {MAX_PROFILE_NAME_LENGTH}
						</span>
					</div>
					<Input
						id="profile-add-local-name"
						type="text"
						maxlength={MAX_PROFILE_NAME_LENGTH}
						bind:value={localName}
						placeholder="可选，选文件后默认使用文件名"
						autocomplete="off"
						class="mt-0.5 h-11 border-0 bg-transparent px-0 text-[15px] font-medium text-m-text shadow-none placeholder:font-normal placeholder:text-m-dim focus-visible:border-transparent focus-visible:shadow-none"
					/>
				</div>

				<!-- Local Collapsible Advanced Options -->
				<div class="mb-3 overflow-hidden rounded-2xl bg-m-card shadow-(--m-card-shadow)">
					<button
						data-slot="surface-button"
						type="button"
						aria-expanded={localAdvancedOpen}
						class="flex min-h-[52px] w-full items-center justify-between gap-2 px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={() => (localAdvancedOpen = !localAdvancedOpen)}
					>
						<span class="text-[15px] leading-[1.35] font-semibold text-m-text">高级选项</span>
						<span class="flex items-center gap-1 text-[13px] font-normal text-m-muted">
							<span>{localAdvancedOpen ? '收起' : '不常用设置'}</span>
							{#if localAdvancedOpen}
								<ChevronUp size={16} strokeWidth={1.75} aria-hidden="true" />
							{:else}
								<ChevronDown size={16} strokeWidth={1.75} aria-hidden="true" />
							{/if}
						</span>
					</button>

					{#if localAdvancedOpen}
						<div class="border-t-[0.5px] border-m-line">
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
									bind:checked={localPreserveRules}
									disabled={submitting}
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
									bind:checked={localPreferProfileDns}
									disabled={submitting}
								/>
							</div>
						</div>
					{/if}
				</div>

				<p class="px-1.5 pb-1 text-[12px] leading-[1.45] font-normal text-m-muted">
					本地配置不会自动更新。<br />
					支持导入 YAML 或 Zero JSON 文件。
				</p>
			</div>

			{#if pickedFile}
				<div class="shrink-0 border-t-[0.5px] border-black/[0.08] m-dark:border-m-edge m-orange:border-m-edge m-pink:border-m-edge m-lavender:border-m-edge bg-m-bg/95 pt-3">
					<button
						data-slot="surface-button"
						type="button"
						disabled={!canSubmitLocalFile}
						class="flex h-[50px] w-full items-center justify-center rounded-xl bg-m-accent-solid text-[16px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
						onclick={() => void handleSubmitLocalFile()}
					>
						{submitting ? '正在导入…' : '添加所选文件'}
					</button>
				</div>
			{/if}
		{/if}
	</Sheet.Content>
</Sheet.Root>

<QrScanSheet bind:open={qrScanOpen} onDetected={handleQrDetected} />
