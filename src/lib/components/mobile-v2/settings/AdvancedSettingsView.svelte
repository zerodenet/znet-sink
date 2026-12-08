<script lang="ts">
	import { onMount } from 'svelte';
	import { ChevronDown, ChevronUp, Radar, Replace, RotateCcw } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import { Textarea } from '$lib/components/ui/textarea';
	import {
		mobileApp,
		parseCustomBypassRules,
		validateTunMtu,
	} from '$lib/features/mobile-v2/state.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	let savingSniff = $state(false);
	let savingSniffOverride = $state(false);
	let sniffError = $state<string | null>(null);

	let mtuStr = $state(String(mobileApp.tunMtu));
	let mtuTouched = $state(false);
	let savingMtu = $state(false);
	let mtuError = $state<string | null>(null);

	let bypassRulesOpen = $state(false);
	let customBypassDraft = $state(mobileApp.tunCustomBypassRules.join('\n'));
	let bypassTouched = $state(false);
	let savingBypass = $state(false);
	let restoringBypass = $state(false);
	let bypassError = $state<string | null>(null);

	const mtuValidation = $derived(validateTunMtu(mtuStr));
	const mtuDirty = $derived(mtuValidation.ok && mtuValidation.value !== mobileApp.tunMtu);
	const bypassBusy = $derived(savingBypass || restoringBypass);
	const normalizedDraftRules = $derived(parseCustomBypassRules(customBypassDraft));
	const bypassDirty = $derived(
		normalizedDraftRules.join('\n').toLowerCase() !==
			mobileApp.tunCustomBypassRules.join('\n').toLowerCase(),
	);

	onMount(() => {
		let active = true;
		void mobileApp.refreshProfileSettings().then(() => {
			if (!active) return;
			if (!mtuTouched) {
				mtuStr = String(mobileApp.tunMtu);
			}
			if (!bypassTouched) {
				customBypassDraft = mobileApp.tunCustomBypassRules.join('\n');
			}
		});
		return () => {
			active = false;
		};
	});

	async function handleSniffChange(checked: boolean) {
		if (savingSniff) return;
		savingSniff = true;
		sniffError = null;
		try {
			const ok = await mobileApp.setTunSniffEnabled(checked);
			if (!ok) {
				sniffError = mobileApp.lastActionError || '保存流量嗅探设置失败';
			}
		} finally {
			savingSniff = false;
		}
	}

	async function handleSniffOverrideChange(checked: boolean) {
		if (savingSniffOverride || savingSniff || !mobileApp.tunSniffEnabled) return;
		savingSniffOverride = true;
		sniffError = null;
		try {
			const ok = await mobileApp.setTunSniffOverrideDestination(checked);
			if (!ok) {
				sniffError = mobileApp.lastActionError || '保存嗅探覆盖设置失败';
			}
		} finally {
			savingSniffOverride = false;
		}
	}

	function sanitizeMtuInput(event: Event) {
		const target = event.currentTarget as HTMLInputElement;
		mtuStr = target.value.replace(/\D/g, '').slice(0, 4);
		mtuTouched = true;
		mtuError = null;
	}

	async function handleSaveMtu() {
		if (savingMtu || !mtuValidation.ok) return;
		savingMtu = true;
		mtuError = null;
		try {
			const ok = await mobileApp.saveTunMtu(mtuStr);
			if (ok) {
				mtuStr = String(mobileApp.tunMtu);
				mtuTouched = false;
			} else {
				mtuError = mobileApp.lastActionError || '保存 TUN MTU 失败';
			}
		} finally {
			savingMtu = false;
		}
	}

	async function handleSaveBypassRules() {
		if (bypassBusy) return;
		savingBypass = true;
		bypassError = null;
		try {
			const ok = await mobileApp.saveTunBypassRules(customBypassDraft);
			if (ok) {
				customBypassDraft = mobileApp.tunCustomBypassRules.join('\n');
				bypassTouched = false;
			} else {
				bypassError = mobileApp.lastActionError || '保存绕过规则失败';
			}
		} finally {
			savingBypass = false;
		}
	}

	async function handleRestoreBypass() {
		if (bypassBusy || !mobileApp.bypassLocallyEdited) return;
		restoringBypass = true;
		bypassError = null;
		try {
			const ok = await mobileApp.restoreTunBypassSettings();
			if (ok) {
				customBypassDraft = mobileApp.tunCustomBypassRules.join('\n');
				bypassTouched = false;
			} else {
				bypassError = mobileApp.lastActionError || '恢复绕过配置失败';
			}
		} finally {
			restoringBypass = false;
		}
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="高级设置" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<p class="shrink-0 px-8 pb-1 text-[12px] leading-[17px] font-normal tracking-normal text-m-muted">
			进阶网络参数，通常保持默认即可。
		</p>

		<!-- 嗅探 (T-17) -->
		<div class="shrink-0 px-8 pt-3 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
			嗅探
		</div>
		<Card variant="mobile" class="m-divider-list m-divider-inset-icon mx-4 flex-none">
			<div class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-orange text-m-tile-fg"
					aria-hidden="true"
				>
					<Radar size={18} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">流量嗅探</div>
					<div class="text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						识别 TLS / HTTP / QUIC 真实域名用于分流
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="流量嗅探"
					disabled={savingSniff}
					checked={mobileApp.tunSniffEnabled}
					onCheckedChange={(v) => void handleSniffChange(v)}
				/>
			</div>

			<div
				class="m-divider-row flex min-h-[60px] items-center gap-3 px-4 py-2.5 {!mobileApp.tunSniffEnabled
					? 'opacity-55'
					: ''}"
			>
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-tile-indigo text-m-tile-fg"
					aria-hidden="true"
				>
					<Replace size={18} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
						嗅探结果覆盖目标地址
					</div>
					<div class="text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
						开启后转发时同步替换为识别到的域名，关闭则仅用于分流
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="嗅探结果覆盖目标地址"
					disabled={savingSniffOverride || savingSniff || !mobileApp.tunSniffEnabled}
					checked={mobileApp.tunSniffOverrideDestination}
					onCheckedChange={(v) => void handleSniffOverrideChange(v)}
				/>
			</div>
		</Card>

		{#if sniffError}
			<p
				role="alert"
				class="mx-4 mt-2.5 rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-red-text"
			>
				{sniffError}
			</p>
		{/if}

		<!-- MTU 与自定义绕过规则 -->
		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-sub">
			MTU 与绕过规则
		</div>
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 flex-none">
			<!-- TUN MTU (1280-9000) -->
			<div class="m-divider-row px-4 py-3">
				<div class="flex items-center justify-between gap-3">
					<label
						for="mobile-tun-mtu-input"
						class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text"
					>
						MTU
					</label>
					<div class="flex items-center gap-2">
						<Input
							id="mobile-tun-mtu-input"
							type="text"
							inputmode="numeric"
							pattern="[0-9]*"
							maxlength={4}
							value={mtuStr}
							oninput={sanitizeMtuInput}
							disabled={savingMtu}
							placeholder="1500"
							aria-label="TUN MTU"
							aria-invalid={!mtuValidation.ok}
							aria-describedby={!mtuValidation.ok || mtuError ? 'mobile-tun-mtu-error' : undefined}
							class="h-10 w-[96px] rounded-[var(--m-r-field)] border-0 bg-m-fill px-3 text-right font-num tnum text-[16px] leading-[22px] font-normal text-m-text shadow-none placeholder:text-m-placeholder focus-visible:ring-2 focus-visible:ring-m-blue/25"
						/>
						<button
							data-slot="surface-button"
							type="button"
							disabled={savingMtu || !mtuValidation.ok || !mtuDirty}
							class="inline-flex min-h-[44px] min-w-[64px] items-center justify-center rounded-[var(--m-r-field)] bg-m-blue-soft px-3 text-[14px] leading-[20px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-70 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleSaveMtu()}
						>
							{savingMtu ? '保存中' : '应用'}
						</button>
					</div>
				</div>
				{#if !mtuValidation.ok}
					<p
						id="mobile-tun-mtu-error"
						class="mt-1.5 font-num tnum text-[12px] leading-[17px] font-medium text-m-red-text"
					>
						{mtuValidation.error}
					</p>
				{:else if mtuError}
					<p
						id="mobile-tun-mtu-error"
						role="alert"
						class="mt-1.5 text-[12px] leading-[17px] font-medium text-m-red-text"
					>
						{mtuError}
					</p>
				{:else}
					<p class="font-num tnum mt-1.5 text-[12px] leading-[17px] font-normal text-m-muted">
						有效范围 1280–9000，默认 1500。
					</p>
				{/if}
			</div>

			<!-- 自定义绕过规则（可折叠） -->
			<button
				data-slot="surface-button"
				type="button"
				aria-expanded={bypassRulesOpen}
				class="m-divider-row flex min-h-[52px] w-full items-center justify-between gap-2 px-4 py-3 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				onclick={() => (bypassRulesOpen = !bypassRulesOpen)}
			>
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
					自定义绕过规则
				</span>
				<span class="flex items-center gap-1 font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
					<span>
						{bypassRulesOpen
							? '收起'
							: mobileApp.tunCustomBypassRules.length > 0
								? `${mobileApp.tunCustomBypassRules.length} 条`
								: '未添加'}
					</span>
					{#if bypassRulesOpen}
						<ChevronUp size={16} strokeWidth={2} class="text-m-dim" aria-hidden="true" />
					{:else}
						<ChevronDown size={16} strokeWidth={2} class="text-m-dim" aria-hidden="true" />
					{/if}
				</span>
			</button>

			{#if bypassRulesOpen}
				<div class="border-t-[0.5px] border-m-line px-4 py-3">
					<label
						for="mobile-tun-custom-bypass"
						class="block text-[13px] leading-[18px] font-normal tracking-normal text-m-sub"
					>
						绕过地址与域名（每行一条）
					</label>
					<Textarea
						id="mobile-tun-custom-bypass"
						rows={4}
						bind:value={customBypassDraft}
						oninput={() => {
							bypassTouched = true;
							bypassError = null;
						}}
						disabled={bypassBusy}
						placeholder="例如：corp.internal&#10;100.64.0.0/10"
						autocomplete="off"
						autocapitalize="off"
						spellcheck={false}
						class="mt-2 min-h-[96px] rounded-[var(--m-r-field)] border-0 bg-m-fill px-3 py-2.5 font-num tnum text-[14px] leading-[20px] text-m-text shadow-none placeholder:text-m-placeholder focus-visible:ring-2 focus-visible:ring-m-blue/25"
					/>
					<p class="mt-2 text-[12px] leading-[17px] font-normal text-m-muted">
						开启「绕过局域网」时会自动保留默认局域网绕过规则；此处仅管理额外自定义条目。
					</p>

					{#if bypassError}
						<p
							role="alert"
							class="mt-2 rounded-xl bg-m-red-soft px-3 py-2 text-[12px] leading-[17px] font-medium text-m-red-text"
						>
							{bypassError}
						</p>
					{/if}

					<div class="mt-3 flex items-center gap-2">
						<button
							data-slot="surface-button"
							type="button"
							disabled={bypassBusy || !mobileApp.bypassLocallyEdited}
							class="flex min-h-[44px] flex-1 items-center justify-center gap-1.5 rounded-[var(--m-r-field)] bg-m-fill px-3 text-[14px] leading-[20px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-70 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleRestoreBypass()}
						>
							<RotateCcw size={16} strokeWidth={2} aria-hidden="true" />
							<span>{restoringBypass ? '恢复中...' : '恢复绕过配置'}</span>
						</button>
						<button
							data-slot="surface-button"
							type="button"
							disabled={bypassBusy || !bypassDirty}
							class="inline-flex min-h-[44px] flex-1 items-center justify-center rounded-[var(--m-r-field)] bg-m-blue-soft px-3 text-[14px] leading-[20px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-70 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleSaveBypassRules()}
						>
							{savingBypass ? '保存中...' : '保存绕过规则'}
						</button>
					</div>
				</div>
			{/if}
		</Card>
	</div>
</div>
