<script lang="ts">
	import { onDestroy } from 'svelte';
	import {
		Check,
		ChevronDown,
		ChevronRight,
		ChevronUp,
		Copy,
		ExternalLink,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import RefreshArrowIcon from '$lib/components/mobile-v2/icons/RefreshArrowIcon.svelte';
	import { copyTextToClipboard } from '$lib/services/clipboard';
	import { openExternalUrl } from '$lib/services/platform';
	import {
		AUTO_SUBSCRIPTION_USER_AGENT_SUMMARY,
		formatLocalProfileImportTime,
		formatRelativeUpdated,
		formatSubscriptionTraffic,
		formatSubscriptionUserAgentLabel,
		isSubscriptionUserAgentPreset,
		MAX_PROFILE_NAME_LENGTH,
		SUBSCRIPTION_USER_AGENT_PRESETS,
	} from '$lib/features/mobile-v2/helpers';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import {
		formatMobileErrorMessage,
		mobileApp,
		validateProfileWebsiteUrl,
	} from '$lib/features/mobile-v2/state.svelte';

	const INLINE_INPUT_CLASS =
		'h-10 w-full rounded-none border-0 bg-transparent p-0 text-[16px] leading-[22px] font-normal text-m-text shadow-none caret-m-blue placeholder:text-m-placeholder focus-visible:border-0 focus-visible:shadow-none focus-visible:ring-0 aria-[invalid=true]:text-m-red-text';

	let {
		profileId,
	}: {
		profileId?: string;
	} = $props();

	let switching = $state(false);
	let updating = $state(false);
	let saving = $state(false);
	let advancedOpen = $state(false);
	let uaPickerOpen = $state(false);
	let saveError = $state<string | null>(null);
	let feedbackSeq = 0;
	function clearSaveFeedback() {
		feedbackSeq++;
		saveError = null;
	}
	onDestroy(() => { feedbackSeq++; });

	let draftName = $state('');
	let draftUrl = $state('');
	let draftUseProxy = $state(false);
	let draftUseProxyTouched = $state(false);
	let draftUserAgent = $state('');
	let draftNodeFilter = $state('');
	let draftWebsiteUrl = $state('');
	let draftDecryptPassword = $state('');
	let draftClearDecryptPassword = $state(false);
	let draftReloadAfterUpdate = $state(true);
	let draftProbeAfterUpdate = $state(false);
	let draftRemoveFailedNodesAfterProbe = $state(false);
	let draftSendDeviceId = $state(false);
	let draftPreserveRules = $state(true);
	let draftPreferProfileDns = $state(false);
	let draftFetchSiteIcon = $state(false);
	let draftAutoHideTimeoutNodes = $state(false);
	let syncedProfileKey = $state<string | null>(null);

	const profile = $derived(
		mobileApp.profiles.find((p) => p.id === profileId) ?? mobileApp.activeProfile,
	);

	$effect(() => {
		if (!profile) return;
		const key = [
			profile.id,
			profile.name,
			profile.url ?? '',
			profile.userAgent ?? '',
			String(profile.useProxy),
			profile.nodeFilter ?? '',
			profile.websiteUrl ?? '',
			String(profile.hasDecryptPassword),
			String(profile.reloadAfterUpdate),
			String(profile.probeAfterUpdate),
			String(profile.removeFailedNodesAfterProbe),
			String(profile.sendDeviceId),
			String(profile.preserveRules),
			String(profile.preferProfileDns),
			String(profile.fetchSiteIcon),
			String(mobileApp.isAutoHideTimeoutNodesEnabled(profile.id)),
		].join('::');
		if (syncedProfileKey !== key) {
			syncedProfileKey = key;
			draftName = profile.name;
			draftUrl = profile.url ?? '';
			draftUseProxy = profile.useProxy ?? false;
			draftUseProxyTouched = false;
			draftUserAgent = profile.userAgent ?? '';
			draftNodeFilter = profile.nodeFilter ?? '';
			draftWebsiteUrl = profile.websiteUrl ?? '';
			draftDecryptPassword = '';
			draftClearDecryptPassword = false;
			draftReloadAfterUpdate = profile.reloadAfterUpdate ?? true;
			draftProbeAfterUpdate = profile.probeAfterUpdate ?? false;
			draftRemoveFailedNodesAfterProbe =
				(profile.probeAfterUpdate ?? false)
					? (profile.removeFailedNodesAfterProbe ?? false)
					: false;
			draftSendDeviceId = profile.sendDeviceId ?? false;
			draftPreserveRules = profile.preserveRules ?? true;
			draftPreferProfileDns = profile.preferProfileDns ?? false;
			draftFetchSiteIcon = profile.fetchSiteIcon ?? false;
			draftAutoHideTimeoutNodes = mobileApp.isAutoHideTimeoutNodesEnabled(profile.id);
			clearSaveFeedback();
		}
	});

	const trimmedName = $derived(draftName.trim());
	const trimmedUrl = $derived(draftUrl.trim());
	const isSubscription = $derived(profile?.kind === 'subscription');
	const trafficInfo = $derived(
		profile && isSubscription ? formatSubscriptionTraffic(profile) : null,
	);
	const websiteUrlValidation = $derived(validateProfileWebsiteUrl(draftWebsiteUrl));
	const validProfileWebsiteUrl = $derived.by(() => {
		const raw = profile?.websiteUrl?.trim();
		if (!raw) return null;
		const check = validateProfileWebsiteUrl(raw);
		return check.ok && check.normalized ? check.normalized : null;
	});

	const activeResolvedAutoUserAgent = $derived(
		!draftUserAgent.trim() &&
			!profile?.userAgent?.trim() &&
			trimmedUrl === (profile?.url ?? '').trim()
			? profile?.lastResolvedUserAgent
			: undefined,
	);
	const userAgentDisplayLabel = $derived(
		formatSubscriptionUserAgentLabel(draftUserAgent, {
			url: draftUrl,
			lastResolvedUserAgent: activeResolvedAutoUserAgent,
		}),
	);
	const hasCustomUserAgent = $derived(
		draftUserAgent.trim().length > 0 && !isSubscriptionUserAgentPreset(draftUserAgent),
	);

	function handleProbeAfterUpdateChange(checked: boolean) {
		clearSaveFeedback();
		draftProbeAfterUpdate = checked;
		if (!checked) {
			draftRemoveFailedNodesAfterProbe = false;
		}
	}

	function handleRemoveFailedNodesChange(checked: boolean) {
		clearSaveFeedback();
		draftRemoveFailedNodesAfterProbe = checked;
		if (checked) {
			draftProbeAfterUpdate = true;
		}
	}

	function formatProfileTimestamp(updatedAtMs?: number | null, createdAtMs?: number | null): string {
		if (!isSubscription) {
			// Import time is the creation time the backend persists; older records
			// without one fall back to the last modification time.
			return formatLocalProfileImportTime(
				createdAtMs && createdAtMs > 0 ? createdAtMs : updatedAtMs,
			);
		}
		return formatRelativeUpdated(updatedAtMs);
	}

	const urlValid = $derived.by(() => {
		if (!isSubscription) return true;
		if (!trimmedUrl || !/^https?:\/\/\S+$/i.test(trimmedUrl)) return false;
		try {
			new URL(trimmedUrl);
			return true;
		} catch {
			return false;
		}
	});

	// Server-backed draft changes only. The auto-hide switch is a purely local
	// preference, so it never needs a backend write and is tracked separately.
	const hasServerDraftChanges = $derived.by(() => {
		if (!profile) return false;
		if (trimmedName !== profile.name) return true;
		if (draftPreserveRules !== (profile.preserveRules ?? true)) return true;
		if (draftPreferProfileDns !== (profile.preferProfileDns ?? false)) return true;
		if (isSubscription) {
			if (trimmedUrl !== (profile.url ?? '')) return true;
			if (
				draftUseProxy !== (profile.useProxy ?? false) ||
				(profile.useProxy === undefined && draftUseProxyTouched)
			) {
				return true;
			}
			if (draftUserAgent.trim() !== (profile.userAgent ?? '')) return true;
			if (draftNodeFilter.trim() !== (profile.nodeFilter ?? '')) return true;
			if (draftWebsiteUrl.trim() !== (profile.websiteUrl ?? '')) return true;
			if (draftDecryptPassword.trim().length > 0) return true;
			if (draftClearDecryptPassword && Boolean(profile.hasDecryptPassword)) return true;
			if (draftReloadAfterUpdate !== (profile.reloadAfterUpdate ?? true)) return true;
			if (draftProbeAfterUpdate !== (profile.probeAfterUpdate ?? false)) return true;
			const baseRemove = (profile.probeAfterUpdate ?? false)
				? (profile.removeFailedNodesAfterProbe ?? false)
				: false;
			if (draftRemoveFailedNodesAfterProbe !== baseRemove) return true;
			if (draftSendDeviceId !== (profile.sendDeviceId ?? false)) return true;
			if (draftFetchSiteIcon !== (profile.fetchSiteIcon ?? false)) return true;
		}
		return false;
	});

	const hasAutoHideDraftChange = $derived(
		isSubscription &&
			draftAutoHideTimeoutNodes !== mobileApp.isAutoHideTimeoutNodesEnabled(profile?.id),
	);

	const hasDraftChanges = $derived(hasServerDraftChanges || hasAutoHideDraftChange);

	const canSave = $derived(
		Boolean(profile) &&
			hasDraftChanges &&
			trimmedName.length > 0 &&
			urlValid &&
			(!isSubscription || websiteUrlValidation.ok) &&
			!saving,
	);

	async function handleSaveEdits() {
		if (!profile || !canSave) return;
		clearSaveFeedback();
		const seq = feedbackSeq;
		saving = true;
		try {
			// Read the local-only switch value BEFORE awaiting the backend save. The
			// profile refresh triggered by that save can reset every draft through the
			// sync $effect, so reading it afterwards would persist the stale value.
			const autoHideNext = draftAutoHideTimeoutNodes;
			const autoHideDirty =
				isSubscription &&
				autoHideNext !== mobileApp.isAutoHideTimeoutNodesEnabled(profile.id);
			// Only the local preference changed: persist it immediately and skip the
			// backend entirely instead of issuing a no-op profile update.
			if (autoHideDirty && !hasServerDraftChanges) {
				mobileApp.setAutoHideTimeoutNodes(profile.id, autoHideNext);
				draftDecryptPassword = '';
				draftClearDecryptPassword = false;
				mobileApp.showToast('已保存配置修改', trimmedName);
				return;
			}
			const ok = isSubscription
				? await mobileApp.updateSubscriptionOptions(profile.id, {
						name: trimmedName,
						url: trimmedUrl,
						userAgent: draftUserAgent.trim(),
						useProxy: draftUseProxyTouched || profile.useProxy !== undefined ? draftUseProxy : undefined,
						nodeFilter: draftNodeFilter.trim(),
						websiteUrl: draftWebsiteUrl.trim(),
						decryptPassword:
							!draftClearDecryptPassword && draftDecryptPassword.trim().length > 0
								? draftDecryptPassword
								: undefined,
						clearDecryptPassword: draftClearDecryptPassword ? true : undefined,
						reloadAfterUpdate: draftReloadAfterUpdate,
						probeAfterUpdate: draftProbeAfterUpdate,
						removeFailedNodesAfterProbe: draftProbeAfterUpdate
							? draftRemoveFailedNodesAfterProbe
							: false,
						sendDeviceId: draftSendDeviceId,
						preserveRules: draftPreserveRules,
						preferProfileDns: draftPreferProfileDns,
						fetchSiteIcon: draftFetchSiteIcon,
					})
				: await mobileApp.updateSubscriptionOptions(profile.id, {
						name: trimmedName,
						preserveRules: draftPreserveRules,
						preferProfileDns: draftPreferProfileDns,
					});
			if (seq !== feedbackSeq) return;
			if (!ok) {
				saveError = mobileApp.lastActionError || '保存修改失败，请检查名称或订阅链接后重试。';
			} else {
				if (isSubscription && autoHideDirty) {
					mobileApp.setAutoHideTimeoutNodes(profile.id, autoHideNext);
				}
				draftDecryptPassword = '';
				draftClearDecryptPassword = false;
			}
		} catch (err) {
			if (seq === feedbackSeq) {
				saveError = formatMobileErrorMessage(err, '保存修改失败，请稍后重试。');
			}
		} finally {
			saving = false;
		}
	}

	async function handleOpenWebsite(url: string) {
		try {
			await openExternalUrl(url);
		} catch (err) {
			mobileApp.showToast(formatMobileErrorMessage(err, '无法打开官网链接'));
		}
	}

	async function handleSwitch() {
		if (!profile || profile.active || switching) return;
		switching = true;
		try {
			await mobileApp.selectProfile(profile.id);
		} finally {
			switching = false;
		}
	}

	async function handleUpdate() {
		if (!profile || updating) return;
		clearSaveFeedback();
		updating = true;
		try {
			await mobileApp.updateProfileSubscription(profile.id);
		} finally {
			updating = false;
		}
	}

	async function handleCopyUrl() {
		const targetUrl = trimmedUrl || profile?.url;
		if (!targetUrl) return;
		const seq = feedbackSeq;
		try {
			await copyTextToClipboard(targetUrl);
			if (seq === feedbackSeq) mobileApp.showToast('已复制订阅链接');
		} catch {
			if (seq === feedbackSeq) {
				mobileApp.showToast('复制失败，请长按链接手动复制', { tone: 'error' });
			}
		}
	}
</script>

<div class="flex min-h-0 flex-1 flex-col bg-m-bg">
	{#snippet saveBtn()}
		<button
			data-slot="surface-button"
			type="button"
			disabled={!canSave}
			class="inline-flex min-h-[44px] min-w-[44px] flex-none items-center justify-center rounded-[8px] px-2 text-[16px] leading-[22px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-60 disabled:cursor-not-allowed disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => void handleSaveEdits()}
		>
			{saving ? '保存中' : '保存'}
		</button>
	{/snippet}

	<MobileSubHeader title={profile?.name ?? '配置详情'} right={saveBtn} />

	{#if saveError}
		<p
			class="mx-4 mt-1 mb-2 shrink-0 rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-red-text"
			role="alert"
		>
			{saveError}
		</p>
	{/if}

	<div class="min-h-0 flex-1 overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		{#if profile}
			<!-- Editable Name & Subscription URL Card -->
			<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3">
				<div class="m-divider-row px-4 pt-3 pb-2">
					<div class="flex items-center justify-between gap-2">
						<label
							for="profile-detail-name"
							class="block text-[13px] leading-[18px] font-normal text-m-sub"
						>
							名称
						</label>
						<span class="font-num tnum text-[12px] leading-[17px] font-normal text-m-muted">
							{draftName.length} / {MAX_PROFILE_NAME_LENGTH}
						</span>
					</div>
					<Input
						id="profile-detail-name"
						type="text"
						maxlength={MAX_PROFILE_NAME_LENGTH}
						bind:value={draftName}
						oninput={clearSaveFeedback}
						disabled={saving}
						placeholder="请输入配置名称"
						autocomplete="off"
						class="mt-0.5 h-11 border-0 bg-transparent px-0 text-[16px] leading-[22px] font-normal text-m-text shadow-none placeholder:font-normal placeholder:text-m-placeholder focus-visible:border-transparent focus-visible:shadow-none"
					/>
				</div>

				{#if isSubscription}
					<div class="m-divider-row px-4 pt-3 pb-2">
						<label
							for="profile-detail-url"
							class="block text-[13px] leading-[18px] font-normal text-m-sub"
						>
							订阅链接
						</label>
						<div class="mt-0.5 flex items-center gap-1">
							<Input
								id="profile-detail-url"
								type="url"
								bind:value={draftUrl}
								oninput={clearSaveFeedback}
								disabled={saving}
								placeholder="https://example.com/subscribe"
								autocomplete="off"
								autocapitalize="off"
								spellcheck={false}
								class="h-11 min-w-0 flex-1 border-0 bg-transparent px-0 font-mono text-[14px] leading-[20px] font-normal text-m-text shadow-none placeholder:font-sans placeholder:text-m-placeholder focus-visible:border-transparent focus-visible:shadow-none"
							/>
							<button
								data-slot="surface-button"
								type="button"
								aria-label="复制订阅链接"
								class="grid size-11 flex-none place-items-center rounded-xl text-m-blue transition-opacity duration-150 active:bg-m-blue-soft/60 active:opacity-75"
								onclick={() => void handleCopyUrl()}
							>
								<Copy size={18} strokeWidth={1.75} aria-hidden="true" />
							</button>
						</div>
						{#if trimmedUrl && !urlValid}
							<p class="mt-1 text-[12px] leading-[17px] font-medium text-m-red-text" role="alert">
								请输入有效的 http:// 或 https:// 订阅链接
							</p>
						{/if}
					</div>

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
							checked={draftUseProxy}
							onCheckedChange={(checked) => {
								clearSaveFeedback();
								draftUseProxy = checked;
								draftUseProxyTouched = true;
							}}
							disabled={saving}
						/>
					</div>
				{/if}
			</Card>

			<!-- Collapsible Advanced Options Card -->
			<Card variant="mobile" class="mx-4 mb-3 overflow-hidden">
				<button
					data-slot="surface-button"
					type="button"
					aria-expanded={advancedOpen}
					class="flex min-h-[48px] w-full items-center justify-between gap-2 px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
					onclick={() => (advancedOpen = !advancedOpen)}
				>
					<span class="text-[16px] leading-[22px] font-normal text-m-text">高级选项</span>
					<span class="flex items-center gap-1 text-[13px] leading-[18px] font-normal text-m-sub">
						<span>{advancedOpen ? '收起' : '展开'}</span>
						{#if advancedOpen}
							<ChevronUp size={16} strokeWidth={2} class="text-m-dim" aria-hidden="true" />
						{:else}
							<ChevronDown size={16} strokeWidth={2} class="text-m-dim" aria-hidden="true" />
						{/if}
					</span>
				</button>

				{#if advancedOpen}
					<div class="border-t-[0.5px] border-m-line">
						{#if isSubscription}
							<!-- User-Agent -->
							<div class="border-b-[0.5px] border-m-line">
								<button
									data-slot="surface-button"
									type="button"
									disabled={saving}
									aria-expanded={uaPickerOpen}
									class="flex min-h-[52px] w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
									onclick={() => (uaPickerOpen = !uaPickerOpen)}
								>
									<span class="min-w-0 flex-1">
										<span class="block text-[16px] leading-[22px] font-normal text-m-text">User-Agent</span>
										<span class="font-num tnum block truncate text-[13px] leading-[18px] font-normal text-m-sub">
											{userAgentDisplayLabel}
										</span>
										{#if !draftUserAgent.trim()}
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
										{#if hasCustomUserAgent}
											<button
												data-slot="surface-button"
												type="button"
												disabled={saving}
												aria-pressed={true}
												class="m-divider-row flex min-h-[44px] w-full items-center justify-between gap-3 px-4 py-2 text-left text-[14px] leading-[20px] font-medium text-m-blue-text transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
												onclick={() => {
													uaPickerOpen = false;
												}}
											>
												<span class="min-w-0 flex-1 truncate">当前自定义：{draftUserAgent.trim()}</span>
												<Check size={16} strokeWidth={2} class="flex-none text-m-blue" aria-hidden="true" />
											</button>
										{/if}
										{#each SUBSCRIPTION_USER_AGENT_PRESETS as preset (preset.value || '__auto__')}
											{@const selected = draftUserAgent.trim() === preset.value}
											<button
												data-slot="surface-button"
												type="button"
												disabled={saving}
												aria-pressed={selected}
												class="m-divider-row flex min-h-[48px] w-full items-center justify-between gap-3 px-4 py-2 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
												onclick={() => {
													clearSaveFeedback();
													draftUserAgent = preset.value;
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
									id="profile-detail-node-filter"
									type="text"
									bind:value={draftNodeFilter}
									oninput={clearSaveFeedback}
									disabled={saving}
									placeholder="关键词或排除规则，如 香港|日本,!过期"
									autocomplete="off"
									autocapitalize="off"
									spellcheck={false}
									class={INLINE_INPUT_CLASS}
								/>
							</label>

							<!-- 2. Website URL -->
							<div class="min-h-[52px] border-b-[0.5px] border-m-line px-4 py-2 transition-colors focus-within:bg-m-fill/60">
								<label for="profile-detail-website-url" class="block text-[13px] leading-[18px] font-normal text-m-sub">
									官网
								</label>
								<Input
									id="profile-detail-website-url"
									type="url"
									inputmode="url"
									bind:value={draftWebsiteUrl}
									oninput={clearSaveFeedback}
									disabled={saving}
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
							<div class="min-h-[52px] border-b-[0.5px] border-m-line px-4 py-2 transition-colors focus-within:bg-m-fill/60">
								<div class="flex items-center justify-between gap-2">
									<label for="profile-detail-decrypt-password" class="text-[13px] leading-[18px] font-normal text-m-sub">
										解密密码
									</label>
									{#if profile.hasDecryptPassword && !draftClearDecryptPassword && !draftDecryptPassword.trim()}
										<button
											data-slot="surface-button"
											type="button"
											disabled={saving}
											class="inline-flex min-h-[28px] items-center rounded-md px-1.5 text-[12px] font-medium text-m-red-text transition-opacity duration-150 active:opacity-65 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
											onclick={() => {
												clearSaveFeedback();
												draftClearDecryptPassword = true;
												draftDecryptPassword = '';
											}}
										>
											清除密码
										</button>
									{:else if draftClearDecryptPassword}
										<button
											data-slot="surface-button"
											type="button"
											disabled={saving}
											class="inline-flex min-h-[28px] items-center rounded-md px-1.5 text-[12px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-65 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
											onclick={() => {
												clearSaveFeedback();
												draftClearDecryptPassword = false;
											}}
										>
											撤销清除
										</button>
									{/if}
								</div>
								<Input
									id="profile-detail-decrypt-password"
									type="password"
									bind:value={draftDecryptPassword}
									oninput={() => {
										clearSaveFeedback();
										if (draftDecryptPassword.trim().length > 0) {
											draftClearDecryptPassword = false;
										}
									}}
									disabled={saving}
									placeholder={profile.hasDecryptPassword && !draftClearDecryptPassword
										? '已设置，留空保持不变'
										: '留空表示未加密'}
									autocomplete="new-password"
									autocapitalize="off"
									spellcheck={false}
									class={INLINE_INPUT_CLASS}
								/>
								{#if draftClearDecryptPassword}
									<p class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-amber-text">
										保存后将清除已设置的解密密码
									</p>
								{/if}
							</div>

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
									bind:checked={draftReloadAfterUpdate}
									onCheckedChange={clearSaveFeedback}
									disabled={saving}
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
									checked={draftProbeAfterUpdate}
									onCheckedChange={handleProbeAfterUpdateChange}
									disabled={saving}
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
									checked={draftRemoveFailedNodesAfterProbe}
									onCheckedChange={handleRemoveFailedNodesChange}
									disabled={saving}
								/>
							</div>

							<!-- 7. Auto Hide Timed-out Nodes -->
							<div class="flex min-h-[52px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
								<div class="min-w-0 flex-1">
									<div class="text-[15px] leading-[21px] font-normal text-m-text">自动隐藏超时节点</div>
									<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
										测速超时或失败后不在列表显示，下次测速仍会参与
									</div>
								</div>
								<Switch
									size="ios"
									aria-label="自动隐藏超时节点"
									bind:checked={draftAutoHideTimeoutNodes}
									onCheckedChange={clearSaveFeedback}
									disabled={saving}
								/>
							</div>

							<!-- 8. Send Device ID -->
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
									bind:checked={draftSendDeviceId}
									onCheckedChange={clearSaveFeedback}
									disabled={saving}
								/>
							</div>

							<!-- 9. Fetch Site Icon -->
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
									bind:checked={draftFetchSiteIcon}
									onCheckedChange={clearSaveFeedback}
									disabled={saving}
								/>
							</div>

							<!-- 10. Preserve Subscription Rules -->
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
									bind:checked={draftPreserveRules}
									onCheckedChange={clearSaveFeedback}
									disabled={saving}
								/>
							</div>

							<!-- 11. Prefer Profile DNS -->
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
									bind:checked={draftPreferProfileDns}
									onCheckedChange={clearSaveFeedback}
									disabled={saving}
								/>
							</div>
						{:else}
							<!-- Local: Preserve Config Rules -->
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
									bind:checked={draftPreserveRules}
									onCheckedChange={clearSaveFeedback}
									disabled={saving}
								/>
							</div>

							<!-- Local: Prefer Profile DNS -->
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
									bind:checked={draftPreferProfileDns}
									onCheckedChange={clearSaveFeedback}
									disabled={saving}
								/>
							</div>
						{/if}
					</div>
				{/if}
			</Card>

			<!-- Subscription Traffic Progress Card (strictly shown only when traffic data exists) -->
			{#if trafficInfo}
				<Card variant="mobile" class="mx-4 mb-3 px-4 py-3.5">
					<div class="mb-2 flex items-center justify-between gap-2">
						<span class="text-[16px] leading-[22px] font-medium text-m-text">订阅流量</span>
						{#if trafficInfo.expireLabel}
							<span class="font-num tnum text-[12px] leading-[17px] font-normal text-m-muted">
								到期 {trafficInfo.expireLabel}
							</span>
						{/if}
					</div>

					<div class="font-num tnum flex items-baseline justify-between gap-2">
						<span class="text-[15px] leading-[20px] font-medium text-m-text">
							{trafficInfo.usageLabel}
						</span>
						{#if trafficInfo.percent !== null}
							<span class="text-[13px] leading-[18px] font-normal text-m-sub">
								{trafficInfo.percent.toFixed(1)}%
							</span>
						{/if}
					</div>

					{#if trafficInfo.clampedPercent !== null}
						<div class="mt-2 h-[6px] w-full overflow-hidden rounded-full bg-m-fill">
							<div
								class="h-full rounded-full transition-[width] duration-200 {trafficInfo.barColorClass}"
								style="width: {trafficInfo.clampedPercent}%"
							></div>
						</div>
					{/if}

					{#if trafficInfo.uploadText || trafficInfo.downloadText}
						<div class="font-num tnum mt-2.5 flex items-center justify-between gap-3 border-t-[0.5px] border-m-line pt-2 text-[12px] leading-[17px] font-normal text-m-muted">
							<span>上传 {trafficInfo.uploadText ?? '—'}</span>
							<span>下载 {trafficInfo.downloadText ?? '—'}</span>
						</div>
					{/if}
				</Card>
			{/if}

			<!-- Read-Only Metadata Card -->
			<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3">
				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">类型</span>
					<span class="text-right text-[15px] leading-[20px] font-normal text-m-sub">
						{isSubscription ? '远程订阅' : '本地配置'}
					</span>
				</div>

				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">节点数量</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal text-m-sub">
						{profile.nodeCount} 个节点
					</span>
				</div>

				{#if profile.autoUpdateHours}
					<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
						<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">自动更新</span>
						<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal text-m-sub">
							{profile.autoUpdateHours === 168 ? '每 7 天' : `每 ${profile.autoUpdateHours} 小时`}
						</span>
					</div>
				{/if}

				{#if validProfileWebsiteUrl}
					<button
						data-slot="surface-button"
						type="button"
						class="m-divider-row flex min-h-[48px] w-full items-center justify-between gap-4 px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={() => void handleOpenWebsite(validProfileWebsiteUrl)}
					>
						<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">官网</span>
						<span class="flex min-w-0 items-center justify-end gap-1.5 text-[15px] leading-[20px] font-normal text-m-blue-text">
							<span class="font-num tnum truncate">{validProfileWebsiteUrl}</span>
							<ExternalLink size={16} strokeWidth={2} class="flex-none text-m-blue-text" aria-hidden="true" />
						</span>
					</button>
				{/if}

				<div class="m-divider-row flex min-h-[48px] items-center justify-between gap-4 px-4 py-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">
						{isSubscription ? '上次更新' : '导入时间'}
					</span>
					<span class="font-num tnum text-right text-[15px] leading-[20px] font-normal text-m-sub">
						{formatProfileTimestamp(profile.updatedAtMs, profile.createdAtMs)}
					</span>
				</div>
			</Card>

			<div class="mx-4 flex flex-col gap-3">
				{#if !profile.active}
					<button
						data-slot="surface-button"
						type="button"
						disabled={switching}
						class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
						onclick={handleSwitch}
					>
						<span>{switching ? '正在切换…' : '切换为此配置'}</span>
					</button>
				{/if}

				{#if isSubscription}
					<button
						data-slot="surface-button"
						type="button"
						disabled={updating}
						aria-busy={updating}
						class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-blue-soft/70 disabled:text-m-blue disabled:opacity-100"
						onclick={handleUpdate}
					>
						<RefreshArrowIcon
							size={18}
							strokeWidth={1.75}
							class={updating ? 'm-progress-spin' : ''}
							aria-hidden="true"
						/>
						<span>{updating ? '正在更新…' : '立即更新'}</span>
					</button>
				{/if}

				<button
					data-slot="surface-button"
					type="button"
					class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-normal text-m-red-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98]"
					onclick={() =>
						mobileNav.openSheet({
							kind: 'profile-delete',
							profileId: profile.id,
							profileName: profile.name,
						})}
				>
					<span>删除配置</span>
				</button>
			</div>
		{:else}
			<Card variant="mobile" class="mx-4 px-6 py-10 text-center">
				<p class="text-[14px] leading-[20px] font-normal text-m-muted">未找到该配置，可能已被移除。</p>
			</Card>
		{/if}
	</div>
</div>
