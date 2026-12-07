<script lang="ts">
	import {
		ArrowDown,
		ArrowRight,
		Check,
		Eye,
		EyeOff,
		FlaskConical,
		Sparkles,
	} from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import * as Select from '$lib/components/ui/select';
	import { Switch } from '$lib/components/ui/switch';
	import { Textarea } from '$lib/components/ui/textarea';
	import * as SegmentedControl from '$lib/components/AppSegmentedControl';
	import { cleanNodeDisplayName } from '$lib/features/mobile-v2/helpers';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import {
		STATIC_EXIT_PROTOCOLS,
		STATIC_EXIT_SAMPLES,
		buildStaticExitChainPreview,
		formatStaticExitProtocolLabel,
		staticExitDraftStore,
		validateStaticExitDraft,
		type StaticExitDraft,
		type StaticExitMode,
		type StaticExitProtocol,
		type StaticExitRelayStrategy,
		type StaticExitSamplePreset,
		type StaticExitScope,
	} from '$lib/features/mobile-v2/static-exit-draft.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const INLINE_INPUT_CLASS =
		'h-9 rounded-[10px] border border-transparent bg-m-fill/75 px-3 font-num tnum text-[15px] leading-[22px] font-normal text-m-text shadow-none caret-m-blue placeholder:text-m-muted/70 transition-colors focus-visible:border-m-blue/40 focus-visible:bg-m-card focus-visible:shadow-none focus-visible:ring-0 aria-[invalid=true]:border-m-red/50 aria-[invalid=true]:text-m-red m-dark:bg-m-fill m-orange:bg-m-fill/70 m-pink:bg-m-fill/70 m-lavender:bg-m-fill/70';
	const SELECT_TRIGGER_CLASS =
		'flex h-11 w-auto min-w-0 max-w-[64%] items-center justify-end gap-1.5 rounded-[10px] border-0 bg-transparent px-1 text-right text-[15px] leading-[22px] font-medium text-m-blue shadow-none focus-visible:ring-0 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue [&_svg]:text-m-dim';
	const SELECT_CONTENT_CLASS =
		'rounded-[14px] border border-m-line bg-m-card p-1 text-m-text shadow-lg';
	const SELECT_ITEM_CLASS =
		'min-h-[44px] rounded-[10px] py-2 pr-9 pl-3 text-[14px] leading-[20px] text-m-text data-highlighted:bg-m-fill data-highlighted:text-m-text';

	const RELAY_STRATEGY_OPTIONS: ReadonlyArray<{
		value: StaticExitRelayStrategy;
		label: string;
		subtitle: string;
	}> = [
		{
			value: 'follow-current',
			label: '跟随当前已选节点',
			subtitle: '复用首页当前连接的代理节点作为前置中转',
		},
		{
			value: 'auto-fastest',
			label: '自动选择最快节点',
			subtitle: '自动挑延迟最低的可用节点转发至静态家宽',
		},
		{
			value: 'specific-group',
			label: '指定中转分组',
			subtitle: '从订阅分组中指定一条稳定线路做前置中转',
		},
	];

	const SCOPE_OPTIONS: ReadonlyArray<{
		value: StaticExitScope;
		label: string;
		subtitle: string;
	}> = [
		{
			value: 'ai-only',
			label: '仅 AI 服务',
			subtitle: 'OpenAI / Claude / Gemini / Antigravity 等，适合家宽固定 IP 场景',
		},
		{
			value: 'ai-and-custom',
			label: 'AI + 流媒体 / 自定义域名',
			subtitle: '在 AI 服务外补充流媒体或自定义域名列表',
		},
		{
			value: 'all-proxy',
			label: '全部代理流量',
			subtitle: '所有走代理的请求统一经由该静态出口落地',
		},
	];

	const initial = staticExitDraftStore.draft;
	let enabled = $state(initial.enabled);
	let mode = $state<StaticExitMode>(initial.mode);
	let protocol = $state<StaticExitProtocol>(initial.protocol);
	let name = $state(initial.name);
	let host = $state(initial.host);
	let port = $state(initial.port);
	let username = $state(initial.username);
	let password = $state(initial.password);
	let relayStrategy = $state<StaticExitRelayStrategy>(initial.relayStrategy);
	let relayGroup = $state(initial.relayGroup);
	let scope = $state<StaticExitScope>(initial.scope);
	let customDomains = $state(initial.customDomains);
	let showPassword = $state(false);
	let formError = $state<string | null>(null);

	const availableGroups = $derived(mobileApp.groups.map((g) => g.name));
	const currentNodeLabel = $derived(
		mobileApp.currentNode ? cleanNodeDisplayName(mobileApp.currentNode.tag) : null,
	);

	const currentDraft = $derived<StaticExitDraft>({
		enabled,
		mode,
		protocol,
		name,
		host,
		port,
		username,
		password,
		relayStrategy,
		relayGroup,
		scope,
		customDomains,
	});

	const validation = $derived(validateStaticExitDraft(currentDraft));
	const chainHops = $derived(buildStaticExitChainPreview(currentDraft, currentNodeLabel));
	const selectedProtocolLabel = $derived(formatStaticExitProtocolLabel(protocol));

	function applySample(sample: StaticExitSamplePreset) {
		protocol = sample.patch.protocol;
		name = sample.patch.name;
		host = sample.patch.host;
		port = sample.patch.port;
		username = sample.patch.username;
		password = sample.patch.password;
		enabled = true;
		formError = null;
	}

	function handleSaveDraft(event?: Event) {
		event?.preventDefault();
		if (!validation.ok) {
			formError = validation.error;
			return;
		}
		formError = null;
		const saved = staticExitDraftStore.save(currentDraft);
		if (saved) {
			mobileApp.showToast('草稿已保存（不含密码）');
		} else {
			mobileApp.showToast('本地存储不可用，当前仅本次会话保留');
		}
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="静态出口代理" />

	<form
		class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
		onsubmit={handleSaveDraft}
	>
		<!-- Honest prototype indicator -->
		<div class="mx-4 mt-1 mb-3 flex items-center gap-2 rounded-[14px] bg-m-note-bg px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-note-fg">
			<FlaskConical size={15} strokeWidth={1.9} class="flex-none" aria-hidden="true" />
			<span>界面原型 · 方案确认后接入内核生效</span>
		</div>

		<!-- Card 1: Mode & Live Chain Visualization -->
		<div class="shrink-0 px-7 pt-1 pb-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
			模式与链路示意
		</div>
		<Card variant="mobile" class="mx-4 mb-0">
			<div class="flex min-h-[56px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal text-m-text">启用静态出口代理</div>
					<div class="mt-0.5 text-[13px] leading-[18px] text-m-muted">
						开启后按所选链路与范围预览配置草稿
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="启用静态出口代理"
					bind:checked={enabled}
				/>
			</div>

			<div class="border-b-[0.5px] border-m-line px-4 py-3">
				<SegmentedControl.Root
					variant="mobile"
					value={mode}
					onValueChange={(v) => {
						if (v === 'chained' || v === 'direct') {
							mode = v;
						}
					}}
					aria-label="静态出口连接模式"
				>
					<SegmentedControl.Item size="mobile" value="chained">链式出口</SegmentedControl.Item>
					<SegmentedControl.Item size="mobile" value="direct">直连出口</SegmentedControl.Item>
				</SegmentedControl.Root>
				<p class="mt-2 text-[12px] leading-[17px] text-m-muted">
					{mode === 'chained'
						? '链式出口：中转节点 → 静态家宽，适合改善跨境连通性与稳定性。'
						: '直连出口：本机直连 → 静态家宽，少一跳中转，适合直连可达的静态住宅节点。'}
				</p>
			</div>

			<!-- 3-hop / 2-hop chain visualization directly on white card (no nested card, no dangling arrow) -->
			<div class="px-4 py-3.5">
				<div class="mb-2.5 text-[12px] leading-[16px] font-medium text-m-muted">
					链路预览（{chainHops.length} 跳）
				</div>
				{#if chainHops.length <= 2}
					<div class="flex flex-nowrap items-center gap-2">
						{#each chainHops as hop, idx (idx)}
							<span
								class="{idx === 0 ? 'flex-none' : 'min-w-0 truncate'} rounded-[10px] px-3 py-1.5 text-[13px] leading-[18px] font-medium {idx === chainHops.length - 1
									? 'bg-m-blue-soft text-m-blue'
									: 'bg-m-fill text-m-text'}"
							>
								{hop}
							</span>
							{#if idx < chainHops.length - 1}
								<ArrowRight size={14} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
							{/if}
						{/each}
					</div>
				{:else}
					<div class="flex flex-col items-start gap-1.5">
						{#each chainHops as hop, idx (idx)}
							<span
								class="max-w-full truncate rounded-[10px] px-3 py-1.5 text-[13px] leading-[18px] font-medium {idx === chainHops.length - 1
									? 'bg-m-blue-soft text-m-blue'
									: 'bg-m-fill text-m-text'}"
							>
								{hop}
							</span>
							{#if idx < chainHops.length - 1}
								<ArrowDown size={13} strokeWidth={2} class="ml-3 flex-none text-m-dim" aria-hidden="true" />
							{/if}
						{/each}
					</div>
				{/if}
			</div>
		</Card>

		<!-- Card 2: Static Landing Node -->
		<div class="shrink-0 px-7 pt-5 pb-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
			静态落地节点
		</div>
		<Card variant="mobile" class="mx-4 mb-0">
			<!-- Quick-fill RFC 5737 sample buttons -->
			<div class="flex flex-wrap gap-2 border-b-[0.5px] border-m-line px-4 py-3">
				{#each STATIC_EXIT_SAMPLES as sample (sample.id)}
					<button
						data-slot="surface-button"
						type="button"
						class="inline-flex min-h-[44px] flex-1 items-center justify-center gap-1.5 rounded-[11px] bg-m-blue-soft px-3 py-2 text-[12px] leading-[16px] font-semibold text-m-blue transition-opacity duration-150 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => applySample(sample)}
					>
						<Sparkles size={14} strokeWidth={1.9} class="flex-none" aria-hidden="true" />
						<span class="truncate">{sample.buttonLabel}</span>
					</button>
				{/each}
			</div>

			<!-- Protocol selector -->
			<div class="flex min-h-[52px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4">
				<span class="flex-none text-[15px] leading-[22px] text-m-text">协议</span>
				<Select.Root
					type="single"
					value={protocol}
					onValueChange={(v) => {
						if (v === 'socks5' || v === 'http' || v === 'shadowsocks' || v === 'trojan') {
							protocol = v;
						}
					}}
				>
					<Select.Trigger aria-label="静态落地节点协议" class={SELECT_TRIGGER_CLASS}>
						<span class="truncate">{selectedProtocolLabel}</span>
					</Select.Trigger>
					<Select.Content class={SELECT_CONTENT_CLASS}>
						{#each STATIC_EXIT_PROTOCOLS as option (option.value)}
							<Select.Item value={option.value} label={option.label} class={SELECT_ITEM_CLASS} />
						{/each}
					</Select.Content>
				</Select.Root>
			</div>

			<!-- Remark name -->
			<label class="flex min-h-[52px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-1.5">
				<span class="w-20 flex-none text-[15px] leading-[22px] text-m-text">备注名称</span>
				<Input
					id="static-exit-name"
					type="text"
					bind:value={name}
					placeholder="如 🇺🇸 美国住宅 SOCKS5"
					autocomplete="off"
					class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
				/>
			</label>

			<!-- Server host -->
			<label class="flex min-h-[52px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-1.5">
				<span class="w-20 flex-none text-[15px] leading-[22px] text-m-text">服务器地址</span>
				<Input
					id="static-exit-host"
					type="text"
					bind:value={host}
					placeholder="198.51.100.24"
					autocomplete="off"
					autocapitalize="off"
					spellcheck={false}
					class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
				/>
			</label>

			<!-- Port -->
			<label class="flex min-h-[52px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-1.5">
				<span class="w-20 flex-none text-[15px] leading-[22px] text-m-text">端口</span>
				<Input
					id="static-exit-port"
					type="text"
					inputmode="numeric"
					bind:value={port}
					oninput={() => {
						formError = null;
					}}
					placeholder="1080"
					autocomplete="off"
					aria-invalid={!validation.ok}
					class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
				/>
			</label>

			<!-- Username -->
			<label class="flex min-h-[52px] items-center gap-3 border-b-[0.5px] border-m-line px-4 py-1.5">
				<span class="w-20 flex-none text-[15px] leading-[22px] text-m-text">用户名</span>
				<Input
					id="static-exit-username"
					type="text"
					bind:value={username}
					placeholder="可选"
					autocomplete="off"
					autocapitalize="off"
					spellcheck={false}
					class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
				/>
			</label>

			<!-- Password with show/hide toggle -->
			<div class="px-4 py-1.5">
				<div class="flex min-h-[48px] items-center gap-2">
					<label for="static-exit-password" class="w-20 flex-none text-[15px] leading-[22px] text-m-text">
						密码
					</label>
					<Input
						id="static-exit-password"
						type={showPassword ? 'text' : 'password'}
						bind:value={password}
						placeholder="可选"
						autocomplete="new-password"
						autocapitalize="off"
						spellcheck={false}
						class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
					/>
					<button
						data-slot="surface-button"
						type="button"
						aria-label={showPassword ? '隐藏密码' : '显示密码'}
						class="grid size-11 -mr-2 flex-none place-items-center rounded-xl text-m-muted transition-opacity duration-150 active:opacity-65 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						onclick={() => (showPassword = !showPassword)}
					>
						{#if showPassword}
							<EyeOff size={17} strokeWidth={1.85} aria-hidden="true" />
						{:else}
							<Eye size={17} strokeWidth={1.85} aria-hidden="true" />
						{/if}
					</button>
				</div>
				<p class="pb-1.5 text-[12px] leading-[17px] text-m-muted">
					密码仅本次会话保留，不会写入本地草稿
				</p>
			</div>
		</Card>
		<p class="shrink-0 px-7 pt-1.5 text-[12px] leading-[17px] text-m-muted">
			示例按钮仅填入 RFC 5737 文档保留网段（198.51.100.x / 203.0.113.x），不含任何真实代理地址。
		</p>

		<!-- Card 3: Pre-relay Node (only when chained mode) -->
		{#if mode === 'chained'}
			<div class="shrink-0 px-7 pt-5 pb-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
				前置中转节点
			</div>
			<Card variant="mobile" class="mx-4 mb-0">
				{#each RELAY_STRATEGY_OPTIONS as option (option.value)}
					{@const selected = relayStrategy === option.value}
					<button
						data-slot="surface-button"
						type="button"
						aria-pressed={selected}
						class="flex min-h-[56px] w-full items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						onclick={() => {
							relayStrategy = option.value;
							if (option.value === 'specific-group' && !relayGroup && availableGroups.length > 0) {
								relayGroup = availableGroups[0];
							}
						}}
					>
						<span class="min-w-0 flex-1">
							<span class="block text-[15px] leading-[21px] {selected ? 'font-semibold text-m-blue' : 'font-normal text-m-text'}">
								{option.label}
							</span>
							<span class="mt-0.5 block text-[12px] leading-[17px] text-m-muted">
								{option.subtitle}
							</span>
						</span>
						{#if selected}
							<Check size={17} strokeWidth={2.1} class="flex-none text-m-blue" aria-hidden="true" />
						{/if}
					</button>
				{/each}

				{#if relayStrategy === 'specific-group'}
					<div class="border-t-[0.5px] border-m-line bg-m-fill/40 px-4 py-3">
						{#if availableGroups.length > 0}
							<div class="flex items-center justify-between gap-3">
								<span class="flex-none text-[14px] font-medium text-m-text">中转分组</span>
								<Select.Root
									type="single"
									value={relayGroup || availableGroups[0]}
									onValueChange={(v) => {
										if (v) relayGroup = v;
									}}
								>
									<Select.Trigger aria-label="选择前置中转分组" class={SELECT_TRIGGER_CLASS}>
										<span class="truncate">{relayGroup || availableGroups[0]}</span>
									</Select.Trigger>
									<Select.Content class={SELECT_CONTENT_CLASS}>
										{#each availableGroups as groupName (groupName)}
											<Select.Item value={groupName} label={groupName} class={SELECT_ITEM_CLASS} />
										{/each}
									</Select.Content>
								</Select.Root>
							</div>
						{:else}
							<p class="text-[12px] leading-[18px] text-m-muted">
								当前暂无可用代理分组，导入订阅后可在此选择中转分组。
							</p>
						{/if}
					</div>
				{/if}
			</Card>
		{/if}

		<!-- Card 4: Effective Scope (AI scenarios highlighted) -->
		<div class="shrink-0 px-7 pt-5 pb-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
			生效范围
		</div>
		<Card variant="mobile" class="mx-4 mb-0">
			{#each SCOPE_OPTIONS as option (option.value)}
				{@const selected = scope === option.value}
				<button
					data-slot="surface-button"
					type="button"
					aria-pressed={selected}
					class="flex min-h-[56px] w-full items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left transition-colors duration-150 last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => {
						scope = option.value;
					}}
				>
					<span class="min-w-0 flex-1">
						<span class="flex items-center gap-1.5">
							<span class="text-[15px] leading-[21px] {selected ? 'font-semibold text-m-blue' : 'font-normal text-m-text'}">
								{option.label}
							</span>
							{#if option.value === 'ai-only'}
								<span class="rounded-full bg-m-blue-soft px-2 py-0.5 text-[10px] leading-[14px] font-medium text-m-blue">
									推荐
								</span>
							{/if}
						</span>
						<span class="mt-0.5 block text-[12px] leading-[17px] text-m-muted">
							{option.subtitle}
						</span>
					</span>
					{#if selected}
						<Check size={17} strokeWidth={2.1} class="flex-none text-m-blue" aria-hidden="true" />
					{/if}
				</button>
			{/each}

			{#if scope === 'ai-and-custom'}
				<div class="border-t-[0.5px] border-m-line px-4 py-3 transition-colors focus-within:bg-m-fill/60">
					<label for="static-exit-custom-domains" class="block text-[12px] leading-[17px] font-medium text-m-muted">
						自定义补充域名（每行一个，仅原型预览）
					</label>
					<Textarea
						id="static-exit-custom-domains"
						rows={2}
						bind:value={customDomains}
						placeholder="例如：example.org"
						autocomplete="off"
						autocapitalize="off"
						spellcheck={false}
						class="mt-1.5 min-h-[64px] rounded-[10px] border border-transparent bg-m-fill/75 px-3 py-2 font-num tnum text-[13px] leading-[20px] text-m-text shadow-none caret-m-blue placeholder:text-m-muted/70 transition-colors focus-visible:border-m-blue/40 focus-visible:bg-m-card focus-visible:shadow-none focus-visible:ring-0 m-dark:bg-m-fill m-orange:bg-m-fill/70 m-pink:bg-m-fill/70 m-lavender:bg-m-fill/70"
					/>
				</div>
			{/if}
		</Card>

		{#if formError || !validation.ok}
			<p
				role="alert"
				class="mx-4 mt-3 rounded-[12px] bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[18px] font-medium text-m-red"
			>
				{formError || (!validation.ok ? validation.error : '')}
			</p>
		{/if}

		<div class="mx-4 mt-5">
			<button
				data-slot="surface-button"
				type="submit"
				disabled={!validation.ok}
				class="flex min-h-[50px] w-full items-center justify-center rounded-[14px] bg-m-accent-solid text-[16px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				保存原型草稿
			</button>
		</div>
	</form>
</div>
