<script lang="ts">
	import {
		Check,
		ChevronDown,
		ChevronLeft,
		ChevronRight,
		ChevronUp,
		Copy,
		ExternalLink,
		RotateCw,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import { openExternalUrl } from '$lib/services/platform';
	import {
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
		'h-10 w-full rounded-none border-0 bg-transparent p-0 text-[15px] leading-[22px] font-normal text-m-text shadow-none caret-m-blue placeholder:text-m-dim focus-visible:border-0 focus-visible:shadow-none focus-visible:ring-0 aria-[invalid=true]:text-m-red';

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
	let copyError = $state<string | null>(null);
	let saveError = $state<string | null>(null);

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
			saveError = null;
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

	const userAgentDisplayLabel = $derived(formatSubscriptionUserAgentLabel(draftUserAgent));
	const hasCustomUserAgent = $derived(
		draftUserAgent.trim().length > 0 && !isSubscriptionUserAgentPreset(draftUserAgent),
	);

	function handleProbeAfterUpdateChange(checked: boolean) {
		draftProbeAfterUpdate = checked;
		if (!checked) {
			draftRemoveFailedNodesAfterProbe = false;
		}
	}

	function handleRemoveFailedNodesChange(checked: boolean) {
		draftRemoveFailedNodesAfterProbe = checked;
		if (checked) {
			draftProbeAfterUpdate = true;
		}
	}

	function formatProfileTimestamp(updatedAtMs?: number | null): string {
		const base = formatRelativeUpdated(updatedAtMs);
		if (!isSubscription) {
			if (base === '未更新') return '本地导入';
			return base.replace(/更新$/, '导入');
		}
		return base;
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

	const hasDraftChanges = $derived.by(() => {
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
		saveError = null;
		saving = true;
		try {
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
			if (!ok) {
				saveError = mobileApp.lastActionError || '保存修改失败，请检查名称或订阅链接后重试。';
			} else {
				draftDecryptPassword = '';
				draftClearDecryptPassword = false;
			}
		} catch (err) {
			saveError = formatMobileErrorMessage(err, '保存修改失败，请稍后重试。');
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
		copyError = null;
		if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
			copyError = '当前环境不支持写入系统剪贴板。';
			mobileApp.showToast('当前环境不支持复制');
			return;
		}
		try {
			await navigator.clipboard.writeText(targetUrl);
			mobileApp.showToast('已复制订阅链接');
		} catch {
			copyError = '复制订阅链接失败，请检查剪贴板权限。';
			mobileApp.showToast('复制失败，请检查剪贴板权限');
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
			{profile?.name ?? '配置详情'}
		</h1>

		<button
			data-slot="surface-button"
			type="button"
			disabled={!canSave}
			class="z-10 inline-flex min-h-[44px] min-w-[44px] flex-none items-center justify-center rounded-[8px] px-2 text-[16px] font-semibold text-m-blue transition-opacity duration-150 active:opacity-60 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => void handleSaveEdits()}
		>
			{saving ? '保存中' : '保存'}
		</button>
	</header>

	<div class="min-h-0 flex-1 overflow-y-auto pt-1 pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		{#if profile}
			<!-- Editable Name & Subscription URL Card -->
			<Card variant="mobile" class="mx-4 mb-3 rounded-2xl">
				<div class="border-b-[0.5px] border-m-line px-4 pt-3 pb-2 last:border-b-0">
					<div class="flex items-center justify-between gap-2">
						<label
							for="profile-detail-name"
							class="block text-[12px] leading-[1.3] font-medium text-m-muted"
						>
							名称
						</label>
						<span class="font-num tnum text-[11px] leading-[1.3] font-normal text-m-muted">
							{draftName.length} / {MAX_PROFILE_NAME_LENGTH}
						</span>
					</div>
					<Input
						id="profile-detail-name"
						type="text"
						maxlength={MAX_PROFILE_NAME_LENGTH}
						bind:value={draftName}
						placeholder="请输入配置名称"
						autocomplete="off"
						class="mt-0.5 h-11 border-0 bg-transparent px-0 text-[15px] font-medium text-m-text shadow-none placeholder:font-normal placeholder:text-m-dim focus-visible:border-transparent focus-visible:shadow-none"
					/>
				</div>

				{#if isSubscription}
					<div class="border-b-[0.5px] border-m-line px-4 pt-3 pb-2">
						<label
							for="profile-detail-url"
							class="block text-[12px] leading-[1.3] font-medium text-m-muted"
						>
							订阅链接
						</label>
						<div class="mt-0.5 flex items-center gap-1">
							<Input
								id="profile-detail-url"
								type="url"
								bind:value={draftUrl}
								placeholder="https://example.com/subscribe"
								autocomplete="off"
								autocapitalize="off"
								spellcheck={false}
								class="h-11 min-w-0 flex-1 border-0 bg-transparent px-0 font-mono text-[13px] font-normal text-m-text shadow-none placeholder:font-sans placeholder:text-m-dim focus-visible:border-transparent focus-visible:shadow-none"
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
							<p class="mt-1 text-[12px] leading-[1.4] font-medium text-m-red" role="alert">
								请输入有效的 http:// 或 https:// 订阅链接
							</p>
						{/if}
					</div>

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
							checked={draftUseProxy}
							onCheckedChange={(checked) => {
								draftUseProxy = checked;
								draftUseProxyTouched = true;
							}}
							disabled={saving}
						/>
					</div>
				{/if}
			</Card>

			<!-- Collapsible Advanced Options Card -->
			<Card variant="mobile" class="mx-4 mb-3 overflow-hidden rounded-2xl">
				<button
					data-slot="surface-button"
					type="button"
					aria-expanded={advancedOpen}
					class="flex min-h-[52px] w-full items-center justify-between gap-2 px-4 py-3 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
					onclick={() => (advancedOpen = !advancedOpen)}
				>
					<span class="text-[15px] leading-[1.35] font-semibold text-m-text">高级选项</span>
					<span class="flex items-center gap-1 text-[13px] font-normal text-m-muted">
						<span>{advancedOpen ? '收起' : '展开'}</span>
						{#if advancedOpen}
							<ChevronUp size={16} strokeWidth={1.75} aria-hidden="true" />
						{:else}
							<ChevronDown size={16} strokeWidth={1.75} aria-hidden="true" />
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
									class="flex min-h-[52px] w-full items-center justify-between gap-3 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45"
									onclick={() => (uaPickerOpen = !uaPickerOpen)}
								>
									<span class="min-w-0 flex-1">
										<span class="block text-[15px] leading-[1.35] font-normal text-m-text">User-Agent</span>
										<span class="font-num tnum mt-0.5 block truncate text-[12px] leading-[1.35] font-normal text-m-muted">
											{userAgentDisplayLabel}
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
										{#if hasCustomUserAgent}
											<button
												data-slot="surface-button"
												type="button"
												disabled={saving}
												aria-pressed={true}
												class="flex min-h-[44px] w-full items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2 text-left text-[14px] font-semibold text-m-blue transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45"
												onclick={() => {
													uaPickerOpen = false;
												}}
											>
												<span class="min-w-0 flex-1 truncate">当前自定义：{draftUserAgent.trim()}</span>
												<Check size={16} strokeWidth={1.75} class="flex-none text-m-blue" aria-hidden="true" />
											</button>
										{/if}
										{#each SUBSCRIPTION_USER_AGENT_PRESETS as preset (preset.value || '__auto__')}
											{@const selected = draftUserAgent.trim() === preset.value}
											<button
												data-slot="surface-button"
												type="button"
												disabled={saving}
												aria-pressed={selected}
												class="flex min-h-[44px] w-full items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2 text-left text-[14px] last:border-b-0 transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45 {selected
													? 'font-semibold text-m-blue'
													: 'font-normal text-m-text'}"
												onclick={() => {
													draftUserAgent = preset.value;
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
									id="profile-detail-node-filter"
									type="text"
									bind:value={draftNodeFilter}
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
								<label for="profile-detail-website-url" class="block text-[12px] leading-[1.3] font-medium text-m-muted">
									官网
								</label>
								<Input
									id="profile-detail-website-url"
									type="url"
									inputmode="url"
									bind:value={draftWebsiteUrl}
									oninput={() => {
										saveError = null;
									}}
									disabled={saving}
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
							<div class="min-h-[52px] border-b-[0.5px] border-m-line px-4 py-2 transition-colors focus-within:bg-m-fill/60">
								<div class="flex items-center justify-between gap-2">
									<label for="profile-detail-decrypt-password" class="text-[12px] leading-[1.3] font-medium text-m-muted">
										解密密码
									</label>
									{#if profile.hasDecryptPassword && !draftClearDecryptPassword && !draftDecryptPassword.trim()}
										<button
											data-slot="surface-button"
											type="button"
											disabled={saving}
											class="inline-flex min-h-[28px] items-center rounded-md px-1.5 text-[12px] font-medium text-m-red transition-opacity duration-150 active:opacity-65 disabled:cursor-not-allowed disabled:opacity-45"
											onclick={() => {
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
											class="inline-flex min-h-[28px] items-center rounded-md px-1.5 text-[12px] font-medium text-m-blue transition-opacity duration-150 active:opacity-65 disabled:cursor-not-allowed disabled:opacity-45"
											onclick={() => {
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
									<p class="mt-0.5 text-[12px] leading-[1.35] font-normal text-m-amber">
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
									bind:checked={draftSendDeviceId}
									disabled={saving}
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
									bind:checked={draftFetchSiteIcon}
									disabled={saving}
								/>
							</div>

							<!-- 9. Preserve Subscription Rules -->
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
									disabled={saving}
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
									bind:checked={draftPreferProfileDns}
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
									disabled={saving}
								/>
							</div>
						{/if}
					</div>
				{/if}
			</Card>

			{#if saveError}
				<p class="mx-4 mb-3 rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] font-medium text-m-red" role="alert">
					{saveError}
				</p>
			{/if}

			{#if copyError}
				<p class="mx-4 mb-3 rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] font-medium text-m-red" role="alert">
					{copyError}
				</p>
			{/if}

			<div class="mx-4 mb-3">
				<button
					data-slot="surface-button"
					type="button"
					disabled={!canSave}
					class="flex h-[50px] w-full items-center justify-center rounded-[14px] bg-m-accent-solid text-[16px] font-semibold m-android:font-bold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
					onclick={() => void handleSaveEdits()}
				>
					{saving ? '正在保存…' : '保存'}
				</button>
			</div>

			<!-- Subscription Traffic Progress Card (strictly shown only when traffic data exists) -->
			{#if trafficInfo}
				<Card variant="mobile" class="mx-4 mb-3 rounded-2xl px-4 py-3.5">
					<div class="mb-2 flex items-center justify-between gap-2">
						<span class="text-[15px] leading-[1.35] font-semibold text-m-text">订阅流量</span>
						{#if trafficInfo.expireLabel}
							<span class="font-num tnum text-[12px] leading-[1.35] font-normal text-m-muted">
								到期 {trafficInfo.expireLabel}
							</span>
						{/if}
					</div>

					<div class="font-num tnum flex items-baseline justify-between gap-2">
						<span class="text-[15px] leading-[1.35] font-medium text-m-text">
							{trafficInfo.usageLabel}
						</span>
						{#if trafficInfo.percent !== null}
							<span class="text-[13px] leading-[1.35] font-medium text-m-sub">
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
						<div class="font-num tnum mt-2.5 flex items-center justify-between gap-3 border-t-[0.5px] border-m-line pt-2 text-[12px] leading-[1.4] font-normal text-m-muted">
							<span>上传 {trafficInfo.uploadText ?? '—'}</span>
							<span>下载 {trafficInfo.downloadText ?? '—'}</span>
						</div>
					{/if}
				</Card>
			{/if}

			<!-- Read-Only Metadata Card -->
			<Card variant="mobile" class="mx-4 mb-3 rounded-2xl">
				<div class="flex min-h-[48px] items-center justify-between gap-4 border-b-[0.5px] border-m-line px-4 py-3 last:border-b-0">
					<span class="flex-none text-[15px] leading-[1.35] font-medium text-m-text">类型</span>
					<span class="text-right text-[14px] leading-[1.35] font-normal text-m-muted">
						{isSubscription ? '远程订阅' : '本地配置'}
					</span>
				</div>

				<div class="flex min-h-[48px] items-center justify-between gap-4 border-b-[0.5px] border-m-line px-4 py-3 last:border-b-0">
					<span class="flex-none text-[15px] leading-[1.35] font-medium text-m-text">节点数</span>
					<span class="font-num tnum text-right text-[14px] leading-[1.35] font-medium text-m-muted">
						{profile.nodeCount} 个节点
					</span>
				</div>

				{#if profile.autoUpdateHours}
					<div class="flex min-h-[48px] items-center justify-between gap-4 border-b-[0.5px] border-m-line px-4 py-3 last:border-b-0">
						<span class="flex-none text-[15px] leading-[1.35] font-medium text-m-text">自动更新</span>
						<span class="font-num tnum text-right text-[14px] leading-[1.35] font-medium text-m-muted">
							{profile.autoUpdateHours === 168 ? '每 7 天' : `每 ${profile.autoUpdateHours} 小时`}
						</span>
					</div>
				{/if}

				{#if validProfileWebsiteUrl}
					<button
						data-slot="surface-button"
						type="button"
						class="flex min-h-[48px] w-full items-center justify-between gap-4 border-b-[0.5px] border-m-line px-4 py-3 text-left transition-opacity duration-150 last:border-b-0 active:bg-m-bg/60 active:opacity-75"
						onclick={() => void handleOpenWebsite(validProfileWebsiteUrl)}
					>
						<span class="flex-none text-[15px] leading-[1.35] font-medium text-m-text">官网</span>
						<span class="flex min-w-0 items-center justify-end gap-1.5 text-[14px] leading-[1.35] font-normal text-m-blue">
							<span class="font-num tnum truncate">{validProfileWebsiteUrl}</span>
							<ExternalLink size={15} strokeWidth={1.75} class="flex-none text-m-blue" aria-hidden="true" />
						</span>
					</button>
				{/if}

				<div class="flex min-h-[48px] items-center justify-between gap-4 border-b-[0.5px] border-m-line px-4 py-3 last:border-b-0">
					<span class="flex-none text-[15px] leading-[1.35] font-medium text-m-text">
						{isSubscription ? '上次更新' : '导入时间'}
					</span>
					<span class="font-num tnum text-right text-[14px] leading-[1.35] font-normal text-m-muted">
						{formatProfileTimestamp(profile.updatedAtMs)}
					</span>
				</div>
			</Card>

			<div class="mx-4 flex flex-col gap-2.5">
				{#if !profile.active}
					<button
						data-slot="surface-button"
						type="button"
						disabled={switching}
						class="flex h-[50px] w-full items-center justify-center gap-2 rounded-xl bg-m-card text-[16px] font-semibold text-m-blue shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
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
						class="flex h-[50px] w-full items-center justify-center gap-2 rounded-xl bg-m-card text-[16px] font-semibold text-m-blue shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
						onclick={handleUpdate}
					>
						<RotateCw
							size={17}
							strokeWidth={1.75}
							class={updating ? 'animate-spin' : ''}
							aria-hidden="true"
						/>
						<span>{updating ? '正在更新…' : '立即更新'}</span>
					</button>
				{/if}

				<button
					data-slot="surface-button"
					type="button"
					class="flex h-[50px] w-full items-center justify-center gap-2 rounded-xl bg-m-card text-[16px] font-semibold text-m-red shadow-(--m-card-shadow) ring-1 ring-m-red/15 transition-transform duration-150 active:scale-[0.98]"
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
			<Card variant="mobile" class="mx-4 rounded-2xl px-6 py-10 text-center">
				<p class="text-[14px] leading-[1.5] font-normal text-m-muted">未找到该配置，可能已被移除。</p>
			</Card>
		{/if}
	</div>
</div>
