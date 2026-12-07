<script lang="ts">
	import { onMount } from 'svelte';
	import {
		ChevronDown,
		ChevronRight,
		ChevronUp,
		Globe,
		LayoutGrid,
		Network,
		RotateCcw,
		Shield,
		Waypoints,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import { Textarea } from '$lib/components/ui/textarea';
	import {
		mobileApp,
		parseCustomBypassRules,
		validateTunMtu,
	} from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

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

	const vpnSupported = $derived(
		Boolean(mobileApp.vpnSupported ?? mobileApp.platform?.vpnSupported ?? false),
	);

	const captureScope = $derived(
		mobileApp.appBypassMode === 'whitelist'
			? mobileApp.excludedBypassCount > 0
				? `仅代理已选 ${mobileApp.excludedBypassCount} 个应用`
				: '未选择代理应用'
			: mobileApp.excludedBypassCount > 0
				? '全部流量（已排除应用除外）'
				: '全部流量',
	);

	const bypassSummary = $derived(
		mobileApp.appBypassMode === 'whitelist'
			? `仅代理 ${mobileApp.excludedBypassCount} 个应用`
			: `已排除 ${mobileApp.excludedBypassCount} 个应用`,
	);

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
	<MobileSubHeader title="代理设置" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<Card variant="mobile" class="mx-4 flex-none">
			<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#34C759] text-white"
					aria-hidden="true"
				>
					<Waypoints size={16} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">系统代理</div>
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						{mobileApp.systemProxySubtitle}
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="系统代理"
					bind:checked={() => mobileApp.systemProxyEnabled, (v) => void mobileApp.setSystemProxyEnabled(v)}
				/>
			</div>

			<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#007AFF] text-white"
					aria-hidden="true"
				>
					<Shield size={16} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">TUN 模式</div>
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						{mobileApp.tunSubtitle}
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="TUN 模式"
					bind:checked={() => mobileApp.tunEnabled, (v) => void mobileApp.setTunEnabled(v)}
				/>
			</div>

			<div class="flex min-h-[56px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#5856D6] text-white"
					aria-hidden="true"
				>
					<Network size={16} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">绕过局域网</div>
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">局域网设备直连访问</div>
				</div>
				<Switch
					size="ios"
					aria-label="绕过局域网"
					bind:checked={() => mobileApp.tunBypassLan, (v) => void mobileApp.setTunBypassLan(v)}
				/>
			</div>

			<div class="flex min-h-[56px] items-center gap-3 px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#AF52DE] text-white"
					aria-hidden="true"
				>
					<Globe size={16} strokeWidth={1.75} />
				</span>
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">IPv6</div>
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">关闭后仅走 IPv4</div>
				</div>
				<Switch
					size="ios"
					aria-label="IPv6"
					bind:checked={() => mobileApp.ipv6Enabled, (v) => void mobileApp.setIpv6Enabled(v)}
				/>
			</div>
		</Card>

		<!-- MTU 与自定义绕过规则 -->
		<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			MTU 与绕过规则
		</div>
		<Card variant="mobile" class="mx-4 flex-none">
			<!-- TUN MTU (1280-9000) -->
			<div class="border-b-[0.5px] border-m-line px-4 py-3">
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
							class="h-11 w-[96px] rounded-[10px] border-0 bg-m-bg px-3 text-right font-num tnum text-[15px] leading-[20px] font-medium text-m-text shadow-none focus-visible:ring-2 focus-visible:ring-m-blue/25"
						/>
						<button
							data-slot="surface-button"
							type="button"
							disabled={savingMtu || !mtuValidation.ok || !mtuDirty}
							class="inline-flex min-h-[44px] min-w-[64px] items-center justify-center rounded-[10px] bg-m-blue-soft px-3 text-[14px] leading-[20px] font-medium text-m-blue transition-opacity duration-150 active:opacity-70 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleSaveMtu()}
						>
							{savingMtu ? '保存中' : '应用'}
						</button>
					</div>
				</div>
				{#if !mtuValidation.ok}
					<p
						id="mobile-tun-mtu-error"
						class="mt-1.5 font-num tnum text-[12px] leading-[1.45] font-medium text-m-red"
					>
						{mtuValidation.error}
					</p>
				{:else if mtuError}
					<p
						id="mobile-tun-mtu-error"
						role="alert"
						class="mt-1.5 text-[12px] leading-[1.45] font-medium text-m-red"
					>
						{mtuError}
					</p>
				{:else}
					<p class="font-num tnum mt-1.5 text-[12px] leading-[1.45] font-normal text-m-muted">
						有效范围 1280–9000，默认 1500。
					</p>
				{/if}
			</div>

			<!-- 自定义绕过规则（可折叠） -->
			<button
				data-slot="surface-button"
				type="button"
				aria-expanded={bypassRulesOpen}
				class="flex min-h-[52px] w-full items-center justify-between gap-2 px-4 py-3 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				onclick={() => (bypassRulesOpen = !bypassRulesOpen)}
			>
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
					自定义绕过规则
				</span>
				<span class="flex items-center gap-1 font-num tnum text-[14px] leading-[20px] font-normal text-m-muted">
					<span>
						{bypassRulesOpen
							? '收起'
							: mobileApp.tunCustomBypassRules.length > 0
								? `${mobileApp.tunCustomBypassRules.length} 条`
								: '未添加'}
					</span>
					{#if bypassRulesOpen}
						<ChevronUp size={16} strokeWidth={1.75} aria-hidden="true" />
					{:else}
						<ChevronDown size={16} strokeWidth={1.75} aria-hidden="true" />
					{/if}
				</span>
			</button>

			{#if bypassRulesOpen}
				<div class="border-t-[0.5px] border-m-line px-4 py-3">
					<label
						for="mobile-tun-custom-bypass"
						class="block text-[13px] leading-[18px] font-normal tracking-normal text-m-muted"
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
						class="mt-2 min-h-[96px] rounded-[12px] border-0 bg-m-bg px-3 py-2.5 font-num tnum text-[14px] leading-[1.45] text-m-text shadow-none focus-visible:ring-2 focus-visible:ring-m-blue/25"
					/>
					<p class="mt-2 text-[12px] leading-[1.45] font-normal text-m-muted">
						开启「绕过局域网」时会自动保留默认局域网绕过规则；此处仅管理额外自定义条目。
					</p>

					{#if bypassError}
						<p
							role="alert"
							class="mt-2 rounded-xl bg-m-red-soft px-3 py-2 text-[12px] leading-[1.45] font-medium text-m-red"
						>
							{bypassError}
						</p>
					{/if}

					<div class="mt-3 flex items-center gap-2">
						<button
							data-slot="surface-button"
							type="button"
							disabled={bypassBusy || !mobileApp.bypassLocallyEdited}
							class="flex min-h-[44px] flex-1 items-center justify-center gap-1.5 rounded-[10px] bg-m-fill px-3 text-[14px] leading-[20px] font-medium text-m-blue transition-opacity duration-150 active:opacity-70 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleRestoreBypass()}
						>
							<RotateCcw size={15} strokeWidth={1.75} aria-hidden="true" />
							<span>{restoringBypass ? '恢复中...' : '恢复绕过配置'}</span>
						</button>
						<button
							data-slot="surface-button"
							type="button"
							disabled={bypassBusy || !bypassDirty}
							class="inline-flex min-h-[44px] flex-1 items-center justify-center rounded-[10px] bg-m-blue-soft px-3 text-[14px] leading-[20px] font-medium text-m-blue transition-opacity duration-150 active:opacity-70 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleSaveBypassRules()}
						>
							{savingBypass ? '保存中...' : '保存绕过规则'}
						</button>
					</div>
				</div>
			{/if}
		</Card>

		<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			协议栈
		</div>
		<Card variant="mobile" class="mx-4 flex-none">
			<div class="flex min-h-[48px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">接口模式</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-muted">
					{mobileApp.tunEnabled ? 'TUN 模式' : '系统代理'}
				</span>
			</div>
			<div class="flex min-h-[48px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">IPv4</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-muted">已启用</span>
			</div>
			<div class="flex min-h-[48px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">IPv6</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-muted">
					{mobileApp.ipv6Enabled ? '已启用' : '已关闭'}
				</span>
			</div>
			<div class="flex min-h-[48px] items-center justify-between gap-3 px-4 py-3">
				<span class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">接管范围</span>
				<span class="max-w-[62%] text-right text-[15px] leading-[20px] font-normal text-m-muted">
					{captureScope}
				</span>
			</div>
		</Card>

		<div class="shrink-0 px-7 pt-4 pb-1.5 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			应用
		</div>
		<Card variant="mobile" class="mx-4 flex-none">
			<button
				data-slot="surface-button"
				type="button"
				onclick={() => mobileNav.open('app-bypass')}
				class="flex min-h-[56px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
			>
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[8px] bg-[#FF9500] text-white"
					aria-hidden="true"
				>
					<LayoutGrid size={16} strokeWidth={1.75} />
				</span>
				<span class="min-w-0 flex-1">
					<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">分应用代理</span>
					<span class="font-num tnum mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						{bypassSummary}
					</span>
				</span>
				<span class="flex-none font-num tnum text-[15px] leading-[20px] font-normal text-m-muted">
					{mobileApp.excludedBypassCount} 个
				</span>
				<ChevronRight size={16} strokeWidth={1.75} class="flex-none text-m-dim" aria-hidden="true" />
			</button>
		</Card>

		{#if !vpnSupported}
			<div
				class="mx-4 mt-3 flex flex-none items-start gap-2 rounded-[14px] bg-m-note-bg px-4 py-2.5 text-[12px] leading-[1.45] font-normal text-m-note-fg"
			>
				<span
					class="mt-0.5 inline-flex h-[18px] flex-none items-center rounded-[6px] bg-[#FFE8BC] px-1.5 text-[11px] leading-[1.25] font-medium tracking-[0.02em] text-[#8A5A00] m-dark:bg-[#3E2F16] m-dark:text-m-note-fg m-orange:bg-[#F3DFB5] m-orange:text-m-note-fg m-pink:bg-[#F3DFB5] m-pink:text-m-note-fg m-lavender:bg-[#F6E2CF] m-lavender:text-m-note-fg"
				>
					待内核支持
				</span>
				<span>Android 系统代理与 TUN 接管能力尚未接入，当前设置暂不生效。</span>
			</div>
		{/if}
	</div>
</div>
