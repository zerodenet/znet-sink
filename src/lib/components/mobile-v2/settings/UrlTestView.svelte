<script lang="ts">
	import { onMount } from 'svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import * as Select from '$lib/components/ui/select';
	import {
		URL_TEST_PRESETS,
		mobileApp,
		validateUrlTestTolerance,
		validateUrlTestUrl,
	} from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const CUSTOM_PRESET = '__custom__';
	const INLINE_INPUT_CLASS =
		'h-11 rounded-none border-0 bg-transparent p-0 font-num tnum text-[16px] leading-[22px] font-normal text-m-text shadow-none caret-m-blue placeholder:text-m-placeholder focus-visible:border-0 focus-visible:shadow-none focus-visible:ring-0 aria-[invalid=true]:text-m-red-text';

	function resolvePresetChoice(rawUrl: string): string {
		const trimmed = rawUrl.trim();
		return URL_TEST_PRESETS.find((preset) => preset.url === trimmed)?.url ?? CUSTOM_PRESET;
	}

	let urlInput = $state(mobileApp.urlTestUrl);
	let selectedSource = $state<string>(resolvePresetChoice(mobileApp.urlTestUrl));
	let customUrlDraft = $state<string>(
		resolvePresetChoice(mobileApp.urlTestUrl) === CUSTOM_PRESET ? mobileApp.urlTestUrl : '',
	);
	let toleranceStr = $state(String(mobileApp.urlTestToleranceMs));
	let baseUrl = $state(mobileApp.urlTestUrl);
	let baseTolerance = $state(mobileApp.urlTestToleranceMs);
	let initialLoaded = $state(false);
	let initialLoadError = $state<string | null>(null);
	let urlDirty = $state(false);
	let toleranceDirty = $state(false);
	let saving = $state(false);
	let restoring = $state(false);
	let saveError = $state<string | null>(null);

	let activeInstance = true;
	let loadSeq = 0;

	const urlValidation = $derived(validateUrlTestUrl(urlInput));
	const toleranceValidation = $derived(validateUrlTestTolerance(toleranceStr));
	const busy = $derived(saving || restoring);
	const controlsDisabled = $derived(busy || !initialLoaded);
	const dirtyFieldsValid = $derived(
		(!urlDirty || urlValidation.ok) && (!toleranceDirty || toleranceValidation.ok),
	);
	const hasDirtyChanges = $derived(
		(urlDirty && urlInput.trim() !== baseUrl) ||
			(toleranceDirty && toleranceStr.trim() !== String(baseTolerance)),
	);
	const canSave = $derived(!controlsDisabled && hasDirtyChanges && dirtyFieldsValid);
	const selectedSourceLabel = $derived(
		selectedSource === CUSTOM_PRESET
			? '自定义'
			: (URL_TEST_PRESETS.find((preset) => preset.url === selectedSource)?.label ?? '自定义'),
	);
	const distinctGroupTolerances = $derived(
		Array.from(new Set(mobileApp.urlTestGroupTolerances)),
	);
	const hasActiveProfile = $derived(mobileApp.hasActiveProfile);

	function syncFromApp() {
		const nextUrl = mobileApp.urlTestUrl;
		urlInput = nextUrl;
		toleranceStr = String(mobileApp.urlTestToleranceMs);
		baseUrl = nextUrl;
		baseTolerance = mobileApp.urlTestToleranceMs;
		const choice = resolvePresetChoice(nextUrl);
		selectedSource = choice;
		customUrlDraft = choice === CUSTOM_PRESET ? nextUrl : '';
		urlDirty = false;
		toleranceDirty = false;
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
		syncFromApp();
		initialLoaded = true;
	}

	onMount(() => {
		void loadInitialSettings();
		return () => {
			activeInstance = false;
		};
	});

	function handleSourceChange(next: string) {
		if (controlsDisabled || !next || next === selectedSource) return;
		if (next === CUSTOM_PRESET) {
			selectedSource = CUSTOM_PRESET;
			urlInput = customUrlDraft || urlInput;
		} else {
			if (selectedSource === CUSTOM_PRESET) {
				customUrlDraft = urlInput;
			}
			selectedSource = next;
			urlInput = next;
		}
		urlDirty = true;
		saveError = null;
	}

	async function handleSave() {
		if (!canSave) return;
		const payload: { url?: string; toleranceMs?: string } = {};
		if (urlDirty && urlInput.trim() !== baseUrl) {
			payload.url = urlInput;
		}
		if (toleranceDirty && toleranceStr.trim() !== String(baseTolerance)) {
			payload.toleranceMs = toleranceStr;
		}
		if (Object.keys(payload).length === 0) {
			if (activeInstance && mobileNav.currentRoute?.page === 'url-test') {
				mobileNav.back();
			}
			return;
		}
		saving = true;
		saveError = null;
		try {
			const ok = await mobileApp.saveUrlTestSettings(payload);
			if (!activeInstance) return;
			if (ok) {
				if (mobileNav.currentRoute?.page === 'url-test') {
					mobileNav.back();
				}
			} else {
				saveError = mobileApp.lastActionError || '保存测速设置失败';
			}
		} finally {
			if (activeInstance) {
				saving = false;
			}
		}
	}

	async function handleRestore() {
		if (controlsDisabled || !mobileApp.urlTestLocallyEdited) return;
		restoring = true;
		saveError = null;
		try {
			const ok = await mobileApp.restoreUrlTestSettings();
			if (!activeInstance) return;
			if (ok) {
				syncFromApp();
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

	<MobileSubHeader title="测速设置" right={saveBtn} />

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
				正在读取当前测速设置…
			</p>
		{/if}

		<!-- Group 1: 测速地址 -->
		<div class="shrink-0 px-8 pt-2 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
			测速地址
		</div>
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-0">
			<div class="m-divider-row flex min-h-[52px] items-center justify-between gap-3 px-4">
				<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">测速源</span>
				<Select.Root
					type="single"
					value={selectedSource}
					disabled={controlsDisabled}
					onValueChange={handleSourceChange}
				>
					<Select.Trigger
						aria-label="测速源"
						class="flex h-11 w-auto min-w-[116px] max-w-[180px] items-center justify-end gap-1.5 rounded-[10px] border-0 bg-transparent px-1 text-right text-[15px] leading-[20px] font-normal text-m-blue-text shadow-none focus-visible:ring-0 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue [&_svg]:text-m-dim"
					>
						<span class="truncate">{selectedSourceLabel}</span>
					</Select.Trigger>
					<Select.Content class="rounded-[14px] border border-m-line bg-m-card p-1 text-m-text shadow-lg">
						{#each URL_TEST_PRESETS as preset (preset.url)}
							<Select.Item
								value={preset.url}
								label={preset.label}
								class="min-h-[44px] rounded-[10px] py-2 pr-9 pl-3 text-[14px] leading-[20px] text-m-text data-highlighted:bg-m-fill data-highlighted:text-m-text"
							/>
						{/each}
						<Select.Item
							value={CUSTOM_PRESET}
							label="自定义"
							class="min-h-[44px] rounded-[10px] py-2 pr-9 pl-3 text-[14px] leading-[20px] text-m-text data-highlighted:bg-m-fill data-highlighted:text-m-text"
						/>
					</Select.Content>
				</Select.Root>
			</div>

			{#if selectedSource !== CUSTOM_PRESET}
				<div id="mobile-url-test-url-value" class="m-divider-row flex min-h-[52px] items-center px-4 py-3">
					<span class="min-w-0 flex-1 truncate font-num tnum text-[15px] leading-[20px] font-normal text-m-sub select-all">
						{urlInput}
					</span>
				</div>
			{:else}
				<label
					class="m-divider-row flex min-h-[52px] items-center px-4 transition-colors focus-within:bg-m-fill/60"
				>
					<span class="sr-only">自定义测速地址</span>
					<Input
						id="mobile-url-test-url"
						type="url"
						autocomplete="off"
						autocapitalize="off"
						spellcheck={false}
						inputmode="url"
						placeholder="https://example.com/generate_204"
						disabled={controlsDisabled}
						aria-invalid={urlDirty && !urlValidation.ok}
						aria-describedby="mobile-url-test-url-note"
						bind:value={urlInput}
						oninput={() => {
							urlDirty = true;
							saveError = null;
							customUrlDraft = urlInput;
						}}
						class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-left`}
					/>
				</label>
			{/if}
		</Card>
		<p
			id="mobile-url-test-url-note"
			class="shrink-0 px-8 pt-2 text-[12px] leading-[17px] font-normal {urlDirty && !urlValidation.ok
				? 'text-m-red-text'
				: 'text-m-muted'}"
		>
			{urlDirty && !urlValidation.ok
				? urlValidation.error
				: '用于所有配置；策略组自带的测速地址不受影响。'}
		</p>

		<!-- Group 2: 自动选择 -->
		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
			自动选择
		</div>
		<Card variant="mobile" class="mx-4 mb-0">
			<label
				class="flex min-h-[52px] items-center gap-1 px-4 transition-colors focus-within:bg-m-fill/60"
			>
				<span class="flex-1 text-[16px] leading-[22px] font-normal text-m-text">延迟容差</span>
				<Input
					id="mobile-url-test-tolerance"
					type="text"
					inputmode="numeric"
					bind:value={toleranceStr}
					oninput={() => {
						toleranceDirty = true;
						saveError = null;
					}}
					disabled={controlsDisabled}
					placeholder="50"
					autocomplete="off"
					autocapitalize="off"
					spellcheck={false}
					aria-invalid={toleranceDirty && !toleranceValidation.ok}
					aria-describedby="mobile-url-test-tolerance-note"
					class={`${INLINE_INPUT_CLASS} w-[72px] flex-none text-right`}
				/>
				<span class="flex-none font-num tnum text-[13px] leading-[18px] text-m-sub">ms</span>
			</label>
		</Card>
		<p
			id="mobile-url-test-tolerance-note"
			class="shrink-0 px-8 pt-2 text-[12px] leading-[17px] font-normal {toleranceDirty && !toleranceValidation.ok
				? 'text-m-red-text'
				: 'text-m-muted'}"
		>
			{#if toleranceDirty && !toleranceValidation.ok}
				{toleranceValidation.error}
			{:else}
				新节点比当前节点快出这个值才切换，0 表示总选最快。默认 50 ms。{#if distinctGroupTolerances.length > 1} 策略组目前分别为 {distinctGroupTolerances.join(' / ')} ms，保存后统一。{/if}
			{/if}
		</p>

		<!-- Conditional 恢复配置值 / 恢复默认值 -->
		{#if initialLoaded && mobileApp.urlTestLocallyEdited}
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
				当前为客户端设置，切换配置后仍然生效。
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
