<script lang="ts">
	import { onMount } from 'svelte';
	import { ChevronDown, ChevronUp, RefreshCw } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import * as Select from '$lib/components/ui/select';
	import { Switch } from '$lib/components/ui/switch';
	import { Textarea } from '$lib/components/ui/textarea';
	import * as SegmentedControl from '$lib/components/AppSegmentedControl';
	import {
		buildMobileDnsDraft,
		createRecommendedMobileDnsDraft,
		mobileApp,
		readMobileDnsFromConfig,
		validateOptionalDnsInput,
		validateRemoteDnsInput,
	} from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import type { AppDnsConfig } from '$lib/features/mobile-v2/settings-snapshot';
	import type { DnsMode } from '$lib/features/mobile-v2/state.svelte';
	import type { DnsAddressFamilyPolicy } from '$lib/types/dns';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const CUSTOM_PRESET = '__custom__';
	const FOLLOW_DEFAULT_PRESET = '__follow_default__';

	type DnsPresetOption = {
		value: string;
		label: string;
	};

	const DEFAULT_DNS_PRESETS: DnsPresetOption[] = [
		{ value: 'https://cloudflare-dns.com/dns-query', label: 'Cloudflare' },
		{ value: 'https://dns.google/dns-query', label: 'Google' },
		{ value: 'https://dns.quad9.net/dns-query', label: 'Quad9' },
		{ value: 'system', label: '系统默认' },
	];

	const DIRECT_DNS_PRESETS: DnsPresetOption[] = [
		{ value: FOLLOW_DEFAULT_PRESET, label: '跟随默认' },
		{ value: 'https://dns.alidns.com/dns-query', label: '阿里 DNS' },
		{ value: 'https://doh.pub/dns-query', label: '腾讯 DNSPod' },
		{ value: 'system', label: '系统默认' },
	];

	const NODE_DNS_PRESETS: DnsPresetOption[] = [
		{ value: FOLLOW_DEFAULT_PRESET, label: '跟随默认' },
		{ value: '223.5.5.5', label: '阿里 DNS (223.5.5.5)' },
		{ value: '119.29.29.29', label: '腾讯 DNSPod (119.29.29.29)' },
		{ value: 'system', label: '系统默认' },
	];

	function resolveDnsPresetChoice(
		rawValue: string,
		presets: DnsPresetOption[],
		allowFollowDefault = false,
	): string {
		const trimmed = rawValue.trim();
		if (allowFollowDefault && trimmed === '') {
			return FOLLOW_DEFAULT_PRESET;
		}
		const exact = presets.find(
			(preset) => preset.value !== FOLLOW_DEFAULT_PRESET && preset.value === trimmed,
		);
		return exact ? exact.value : CUSTOM_PRESET;
	}

	function resolveDnsPresetLabel(choice: string, presets: DnsPresetOption[]): string {
		if (choice === CUSTOM_PRESET) return '自定义';
		return presets.find((preset) => preset.value === choice)?.label ?? '自定义';
	}

	function resolveDnsServerFromChoice(
		choice: string,
		fallbackCustomDraft: string,
		currentValue: string,
	): string {
		if (choice === FOLLOW_DEFAULT_PRESET) return '';
		if (choice === CUSTOM_PRESET) return fallbackCustomDraft || currentValue;
		return choice;
	}

	const INLINE_INPUT_CLASS =
		'h-11 rounded-none border-0 bg-transparent p-0 font-num tnum text-[16px] leading-[22px] font-normal text-m-text placeholder:text-m-placeholder shadow-none caret-m-blue focus-visible:border-0 focus-visible:shadow-none focus-visible:ring-0 aria-[invalid=true]:text-m-red-text';
	const SELECT_TRIGGER_CLASS =
		'flex h-11 w-auto min-w-0 max-w-[64%] items-center justify-end gap-1.5 rounded-[10px] border-0 bg-transparent px-1 text-right text-[16px] leading-[22px] font-normal text-m-blue-text shadow-none focus-visible:ring-0 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue [&_svg]:size-4 [&_svg]:stroke-[2] [&_svg]:text-m-dim';
	const SELECT_CONTENT_CLASS =
		'rounded-[14px] border border-m-line bg-m-card p-1 text-m-text shadow-lg';
	const SELECT_ITEM_CLASS =
		'min-h-[44px] rounded-[10px] py-2 pr-9 pl-3 text-[14px] leading-[20px] text-m-text data-highlighted:bg-m-fill data-highlighted:text-m-text';

	const MODE_DESCRIPTIONS: Record<DnsMode, string> = {
		fake_ip: '连接更快、防污染更稳，推荐日常使用。',
		real: '先查出真实地址再连接，适合对虚拟地址敏感的联机游戏或应用。',
		disabled: '不使用内置 DNS，所有域名交由系统或节点默认处理。',
	};

	const ADDRESS_FAMILY_OPTIONS: Array<{
		value: DnsAddressFamilyPolicy;
		label: string;
	}> = [
		{ value: 'prefer_ipv4', label: 'IPv4 优先' },
		{ value: 'prefer_ipv6', label: 'IPv6 优先' },
		{ value: 'ipv4_only', label: '仅 IPv4' },
		{ value: 'ipv6_only', label: '仅 IPv6' },
	];

	const initialSnapshot = !mobileApp.isLiveBackend ? mobileApp.dnsEffectiveSnapshot : null;
	const initialView = initialSnapshot ? readMobileDnsFromConfig(initialSnapshot.dns) : null;
	const initialDefaultServer = initialView?.defaultServer ?? mobileApp.remoteDns;
	const initialDirectServer = initialView?.directServer ?? mobileApp.directDns;
	const initialNodeServer = initialView?.nodeServer ?? mobileApp.nodeDns;
	const initialDefaultChoice = resolveDnsPresetChoice(initialDefaultServer, DEFAULT_DNS_PRESETS);
	const initialDirectChoice = resolveDnsPresetChoice(initialDirectServer, DIRECT_DNS_PRESETS, true);
	const initialNodeChoice = resolveDnsPresetChoice(initialNodeServer, NODE_DNS_PRESETS, true);

	let mode = $state<DnsMode>(initialView?.mode ?? mobileApp.dnsMode);
	let dnsHijack = $state(initialView?.dnsHijack ?? mobileApp.dnsHijack);
	let defaultServer = $state(initialDefaultServer);
	let directServer = $state(initialDirectServer);
	let nodeServer = $state(initialNodeServer);
	let defaultChoice = $state<string>(initialDefaultChoice);
	let directChoice = $state<string>(initialDirectChoice);
	let nodeChoice = $state<string>(initialNodeChoice);
	let customDefaultDraft = $state(initialDefaultChoice === CUSTOM_PRESET ? initialDefaultServer : '');
	let customDirectDraft = $state(initialDirectChoice === CUSTOM_PRESET ? initialDirectServer : '');
	let customNodeDraft = $state(initialNodeChoice === CUSTOM_PRESET ? initialNodeServer : '');
	let addressFamily = $state<DnsAddressFamilyPolicy>(
		initialView?.addressFamily ?? mobileApp.dnsAddressFamily,
	);
	let fakeIpCidr = $state(initialView?.fakeIpCidr ?? mobileApp.dnsFakeIpCidr);
	let fakeIpIpv6Cidr = $state(initialView?.fakeIpIpv6Cidr ?? mobileApp.dnsFakeIpIpv6Cidr);
	let fakeIpExcludeText = $state(
		(initialView?.fakeIpExcludeDomains ?? mobileApp.dnsFakeIpExcludeDomains).join('\n'),
	);
	let dispatchCount = $state(initialView?.dispatchCount ?? mobileApp.dnsDispatchCount);
	let baseConfigOverride = $state<AppDnsConfig | undefined>(undefined);
	let initialReadDone = $state(Boolean(initialSnapshot));
	let loadedBaseDns = $state<AppDnsConfig | undefined>(initialSnapshot?.dns);
	let loadedDigest = $state<string | null>(initialSnapshot?.digest ?? null);
	let reloading = $state(false);

	let advancedOpen = $state(false);
	let resetNotice = $state<string | null>(null);
	let saving = $state(false);
	let saveError = $state<string | null>(null);
	let mounted = true;
	let loadSeq = 0;

	function syncPresetSelections() {
		defaultChoice = resolveDnsPresetChoice(defaultServer, DEFAULT_DNS_PRESETS);
		customDefaultDraft = defaultChoice === CUSTOM_PRESET ? defaultServer : '';
		directChoice = resolveDnsPresetChoice(directServer, DIRECT_DNS_PRESETS, true);
		customDirectDraft = directChoice === CUSTOM_PRESET ? directServer : '';
		nodeChoice = resolveDnsPresetChoice(nodeServer, NODE_DNS_PRESETS, true);
		customNodeDraft = nodeChoice === CUSTOM_PRESET ? nodeServer : '';
	}

	function hydrateFromSnapshot(snapshot: { dns: AppDnsConfig; digest: string }) {
		const clonedBase = JSON.parse(JSON.stringify(snapshot.dns)) as AppDnsConfig;
		const view = readMobileDnsFromConfig(clonedBase);
		mode = view.mode;
		dnsHijack = view.dnsHijack;
		defaultServer = view.defaultServer;
		directServer = view.directServer;
		nodeServer = view.nodeServer;
		addressFamily = view.addressFamily;
		fakeIpCidr = view.fakeIpCidr;
		fakeIpIpv6Cidr = view.fakeIpIpv6Cidr;
		fakeIpExcludeText = view.fakeIpExcludeDomains.join('\n');
		dispatchCount = view.dispatchCount;
		loadedBaseDns = clonedBase;
		loadedDigest = snapshot.digest;
		baseConfigOverride = undefined;
		syncPresetSelections();
		initialReadDone = true;
	}

	async function loadEffectiveDnsSnapshot(options?: { showErrorOnFailure?: boolean }) {
		const seq = ++loadSeq;
		reloading = true;
		saveError = null;
		resetNotice = null;
		try {
			const snapshot = await mobileApp.refreshEffectiveDns();
			if (!mounted || seq !== loadSeq) return;
			if (snapshot) {
				hydrateFromSnapshot(snapshot);
			} else {
				initialReadDone = false;
				loadedBaseDns = undefined;
				loadedDigest = null;
				baseConfigOverride = undefined;
				if (options?.showErrorOnFailure) {
					saveError = mobileApp.dnsLoadError || '读取当前有效 DNS 配置失败，请稍后重试。';
				}
			}
		} finally {
			if (mounted && seq === loadSeq) {
				reloading = false;
			}
		}
	}

	async function handleReloadEffectiveDns() {
		if (reloading || saving) return;
		await loadEffectiveDnsSnapshot({ showErrorOnFailure: true });
	}

	onMount(() => {
		void loadEffectiveDnsSnapshot();
		return () => {
			mounted = false;
		};
	});

	const loadingEffectiveDns = $derived(reloading || mobileApp.dnsLoadState === 'loading');
	const formDisabled = $derived(!initialReadDone || loadingEffectiveDns || saving);
	const dnsReady = $derived(
		initialReadDone &&
			mobileApp.dnsLoadState === 'loaded' &&
			Boolean(loadedDigest) &&
			Boolean(loadedBaseDns),
	);
	const dnsLoadFailed = $derived(mobileApp.dnsLoadState === 'error');
	const activeBaseConfig = $derived(baseConfigOverride ?? loadedBaseDns);
	const loadedView = $derived(loadedBaseDns ? readMobileDnsFromConfig(loadedBaseDns) : null);
	const defaultValidation = $derived(validateRemoteDnsInput(defaultServer));
	const directValidation = $derived(validateOptionalDnsInput(directServer));
	const nodeValidation = $derived(validateOptionalDnsInput(nodeServer));
	const draftResult = $derived(
		buildMobileDnsDraft(activeBaseConfig, {
			mode,
			dnsHijack,
			defaultServer,
			directServer,
			nodeServer,
			addressFamily,
			fakeIpCidr,
			fakeIpIpv6Cidr,
			fakeIpExcludeDomains: fakeIpExcludeText,
		}),
	);

	const draftErrors = $derived(
		draftResult.issues.filter((issue) => issue.severity === 'error'),
	);
	const nodePolicyError = $derived(
		draftErrors.find((issue) => issue.field === 'policy.node_server')?.message ?? null,
	);
	const fakeIpCidrError = $derived(
		draftErrors.find((issue) => issue.field === 'answer.cidr')?.message ?? null,
	);
	const fakeIpIpv6CidrError = $derived(
		draftErrors.find((issue) => issue.field === 'answer.ipv6_cidr')?.message ?? null,
	);
	const advancedError = $derived(
		!nodeValidation.ok
			? nodeValidation.error
			: (nodePolicyError ?? fakeIpCidrError ?? fakeIpIpv6CidrError ?? null),
	);
	const hasAdvancedError = $derived(mode !== 'disabled' && Boolean(advancedError));
	const hasAdvancedChanges = $derived.by(() => {
		if (!initialReadDone || !loadedView || mode === 'disabled') return false;
		if (dnsHijack !== loadedView.dnsHijack) return true;
		if (nodeServer.trim() !== loadedView.nodeServer.trim()) return true;
		if (mode === 'fake_ip') {
			if (fakeIpCidr.trim() !== loadedView.fakeIpCidr.trim()) return true;
			if (fakeIpIpv6Cidr.trim() !== loadedView.fakeIpIpv6Cidr.trim()) return true;
			if (fakeIpExcludeText.trim() !== loadedView.fakeIpExcludeDomains.join('\n').trim()) {
				return true;
			}
		}
		return false;
	});
	const defaultChoiceLabel = $derived(resolveDnsPresetLabel(defaultChoice, DEFAULT_DNS_PRESETS));
	const directChoiceLabel = $derived(resolveDnsPresetLabel(directChoice, DIRECT_DNS_PRESETS));
	const nodeChoiceLabel = $derived(resolveDnsPresetLabel(nodeChoice, NODE_DNS_PRESETS));
	const selectedAddressFamilyLabel = $derived(
		ADDRESS_FAMILY_OPTIONS.find((option) => option.value === addressFamily)?.label ??
			ADDRESS_FAMILY_OPTIONS[0].label,
	);
	const serverSectionError = $derived(
		!defaultValidation.ok
			? defaultValidation.error
			: !directValidation.ok
				? directValidation.error
				: null,
	);
	const hasCustomServerInput = $derived(
		defaultChoice === CUSTOM_PRESET || directChoice === CUSTOM_PRESET,
	);
	const hasChanges = $derived.by(() => {
		if (!initialReadDone || !loadedView) return false;
		if (Boolean(baseConfigOverride)) return true;
		if (mode !== loadedView.mode) return true;
		if (mode === 'disabled') return false;
		if (defaultServer.trim() !== loadedView.defaultServer.trim()) return true;
		if (directServer.trim() !== loadedView.directServer.trim()) return true;
		if (addressFamily !== loadedView.addressFamily) return true;
		return hasAdvancedChanges;
	});
	const canSave = $derived(!formDisabled && dnsReady && draftResult.ok && hasChanges);

	function clearFeedback() {
		if (formDisabled) return;
		saveError = null;
		resetNotice = null;
	}

	function handleModeChange(value: string) {
		if (formDisabled) return;
		const nextMode = value as DnsMode;
		mode = nextMode;
		if (nextMode === 'fake_ip') {
			dnsHijack = true;
		} else if (nextMode === 'disabled') {
			dnsHijack = false;
		}
		clearFeedback();
	}

	function handleDefaultChoiceChange(next: string) {
		if (formDisabled || !next || next === defaultChoice) return;
		if (defaultChoice === CUSTOM_PRESET) {
			customDefaultDraft = defaultServer;
		}
		defaultChoice = next;
		defaultServer = resolveDnsServerFromChoice(next, customDefaultDraft, defaultServer);
		clearFeedback();
	}

	function handleDirectChoiceChange(next: string) {
		if (formDisabled || !next || next === directChoice) return;
		if (directChoice === CUSTOM_PRESET) {
			customDirectDraft = directServer;
		}
		directChoice = next;
		directServer = resolveDnsServerFromChoice(next, customDirectDraft, directServer);
		clearFeedback();
	}

	function handleNodeChoiceChange(next: string) {
		if (formDisabled || !next || next === nodeChoice) return;
		if (nodeChoice === CUSTOM_PRESET) {
			customNodeDraft = nodeServer;
		}
		nodeChoice = next;
		nodeServer = resolveDnsServerFromChoice(next, customNodeDraft, nodeServer);
		clearFeedback();
	}

	function handleAddressFamilyChange(next: string) {
		if (formDisabled || !next || next === addressFamily) return;
		addressFamily = next as DnsAddressFamilyPolicy;
		clearFeedback();
	}

	function handleRestoreRecommended() {
		if (formDisabled) return;
		const targetMode: Exclude<DnsMode, 'disabled'> = mode === 'real' ? 'real' : 'fake_ip';
		const recommended = createRecommendedMobileDnsDraft(targetMode);
		baseConfigOverride = recommended.baseConfig;
		mode = recommended.snapshot.mode;
		dnsHijack = recommended.snapshot.dnsHijack;
		defaultServer = recommended.snapshot.defaultServer;
		directServer = recommended.snapshot.directServer;
		nodeServer = recommended.snapshot.nodeServer;
		addressFamily = recommended.snapshot.addressFamily;
		fakeIpCidr = recommended.snapshot.fakeIpCidr;
		fakeIpIpv6Cidr = recommended.snapshot.fakeIpIpv6Cidr;
		fakeIpExcludeText = recommended.snapshot.fakeIpExcludeDomains.join('\n');
		dispatchCount = recommended.snapshot.dispatchCount;
		syncPresetSelections();
		saveError = null;
		resetNotice = '已载入推荐 DNS 配置，点击右上角「保存」生效。';
	}

	async function handleSave() {
		if (formDisabled) return;
		resetNotice = null;
		if (!dnsReady || !loadedDigest || !activeBaseConfig) {
			saveError = mobileApp.dnsLoadError || '当前有效 DNS 配置尚未加载完成，请先重新加载后再保存。';
			return;
		}
		if (!draftResult.ok) {
			if (hasAdvancedError) advancedOpen = true;
			saveError = draftResult.error;
			return;
		}
		saving = true;
		saveError = null;
		const digestBeforeSave = loadedDigest;
		const baseBeforeSave = activeBaseConfig;
		try {
			const saved = await mobileApp.saveDnsSettings(
				{
					mode,
					dnsHijack,
					defaultServer,
					directServer,
					nodeServer,
					addressFamily,
					fakeIpCidr,
					fakeIpIpv6Cidr,
					fakeIpExcludeDomains: fakeIpExcludeText,
				},
				{
					baseDns: baseBeforeSave,
					expectedDigest: digestBeforeSave,
				},
			);
			if (saved) {
				if (mounted && mobileNav.currentRoute?.page === 'dns') {
					mobileNav.back();
				}
			} else {
				const errMsg = mobileApp.lastActionError || 'DNS 设置未能保存，请检查配置后重试。';
				const latestSnapshot = mobileApp.dnsEffectiveSnapshot;
				if (latestSnapshot && latestSnapshot.digest !== digestBeforeSave) {
					hydrateFromSnapshot(latestSnapshot);
				}
				saveError = errMsg;
			}
		} finally {
			if (mounted) {
				saving = false;
			}
		}
	}

	function handleSubmit(event: SubmitEvent) {
		event.preventDefault();
		void handleSave();
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	{#snippet saveBtn()}
		<button
			data-slot="surface-button"
			type="button"
			disabled={!canSave}
			class="inline-flex min-h-[44px] min-w-[44px] items-center justify-center rounded-[8px] px-2 text-[16px] font-semibold text-m-blue-text transition-opacity duration-150 active:opacity-60 disabled:cursor-not-allowed disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => void handleSave()}
		>
			{saving ? '保存中' : '保存'}
		</button>
	{/snippet}

	<MobileSubHeader title="DNS" right={saveBtn} />

	<form
		class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
		onsubmit={handleSubmit}
	>
		{#if dnsLoadFailed}
			<div
				role="alert"
				class="mx-4 mt-2 flex flex-col gap-2.5 rounded-[14px] bg-m-red-soft px-4 py-3 text-[13px] leading-[18px] font-normal text-m-red-text"
			>
				<p>{mobileApp.dnsLoadError || '读取当前有效 DNS 配置失败，为避免覆盖已有配置已暂停保存。'}</p>
				<button
					data-slot="surface-button"
					type="button"
					disabled={loadingEffectiveDns || saving}
					class="flex min-h-[44px] w-full items-center justify-center gap-1.5 rounded-[10px] bg-m-card/85 px-3 text-[14px] leading-[20px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-70 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => void handleReloadEffectiveDns()}
				>
					<RefreshCw
						size={16}
						strokeWidth={1.75}
						class={loadingEffectiveDns ? 'animate-spin' : ''}
						aria-hidden="true"
					/>
					<span>{loadingEffectiveDns ? '正在重新加载…' : '重新加载 DNS 配置'}</span>
				</button>
			</div>
		{:else if !initialReadDone || (loadingEffectiveDns && !dnsReady)}
			<p
				role="status"
				class="mx-4 mt-2 rounded-[14px] bg-m-blue-soft px-4 py-2.5 text-[13px] leading-[18px] font-normal text-m-blue-text"
			>
				正在读取当前有效 DNS 配置…
			</p>
		{/if}

		<!-- 分组 1：解析模式 -->
		<div class="shrink-0 px-8 pt-3 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			解析模式
		</div>
		<div class="mx-4 mb-0">
			<SegmentedControl.Root
				variant="mobile"
				value={mode}
				disabled={formDisabled}
				onValueChange={handleModeChange}
				aria-label="解析模式"
			>
				<SegmentedControl.Item size="mobile" value="fake_ip">Fake-IP</SegmentedControl.Item>
				<SegmentedControl.Item size="mobile" value="real">真实 IP</SegmentedControl.Item>
				<SegmentedControl.Item size="mobile" value="disabled">停用</SegmentedControl.Item>
			</SegmentedControl.Root>
		</div>
		<p class="shrink-0 px-8 pt-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
			{MODE_DESCRIPTIONS[mode]}
		</p>

		{#if mode === 'disabled'}
			{#if dispatchCount > 0}
				<p class="shrink-0 px-8 pt-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
					已保留 <span class="font-num tnum">{dispatchCount}</span> 条桌面端分流规则，随时可切回启用。
				</p>
			{/if}
		{:else}
			<!-- 分组 2：DNS 服务器 -->
			<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
				DNS 服务器
			</div>
			<Card variant="mobile" class="m-divider-list mx-4 mb-0">
				<!-- 第 1 行：默认 DNS -->
				<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">默认 DNS</span>
					<Select.Root
						type="single"
						value={defaultChoice}
						disabled={formDisabled}
						onValueChange={handleDefaultChoiceChange}
					>
						<Select.Trigger
							aria-label="默认 DNS"
							class={`${SELECT_TRIGGER_CLASS} ${!defaultValidation.ok ? 'text-m-red-text' : ''}`}
						>
							<span class="truncate">{defaultChoiceLabel}</span>
						</Select.Trigger>
						<Select.Content class={SELECT_CONTENT_CLASS}>
							{#each DEFAULT_DNS_PRESETS as preset (preset.value)}
								<Select.Item value={preset.value} label={preset.label} class={SELECT_ITEM_CLASS} />
							{/each}
							<Select.Item value={CUSTOM_PRESET} label="自定义" class={SELECT_ITEM_CLASS} />
						</Select.Content>
					</Select.Root>
				</div>
				{#if defaultChoice === CUSTOM_PRESET}
					<label
						class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center px-4 transition-colors focus-within:bg-m-fill/60"
					>
						<span class="sr-only">自定义默认 DNS 地址</span>
						<Input
							id="mobile-default-dns"
							type="text"
							disabled={formDisabled}
							bind:value={defaultServer}
							oninput={() => {
								customDefaultDraft = defaultServer;
								clearFeedback();
							}}
							placeholder="输入 IP 或 https://、tls:// 地址"
							autocomplete="off"
							autocapitalize="off"
							spellcheck={false}
							aria-invalid={!defaultValidation.ok}
							aria-describedby="mobile-dns-servers-note"
							class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-left`}
						/>
					</label>
				{/if}

				<!-- 第 2 行：国内直连 DNS -->
				<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">国内直连 DNS</span>
					<Select.Root
						type="single"
						value={directChoice}
						disabled={formDisabled}
						onValueChange={handleDirectChoiceChange}
					>
						<Select.Trigger
							aria-label="国内直连 DNS"
							class={`${SELECT_TRIGGER_CLASS} ${!directValidation.ok ? 'text-m-red-text' : ''}`}
						>
							<span class="truncate">{directChoiceLabel}</span>
						</Select.Trigger>
						<Select.Content class={SELECT_CONTENT_CLASS}>
							{#each DIRECT_DNS_PRESETS as preset (preset.value)}
								<Select.Item value={preset.value} label={preset.label} class={SELECT_ITEM_CLASS} />
							{/each}
							<Select.Item value={CUSTOM_PRESET} label="自定义" class={SELECT_ITEM_CLASS} />
						</Select.Content>
					</Select.Root>
				</div>
				{#if directChoice === CUSTOM_PRESET}
					<label
						class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center px-4 transition-colors focus-within:bg-m-fill/60"
					>
						<span class="sr-only">自定义国内直连 DNS 地址</span>
						<Input
							id="mobile-direct-dns"
							type="text"
							disabled={formDisabled}
							bind:value={directServer}
							oninput={() => {
								customDirectDraft = directServer;
								clearFeedback();
							}}
							placeholder="输入国内 DNS 地址"
							autocomplete="off"
							autocapitalize="off"
							spellcheck={false}
							aria-invalid={!directValidation.ok}
							aria-describedby="mobile-dns-servers-note"
							class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-left`}
						/>
					</label>
				{/if}

				<!-- 第 3 行：IP 版本 -->
				<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">IP 版本</span>
					<Select.Root
						type="single"
						value={addressFamily}
						disabled={formDisabled}
						onValueChange={handleAddressFamilyChange}
					>
						<Select.Trigger aria-label="IP 版本" class={SELECT_TRIGGER_CLASS}>
							<span class="truncate">{selectedAddressFamilyLabel}</span>
						</Select.Trigger>
						<Select.Content class={SELECT_CONTENT_CLASS}>
							{#each ADDRESS_FAMILY_OPTIONS as option (option.value)}
								<Select.Item value={option.value} label={option.label} class={SELECT_ITEM_CLASS} />
							{/each}
						</Select.Content>
					</Select.Root>
				</div>
			</Card>
			<p
				id="mobile-dns-servers-note"
				class="shrink-0 px-8 pt-1.5 text-[13px] leading-[18px] font-normal {serverSectionError
					? 'text-m-red-text'
					: 'text-m-muted'}"
			>
				{#if serverSectionError}
					{serverSectionError}
				{:else if hasCustomServerInput}
					支持 IP、https:// (DoH)、tls:// (DoT)、quic:// (DoQ) 或 system。
				{:else}
					国内网站走直连 DNS，其余网站走默认 DNS。
				{/if}
			</p>

			<!-- 分组 3：高级选项（默认折叠） -->
			<Card variant="mobile" class="m-divider-list mx-4 mt-5 mb-0">
				<button
					data-slot="surface-button"
					type="button"
					disabled={formDisabled}
					aria-expanded={advancedOpen}
					class="m-divider-row m-divider-inset-text flex min-h-[52px] w-full items-center justify-between gap-3 px-4 text-left transition-colors duration-150 active:bg-m-fill disabled:cursor-not-allowed disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => {
						if (!formDisabled) advancedOpen = !advancedOpen;
					}}
				>
					<span class="text-[16px] leading-[22px] font-normal text-m-text">高级选项</span>
					<span class="flex items-center gap-1.5">
						{#if hasAdvancedError}
							<span class="text-[13px] leading-[18px] font-normal text-m-red-text">需检查</span>
						{:else if hasAdvancedChanges}
							<span class="text-[13px] leading-[18px] font-normal text-m-muted">已修改</span>
						{/if}
						{#if advancedOpen}
							<ChevronUp size={16} strokeWidth={2} class="text-m-dim" aria-hidden="true" />
						{:else}
							<ChevronDown size={16} strokeWidth={2} class="text-m-dim" aria-hidden="true" />
						{/if}
					</span>
				</button>

				{#if advancedOpen}
					<!-- 1. 接管全局 DNS（53 端口） -->
					<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4">
						<span class="text-[16px] leading-[22px] font-normal text-m-text">接管全局 DNS（53 端口）</span>
						<Switch
							size="ios"
							aria-label="接管全局 DNS（53 端口）"
							disabled={formDisabled}
							bind:checked={
								() => dnsHijack,
								(v) => {
									if (!formDisabled) {
										dnsHijack = v;
										clearFeedback();
									}
								}
							}
						/>
					</div>

					<!-- 2. 节点服务器解析 -->
					<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4">
						<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">节点服务器解析</span>
						<Select.Root
							type="single"
							value={nodeChoice}
							disabled={formDisabled}
							onValueChange={handleNodeChoiceChange}
						>
							<Select.Trigger
								aria-label="节点服务器解析"
								class={`${SELECT_TRIGGER_CLASS} ${!nodeValidation.ok || Boolean(nodePolicyError) ? 'text-m-red-text' : ''}`}
							>
								<span class="truncate">{nodeChoiceLabel}</span>
							</Select.Trigger>
							<Select.Content class={SELECT_CONTENT_CLASS}>
								{#each NODE_DNS_PRESETS as preset (preset.value)}
									<Select.Item value={preset.value} label={preset.label} class={SELECT_ITEM_CLASS} />
								{/each}
								<Select.Item value={CUSTOM_PRESET} label="自定义" class={SELECT_ITEM_CLASS} />
							</Select.Content>
						</Select.Root>
					</div>
					{#if nodeChoice === CUSTOM_PRESET}
						<label
							class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center px-4 transition-colors focus-within:bg-m-fill/60"
						>
							<span class="sr-only">自定义节点服务器解析 DNS 地址</span>
							<Input
								id="mobile-node-dns"
								type="text"
								disabled={formDisabled}
								bind:value={nodeServer}
								oninput={() => {
									customNodeDraft = nodeServer;
									clearFeedback();
								}}
								placeholder="输入节点解析 DNS 地址"
								autocomplete="off"
								autocapitalize="off"
								spellcheck={false}
								aria-invalid={!nodeValidation.ok || Boolean(nodePolicyError)}
								aria-describedby="mobile-dns-advanced-note"
								class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-left`}
							/>
						</label>
					{/if}

					<!-- 3-5. Fake-IP 专项设置 -->
					{#if mode === 'fake_ip'}
						<label
							class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center gap-3 px-4 transition-colors focus-within:bg-m-fill/60"
						>
							<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">Fake-IPv4 网段</span>
							<Input
								id="mobile-fakeip-cidr"
								type="text"
								disabled={formDisabled}
								bind:value={fakeIpCidr}
								oninput={clearFeedback}
								placeholder="198.18.0.0/15"
								autocomplete="off"
								autocapitalize="off"
								spellcheck={false}
								aria-invalid={Boolean(fakeIpCidrError)}
								aria-describedby="mobile-dns-advanced-note"
								class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
							/>
						</label>

						<label
							class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center gap-3 px-4 transition-colors focus-within:bg-m-fill/60"
						>
							<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">Fake-IPv6 网段</span>
							<Input
								id="mobile-fakeip-ipv6-cidr"
								type="text"
								disabled={formDisabled}
								bind:value={fakeIpIpv6Cidr}
								oninput={clearFeedback}
								placeholder="fd00::/96"
								autocomplete="off"
								autocapitalize="off"
								spellcheck={false}
								aria-invalid={Boolean(fakeIpIpv6CidrError)}
								aria-describedby="mobile-dns-advanced-note"
								class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
							/>
						</label>

						<div class="m-divider-row m-divider-inset-text px-4 py-3 transition-colors focus-within:bg-m-fill/60">
							<label
								for="mobile-fakeip-exclude"
								class="block text-[16px] leading-[22px] font-normal text-m-text"
							>
								Fake-IP 排除域名
							</label>
							<Textarea
								id="mobile-fakeip-exclude"
								rows={3}
								disabled={formDisabled}
								bind:value={fakeIpExcludeText}
								oninput={clearFeedback}
								placeholder="每行或逗号分隔，如 *.lan, local.test"
								autocomplete="off"
								autocapitalize="off"
								spellcheck={false}
								class="mt-1 min-h-[72px] rounded-none border-0 bg-transparent px-0 py-1.5 font-num tnum text-[15px] leading-[22px] font-normal text-m-text placeholder:text-m-placeholder shadow-none caret-m-blue focus-visible:border-0 focus-visible:shadow-none focus-visible:ring-0"
							/>
						</div>
					{/if}

					<!-- 6. 桌面端分流规则（仅 > 0 时显示） -->
					{#if dispatchCount > 0}
						<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4">
							<span class="text-[16px] leading-[22px] font-normal text-m-text">桌面端分流规则</span>
							<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
								已保留 {dispatchCount} 条
							</span>
						</div>
					{/if}
				{/if}
			</Card>
			{#if advancedOpen}
				<p
					id="mobile-dns-advanced-note"
					class="shrink-0 px-8 pt-1.5 text-[13px] leading-[18px] font-normal {advancedError
						? 'text-m-red-text'
						: 'text-m-muted'}"
				>
					{advancedError ?? '修改以上参数不影响已保留的桌面端自定义 DNS 分流规则。'}
				</p>
			{/if}
		{/if}

		<!-- 分组 4：恢复推荐配置 -->
		<Card variant="mobile" class="mx-4 mt-5 mb-0">
			<button
				data-slot="surface-button"
				type="button"
				disabled={formDisabled}
				class="flex min-h-[52px] w-full items-center justify-center px-4 text-center text-[16px] leading-[22px] font-normal text-m-blue-text transition-colors active:bg-m-fill disabled:cursor-not-allowed disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				onclick={handleRestoreRecommended}
			>
				恢复推荐配置
			</button>
		</Card>

		{#if resetNotice}
			<p
				role="status"
				class="mx-4 mt-4 rounded-[14px] bg-m-blue-soft px-4 py-2.5 text-[13px] leading-[18px] font-normal text-m-blue-text"
			>
				{resetNotice}
			</p>
		{/if}

		{#if saveError}
			<p
				role="alert"
				class="mx-4 mt-4 rounded-[14px] bg-m-red-soft px-4 py-2.5 text-[13px] leading-[18px] font-normal text-m-red-text"
			>
				{saveError}
			</p>
		{:else if initialReadDone && !draftResult.ok && hasAdvancedError && !advancedOpen}
			<div
				role="alert"
				class="mx-4 mt-4 flex items-center justify-between gap-2 rounded-[14px] bg-m-red-soft px-4 py-2.5 text-[13px] leading-[18px] font-normal text-m-red-text"
			>
				<span class="min-w-0 flex-1">{draftResult.error}</span>
				<button
					data-slot="surface-button"
					type="button"
					class="inline-flex min-h-[44px] flex-none items-center rounded-[8px] px-2 text-[13px] font-medium text-m-red-text underline underline-offset-2 active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => (advancedOpen = true)}
				>
					查看高级选项
				</button>
			</div>
		{/if}
	</form>
</div>
