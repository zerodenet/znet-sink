<script lang="ts">
	import { onMount } from 'svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import {
		DEFAULT_LOCAL_PROXY_HOST,
		DEFAULT_LOCAL_PROXY_PORT,
		mobileApp,
		validateLocalProxyEndpoint,
	} from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const INLINE_INPUT_CLASS =
		'h-11 rounded-none border-0 bg-transparent p-0 font-num tnum text-[16px] leading-[22px] font-normal text-m-text shadow-none caret-m-blue placeholder:text-m-placeholder focus-visible:border-0 focus-visible:shadow-none focus-visible:ring-0 aria-[invalid=true]:text-m-red-text';

	let hostInput = $state(mobileApp.localProxyHost);
	let portStr = $state(String(mobileApp.mixedPort));
	let baseHost = $state(mobileApp.localProxyHost);
	let basePort = $state(mobileApp.mixedPort);
	let initialLoaded = $state(false);
	let initialLoadError = $state<string | null>(null);
	let hostDirty = $state(false);
	let portDirty = $state(false);
	let saving = $state(false);
	let restoring = $state(false);
	let saveError = $state<string | null>(null);

	let activeInstance = true;
	let loadSeq = 0;

	const hostValidation = $derived(validateLocalProxyEndpoint(hostInput, DEFAULT_LOCAL_PROXY_PORT));
	const portValidation = $derived(validateLocalProxyEndpoint(DEFAULT_LOCAL_PROXY_HOST, portStr));
	const hostError = $derived(!hostValidation.ok ? hostValidation.error : null);
	const portError = $derived(!portValidation.ok ? portValidation.error : null);
	const allowLan = $derived(
		hostInput.trim() === '0.0.0.0' || hostInput.trim() === '::' || hostInput.trim() === '[::]',
	);
	const hasActiveProfile = $derived(mobileApp.hasActiveProfile);
	const busy = $derived(saving || restoring);
	const controlsDisabled = $derived(busy || !initialLoaded);
	const dirtyFieldsValid = $derived(
		(!hostDirty || !hostError) && (!portDirty || !portError),
	);
	const hasDirtyChanges = $derived(
		(hostDirty && hostInput.trim() !== baseHost) ||
			(portDirty && portStr.trim() !== String(basePort)),
	);
	const canSave = $derived(!controlsDisabled && hasDirtyChanges && dirtyFieldsValid);

	function syncFromStore() {
		hostInput = mobileApp.localProxyHost;
		portStr = String(mobileApp.mixedPort);
		baseHost = mobileApp.localProxyHost;
		basePort = mobileApp.mixedPort;
		hostDirty = false;
		portDirty = false;
	}

	async function loadInitialSettings() {
		const seq = ++loadSeq;
		initialLoadError = null;
		const res = await mobileApp.loadAuthoritativeProfileSettings();
		if (!activeInstance || seq !== loadSeq) return;
		if (!res.ok) {
			initialLoaded = false;
			initialLoadError = res.error;
			return;
		}
		syncFromStore();
		initialLoaded = true;
	}

	onMount(() => {
		void loadInitialSettings();
		return () => {
			activeInstance = false;
		};
	});

	function setAllowLan(enabled: boolean) {
		if (controlsDisabled) return;
		hostInput = enabled ? '0.0.0.0' : '127.0.0.1';
		hostDirty = true;
		saveError = null;
	}

	async function handleSave() {
		if (!canSave) return;
		const payload: { host?: string; port?: string } = {};
		if (hostDirty && hostInput.trim() !== baseHost) {
			payload.host = hostInput;
		}
		if (portDirty && portStr.trim() !== String(basePort)) {
			payload.port = portStr;
		}
		if (Object.keys(payload).length === 0) {
			if (activeInstance && mobileNav.currentRoute?.page === 'mixed-port') {
				mobileNav.back();
			}
			return;
		}
		saving = true;
		saveError = null;
		try {
			const ok = await mobileApp.saveMixedEndpoint(payload);
			if (!activeInstance) return;
			if (ok) {
				if (mobileNav.currentRoute?.page === 'mixed-port') {
					mobileNav.back();
				}
			} else {
				saveError = mobileApp.lastActionError || '保存代理端口配置失败';
			}
		} finally {
			if (activeInstance) {
				saving = false;
			}
		}
	}

	async function handleRestore() {
		if (controlsDisabled || !mobileApp.localProxyLocallyEdited) return;
		restoring = true;
		saveError = null;
		try {
			const ok = await mobileApp.restoreMixedEndpoint();
			if (!activeInstance) return;
			if (ok) {
				syncFromStore();
			} else {
				saveError = mobileApp.lastActionError || (hasActiveProfile ? '恢复配置值失败' : '恢复默认值失败');
			}
		} finally {
			if (activeInstance) {
				restoring = false;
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
			class="inline-flex min-h-[44px] min-w-[44px] items-center justify-center rounded-[8px] px-2 text-[16px] leading-[22px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-60 disabled:cursor-not-allowed disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => void handleSave()}
		>
			{saving ? '保存中' : '保存'}
		</button>
	{/snippet}

	<MobileSubHeader title="混合端口" right={saveBtn} />

	<form
		class="flex min-h-0 flex-1 flex-col overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
		onsubmit={handleSubmit}
	>
		{#if initialLoadError}
			<div
				role="alert"
				class="mx-4 mt-2 flex items-center justify-between gap-3 rounded-[14px] bg-m-red-soft px-4 py-2.5 text-[13px] leading-[18px] font-normal text-m-red-text"
			>
				<span class="min-w-0 flex-1">{initialLoadError}</span>
				<button
					data-slot="surface-button"
					type="button"
					class="inline-flex min-h-[44px] min-w-[44px] flex-none items-center justify-center rounded-[8px] px-2 text-[13px] font-medium text-m-red-text active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => void loadInitialSettings()}
				>
					重试
				</button>
			</div>
		{:else if !initialLoaded}
			<p
				role="status"
				class="mx-4 mt-2 rounded-[14px] bg-m-blue-soft px-4 py-2.5 text-[13px] leading-[18px] font-normal text-m-blue-text"
			>
				正在读取当前代理监听配置…
			</p>
		{/if}

		<!-- Group 1: 本地入站 -->
		<div class="shrink-0 px-8 pt-2 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
			本地入站
		</div>
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-0">
			<label
				class="m-divider-row flex min-h-[52px] items-center gap-3 px-4 transition-colors focus-within:bg-m-fill/60"
			>
				<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">监听地址</span>
				<Input
					id="mobile-mixed-host-input"
					type="text"
					bind:value={hostInput}
					oninput={() => {
						hostDirty = true;
						saveError = null;
					}}
					disabled={controlsDisabled}
					placeholder="127.0.0.1"
					autocomplete="off"
					autocapitalize="off"
					spellcheck={false}
					aria-invalid={hostDirty && Boolean(hostError)}
					aria-describedby="mobile-mixed-port-note"
					class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
				/>
			</label>

			<label
				class="m-divider-row flex min-h-[52px] items-center justify-between gap-3 px-4 transition-colors focus-within:bg-m-fill/60"
			>
				<span class="flex-1 text-[16px] leading-[22px] font-normal text-m-text">端口</span>
				<Input
					id="mobile-mixed-port-input"
					type="text"
					inputmode="numeric"
					bind:value={portStr}
					oninput={() => {
						portDirty = true;
						saveError = null;
					}}
					disabled={controlsDisabled}
					placeholder="7890"
					autocomplete="off"
					autocapitalize="off"
					spellcheck={false}
					aria-invalid={portDirty && Boolean(portError)}
					aria-describedby="mobile-mixed-port-note"
					class={`${INLINE_INPUT_CLASS} w-[72px] flex-none text-right`}
				/>
			</label>

			<div class="m-divider-row flex min-h-[52px] items-center justify-between gap-3 px-4">
				<span class="text-[16px] leading-[22px] font-normal text-m-text">允许局域网连接</span>
				<Switch
					size="ios"
					aria-label="允许局域网连接"
					disabled={controlsDisabled}
					bind:checked={() => allowLan, (v) => setAllowLan(v)}
				/>
			</div>
		</Card>
		<p
			id="mobile-mixed-port-note"
			class="shrink-0 px-8 pt-2 text-[12px] leading-[17px] font-normal {(hostDirty && hostError) || (portDirty && portError)
				? 'text-m-red-text'
				: 'text-m-muted'}"
		>
			{hostDirty && hostError
				? hostError
				: portDirty && portError
					? portError
					: 'HTTP 与 SOCKS 共用这个端口，切换配置后保持不变。开启局域网连接后监听 0.0.0.0。'}
		</p>

		<!-- Conditional 恢复配置值 / 恢复默认值 -->
		{#if initialLoaded && mobileApp.localProxyLocallyEdited}
			<Card variant="mobile" class="mx-4 mt-6 mb-0">
				<button
					data-slot="surface-button"
					type="button"
					disabled={controlsDisabled}
					class="flex min-h-[52px] w-full items-center justify-center px-4 text-center text-[16px] leading-[22px] font-normal text-m-blue-text transition-colors active:bg-m-fill disabled:cursor-not-allowed disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => void handleRestore()}
				>
					{restoring ? '正在恢复…' : hasActiveProfile ? '恢复配置值' : '恢复默认值'}
				</button>
			</Card>
			<p class="shrink-0 px-8 pt-2 text-[12px] leading-[17px] font-normal text-m-muted">
				当前为客户端设置。
			</p>
		{:else if initialLoaded}
			<p class="shrink-0 px-8 pt-6 text-[12px] leading-[17px] font-normal text-m-muted">
				{hasActiveProfile ? '当前值来自配置文件，修改后在本机覆盖' : '当前使用客户端默认值。'}
			</p>
		{/if}

		{#if saveError}
			<p
				role="alert"
				class="mx-4 mt-4 rounded-[14px] bg-m-red-soft px-4 py-3 text-[13px] leading-[18px] font-normal text-m-red-text"
			>
				{saveError}
			</p>
		{/if}
	</form>
</div>
