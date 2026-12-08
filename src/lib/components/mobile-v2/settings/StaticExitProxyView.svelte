<script lang="ts">
	import { Check, Eye, EyeOff, Plus } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import * as Select from '$lib/components/ui/select';
	import { Switch } from '$lib/components/ui/switch';
	import { Textarea } from '$lib/components/ui/textarea';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import {
		STATIC_EXIT_MODES,
		STATIC_EXIT_PROTOCOLS,
		STATIC_EXIT_RELAY_STRATEGIES,
		STATIC_EXIT_SCOPES,
		buildStaticExitTopology,
		createNextStaticExitProxyEntry,
		formatStaticExitModeLabel,
		formatStaticExitProtocolLabel,
		formatStaticExitProxyBadge,
		formatStaticExitProxyName,
		formatStaticExitRelayLabel,
		formatStaticExitScopeLabel,
		getDefaultPortForProtocol,
		isKnownDefaultProtocolPort,
		isStaticExitMode,
		isStaticExitProtocol,
		isStaticExitRelayStrategy,
		isStaticExitScope,
		staticExitDraftStore,
		validateStaticExitDraft,
		type StaticExitDraft,
		type StaticExitMode,
		type StaticExitProtocol,
		type StaticExitProxyEntry,
		type StaticExitRelayStrategy,
		type StaticExitScope,
		type StaticExitTopologyNode,
	} from '$lib/features/mobile-v2/static-exit-draft.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const INLINE_INPUT_CLASS =
		'h-10 rounded-[var(--m-r-field)] border border-transparent bg-m-fill px-3 font-num tnum text-[16px] leading-[22px] font-normal text-m-text shadow-none caret-m-blue placeholder:text-m-placeholder transition-colors focus-visible:border-m-blue/40 focus-visible:bg-m-card focus-visible:shadow-none focus-visible:ring-0 aria-[invalid=true]:border-m-red/50 aria-[invalid=true]:text-m-red-text';
	const SELECT_TRIGGER_CLASS =
		'flex h-11 w-auto min-w-0 max-w-[66%] items-center justify-end gap-1.5 rounded-[var(--m-r-field)] border-0 bg-transparent px-1 text-right text-[15px] leading-[20px] font-medium text-m-blue-text shadow-none focus-visible:ring-0 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue [&_svg]:size-4 [&_svg]:stroke-[2] [&_svg]:text-m-blue-text';
	const SELECT_CONTENT_CLASS =
		'rounded-[16px] border border-m-line bg-m-card p-1 text-m-text shadow-lg';
	const SELECT_ITEM_CLASS =
		'min-h-[44px] rounded-[10px] py-2 pr-9 pl-3 text-[15px] leading-[20px] text-m-text data-highlighted:bg-m-fill data-highlighted:text-m-text [&_svg]:text-m-blue-text';
	const PROTOCOL_SELECT_CONTENT_CLASS = `${SELECT_CONTENT_CLASS} max-h-[min(calc(100dvh-1rem),var(--bits-floating-available-height,calc(100dvh-1rem)))]`;
	const PROTOCOL_SELECT_VIEWPORT_CLASS = 'max-h-[none] scroll-my-0 overscroll-contain touch-pan-y';
	const PROTOCOL_SELECT_ITEM_CLASS = `${SELECT_ITEM_CLASS} whitespace-nowrap`;

	const initial = staticExitDraftStore.draft;
	let enabled = $state(initial.enabled);
	let mode = $state<StaticExitMode>(initial.mode);
	let proxies = $state<StaticExitProxyEntry[]>(initial.proxies.map((entry) => ({ ...entry })));
	let selectedProxyId = $state(initial.selectedProxyId);
	let relayStrategy = $state<StaticExitRelayStrategy>(initial.relayStrategy);
	let relayGroup = $state(initial.relayGroup);
	let scope = $state<StaticExitScope>(initial.scope);
	let customDomains = $state(initial.customDomains);
	let showPassword = $state(false);
	let formError = $state<string | null>(null);

	const availableGroups = $derived(mobileApp.groups.map((g) => g.name));

	const activeProxyIndex = $derived.by(() => {
		const idx = proxies.findIndex((item) => item.id === selectedProxyId);
		return idx >= 0 ? idx : 0;
	});
	const activeProxy = $derived(proxies[activeProxyIndex]);
	const activeProxyDisplayName = $derived(
		formatStaticExitProxyName(activeProxy, activeProxyIndex),
	);

	const currentDraft = $derived<StaticExitDraft>({
		enabled,
		mode,
		proxies,
		selectedProxyId: activeProxy.id,
		relayStrategy,
		relayGroup,
		scope,
		customDomains,
	});

	const validation = $derived(validateStaticExitDraft(currentDraft));
	const activeProxyHasPortError = $derived(
		!validation.ok && validation.invalidProxyId === activeProxy.id,
	);

	const selectedModeOption = $derived(
		STATIC_EXIT_MODES.find((item) => item.value === mode) ?? STATIC_EXIT_MODES[2],
	);
	const selectedProtocolLabel = $derived(formatStaticExitProtocolLabel(activeProxy.protocol));
	const selectedRelayOption = $derived(
		STATIC_EXIT_RELAY_STRATEGIES.find((item) => item.value === relayStrategy) ??
			STATIC_EXIT_RELAY_STRATEGIES[0],
	);
	const selectedScopeOption = $derived(
		STATIC_EXIT_SCOPES.find((item) => item.value === scope) ?? STATIC_EXIT_SCOPES[0],
	);

	const topology = $derived(buildStaticExitTopology(currentDraft));

	interface PositionedTopologyNode extends StaticExitTopologyNode {
		x: number;
		y: number;
		w: number;
		h: number;
		cx: number;
		cy: number;
		displayLabel: string;
	}

	function clampTopologyLabel(raw: string, maxUnits = 11.2): string {
		let used = 0;
		let out = '';
		for (const ch of raw) {
			const unit = ch.charCodeAt(0) <= 0x7f ? 1 : 1.75;
			if (used + unit > maxUnits) {
				return `${out.trimEnd()}…`;
			}
			used += unit;
			out += ch;
		}
		return out;
	}

	const topologyLayout = $derived.by(() => {
		const pillW = 96;
		const pillH = 34;
		const topPad = 18;
		const rowStep = 48;
		const maxRows = Math.max(
			topology.scopeNodes.length,
			topology.middleNodes.length,
			topology.proxyNodes.length,
			3,
		);
		const contentH = (maxRows - 1) * rowStep + pillH;
		const height = topPad + contentH + 10;

		const placeColumn = (nodes: StaticExitTopologyNode[], x: number): PositionedTopologyNode[] => {
			const count = nodes.length;
			if (count === 0) return [];
			if (count === 1) {
				const y = topPad + (contentH - pillH) / 2;
				return [
					{
						...nodes[0],
						x,
						y,
						w: pillW,
						h: pillH,
						cx: x + pillW / 2,
						cy: y + pillH / 2,
						displayLabel: clampTopologyLabel(nodes[0].label),
					},
				];
			}
			const span = Math.min(contentH - pillH, (count - 1) * (rowStep + 14));
			const startY = topPad + (contentH - pillH - span) / 2;
			const step = span / (count - 1);
			return nodes.map((node, idx) => {
				const y = startY + idx * step;
				return {
					...node,
					x,
					y,
					w: pillW,
					h: pillH,
					cx: x + pillW / 2,
					cy: y + pillH / 2,
					displayLabel: clampTopologyLabel(node.label),
				};
			});
		};

		const leftNodes = placeColumn(topology.scopeNodes, 4);
		const middleNodes = placeColumn(topology.middleNodes, 122);
		const rightNodes = placeColumn(topology.proxyNodes, 240);
		const allNodes = [...leftNodes, ...middleNodes, ...rightNodes];
		const nodeMap = new Map(allNodes.map((n) => [n.id, n]));

		const curves = topology.edges
			.map((edge) => {
				const from = nodeMap.get(edge.fromId);
				const to = nodeMap.get(edge.toId);
				if (!from || !to) return null;
				const x1 = from.x + from.w;
				const y1 = from.cy;
				const x2 = to.x;
				const y2 = to.cy;
				const mx = (x1 + x2) / 2;
				return {
					id: edge.id,
					active: edge.active,
					d: `M ${x1} ${y1} C ${mx} ${y1} ${mx} ${y2} ${x2} ${y2}`,
				};
			})
			.filter((item): item is { id: string; active: boolean; d: string } => item !== null);

		return {
			width: 340,
			height,
			leftNodes,
			middleNodes,
			rightNodes,
			curves,
		};
	});

	function updateActiveProxy(patch: Partial<StaticExitProxyEntry>) {
		const targetId = activeProxy.id;
		proxies = proxies.map((item) => (item.id === targetId ? { ...item, ...patch } : item));
		formError = null;
	}

	function handleSelectProxy(id: string) {
		if (id === selectedProxyId) return;
		selectedProxyId = id;
		showPassword = false;
		formError = null;
	}

	function handleAddProxy() {
		const next = createNextStaticExitProxyEntry(proxies);
		proxies = [...proxies, next];
		selectedProxyId = next.id;
		showPassword = false;
		formError = null;
	}

	function handleRemoveActiveProxy() {
		if (proxies.length <= 1) return;
		const removeIdx = activeProxyIndex;
		const nextList = proxies.filter((item) => item.id !== activeProxy.id);
		proxies = nextList;
		const fallbackIdx = Math.min(removeIdx, nextList.length - 1);
		selectedProxyId = nextList[fallbackIdx].id;
		showPassword = false;
		formError = null;
	}

	function handleProtocolChange(value: string) {
		if (!isStaticExitProtocol(value)) return;
		const nextProtocol: StaticExitProtocol = value;
		const nextPatch: Partial<StaticExitProxyEntry> = { protocol: nextProtocol };
		if (isKnownDefaultProtocolPort(activeProxy.port)) {
			nextPatch.port = getDefaultPortForProtocol(nextProtocol);
		}
		updateActiveProxy(nextPatch);
	}

	function handleSaveDraft(event?: Event) {
		event?.preventDefault();
		if (!validation.ok) {
			if (validation.invalidProxyId) {
				selectedProxyId = validation.invalidProxyId;
				showPassword = false;
			}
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
	{#snippet saveBtn()}
		<button
			data-slot="surface-button"
			type="button"
			disabled={!validation.ok}
			class="inline-flex min-h-[44px] min-w-[44px] items-center justify-center rounded-[8px] px-2 text-[16px] leading-[22px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-60 disabled:cursor-not-allowed disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			onclick={() => handleSaveDraft()}
		>
			保存
		</button>
	{/snippet}

	<MobileSubHeader title="静态出口代理" right={saveBtn} />

	<form
		class="flex min-h-0 flex-1 flex-col overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]"
		onsubmit={handleSaveDraft}
	>
		<!-- Prototype notice banner -->
		<div class="mx-4 mb-3 rounded-[var(--m-r-inner)] bg-m-note-bg px-4 py-2.5 text-[12px] leading-[17px] font-normal text-m-note-fg">
			界面原型 · 方案确认后接入内核生效
		</div>

		<!-- Card 1: Mode -->
		<div class="shrink-0 px-8 pt-2 pb-2 text-[13px] leading-[18px] font-normal text-m-sub">
			模式
		</div>
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-0">
			<div class="m-divider-row flex min-h-[60px] items-center justify-between gap-3 px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal text-m-text">启用静态出口代理</div>
					<div class="text-[13px] leading-[18px] text-m-sub">
						开启后按所选模式和代理生效
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="启用静态出口代理"
					bind:checked={enabled}
				/>
			</div>

			<div class="m-divider-row px-4 pt-1.5 pb-3">
				<div class="flex min-h-[44px] items-center justify-between gap-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">出口模式</span>
					<Select.Root
						type="single"
						value={mode}
						onValueChange={(v) => {
							if (isStaticExitMode(v)) {
								mode = v;
							}
						}}
					>
						<Select.Trigger aria-label="出口模式" class={SELECT_TRIGGER_CLASS}>
							<span class="truncate">{formatStaticExitModeLabel(mode)}</span>
						</Select.Trigger>
						<Select.Content align="end" class={SELECT_CONTENT_CLASS}>
							{#each STATIC_EXIT_MODES as option (option.value)}
								<Select.Item value={option.value} label={option.label} class={SELECT_ITEM_CLASS}>
									{#snippet children({ selected })}
										<span class={selected ? 'font-medium text-m-blue-text' : 'text-m-text'}>
											{option.label}
										</span>
									{/snippet}
								</Select.Item>
							{/each}
						</Select.Content>
					</Select.Root>
				</div>
				<p class="mt-0.5 text-[12px] leading-[17px] text-m-muted">
					{selectedModeOption.description}
				</p>
			</div>
		</Card>

		<!-- Card 2: Multi-entry static proxies list -->
		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal text-m-sub">
			静态代理
		</div>
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-0">
			{#each proxies as entry, idx (entry.id)}
				{@const badge = formatStaticExitProxyBadge(idx)}
				{@const displayName = formatStaticExitProxyName(entry, idx)}
				{@const protoLabel = formatStaticExitProtocolLabel(entry.protocol)}
				{@const selected = entry.id === activeProxy.id}
				<button
					data-slot="surface-button"
					type="button"
					aria-pressed={selected}
					class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => handleSelectProxy(entry.id)}
				>
					<span
						class="grid size-[34px] flex-none place-items-center rounded-[10px] bg-m-blue-soft text-[14px] leading-[18px] font-semibold text-m-blue-text"
						aria-hidden="true"
					>
						{badge}
					</span>
					<span class="min-w-0 flex-1">
						<span class="block truncate text-[16px] leading-[22px] font-normal text-m-text">
							{displayName}
						</span>
						<span class="block truncate text-[13px] leading-[18px] text-m-sub">
							{protoLabel}
						</span>
					</span>
					{#if selected}
						<Check size={18} strokeWidth={2} class="flex-none text-m-blue-text" aria-hidden="true" />
					{/if}
				</button>
			{/each}

			<button
				data-slot="surface-button"
				type="button"
				class="m-divider-row flex min-h-[50px] w-full items-center gap-1.5 px-4 text-left text-[15px] leading-[20px] font-medium text-m-blue-text transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				onclick={handleAddProxy}
			>
				<Plus size={16} strokeWidth={2} class="flex-none" aria-hidden="true" />
				<span>添加代理</span>
			</button>
		</Card>

		<!-- Card 3: Selected proxy editor -->
		<div class="flex shrink-0 items-end justify-between gap-2 px-8 pt-7 pb-2">
			<span class="min-w-0 truncate text-[13px] leading-[18px] font-normal text-m-sub">
				{activeProxyDisplayName}
			</span>
			{#if proxies.length > 1}
				<button
					data-slot="surface-button"
					type="button"
					aria-label={`删除 ${activeProxyDisplayName}`}
					class="-mt-6 -mr-2 inline-flex min-h-[44px] flex-none items-end px-2 text-[13px] leading-[18px] font-normal text-m-red-text transition-opacity duration-150 active:opacity-65 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={handleRemoveActiveProxy}
				>
					删除
				</button>
			{/if}
		</div>
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-0">
			<!-- Protocol dropdown (10 protocols including SSH) -->
			<div class="m-divider-row flex min-h-[52px] items-center justify-between gap-3 px-4">
				<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">协议</span>
				<Select.Root
					type="single"
					value={activeProxy.protocol}
					onValueChange={handleProtocolChange}
				>
					<Select.Trigger aria-label="静态代理协议" class={SELECT_TRIGGER_CLASS}>
						<span class="truncate">{selectedProtocolLabel}</span>
					</Select.Trigger>
					<Select.Content
						side="top"
						align="end"
						sideOffset={4}
						collisionPadding={8}
						showScrollButtons={false}
						class={PROTOCOL_SELECT_CONTENT_CLASS}
						viewportClass={PROTOCOL_SELECT_VIEWPORT_CLASS}
					>
						{#each STATIC_EXIT_PROTOCOLS as option (option.value)}
							<Select.Item
								value={option.value}
								label={option.label}
								class={PROTOCOL_SELECT_ITEM_CLASS}
							>
								{#snippet children({ selected })}
									<span class={selected ? 'font-medium text-m-blue-text' : 'text-m-text'}>
										{option.label}
									</span>
								{/snippet}
							</Select.Item>
						{/each}
					</Select.Content>
				</Select.Root>
			</div>

			<!-- Remark name -->
			<label class="m-divider-row flex min-h-[52px] items-center gap-3 px-4 py-1.5">
				<span class="w-20 flex-none text-[16px] leading-[22px] font-normal text-m-text">备注名称</span>
				<Input
					id="static-exit-name"
					type="text"
					bind:value={
						() => activeProxy.name,
						(v) => updateActiveProxy({ name: String(v ?? '') })
					}
					placeholder="填写名称"
					autocomplete="off"
					class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
				/>
			</label>

			<!-- Server address (only shown in edit form) -->
			<label class="m-divider-row flex min-h-[52px] items-center gap-3 px-4 py-1.5">
				<span class="w-20 flex-none text-[16px] leading-[22px] font-normal text-m-text">服务器地址</span>
				<Input
					id="static-exit-host"
					type="text"
					bind:value={
						() => activeProxy.host,
						(v) => updateActiveProxy({ host: String(v ?? '') })
					}
					placeholder="填写地址"
					autocomplete="off"
					autocapitalize="off"
					spellcheck={false}
					class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
				/>
			</label>

			<!-- Port (only shown in edit form) -->
			<label class="m-divider-row flex min-h-[52px] items-center gap-3 px-4 py-1.5">
				<span class="w-20 flex-none text-[16px] leading-[22px] font-normal text-m-text">端口</span>
				<Input
					id="static-exit-port"
					type="text"
					inputmode="numeric"
					bind:value={
						() => activeProxy.port,
						(v) => updateActiveProxy({ port: String(v ?? '') })
					}
					placeholder={getDefaultPortForProtocol(activeProxy.protocol)}
					autocomplete="off"
					aria-invalid={activeProxyHasPortError}
					class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
				/>
			</label>

			<!-- Username -->
			<label class="m-divider-row flex min-h-[52px] items-center gap-3 px-4 py-1.5">
				<span class="w-20 flex-none text-[16px] leading-[22px] font-normal text-m-text">用户名</span>
				<Input
					id="static-exit-username"
					type="text"
					bind:value={
						() => activeProxy.username,
						(v) => updateActiveProxy({ username: String(v ?? '') })
					}
					placeholder="可选"
					autocomplete="off"
					autocapitalize="off"
					spellcheck={false}
					class={`${INLINE_INPUT_CLASS} min-w-0 flex-1 text-right`}
				/>
			</label>

			<!-- Password -->
			<div class="m-divider-row flex min-h-[52px] items-center gap-2 px-4 py-1.5">
				<label for="static-exit-password" class="w-20 flex-none text-[16px] leading-[22px] font-normal text-m-text">
					密码
				</label>
				<Input
					id="static-exit-password"
					type={showPassword ? 'text' : 'password'}
					bind:value={
						() => activeProxy.password,
						(v) => updateActiveProxy({ password: String(v ?? '') })
					}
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
						<EyeOff size={18} strokeWidth={1.75} aria-hidden="true" />
					{:else}
						<Eye size={18} strokeWidth={1.75} aria-hidden="true" />
					{/if}
				</button>
			</div>
		</Card>
		<p class="shrink-0 px-8 pt-2 text-[12px] leading-[17px] text-m-muted">
			密码仅本次会话保留，不会写入本地草稿
		</p>

		<!-- Card 4: Pre-relay (chained only) & Effective Scope -->
		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal text-m-sub">
			{mode === 'chained' ? '前置中转与生效范围' : '生效范围'}
		</div>
		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-0">
			{#if mode === 'chained'}
				<div class="m-divider-row px-4 pt-1.5 pb-3">
					<div class="flex min-h-[44px] items-center justify-between gap-3">
						<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">前置中转</span>
						<Select.Root
							type="single"
							value={relayStrategy}
							onValueChange={(v) => {
								if (isStaticExitRelayStrategy(v)) {
									relayStrategy = v;
									if (v === 'specific-group' && !relayGroup && availableGroups.length > 0) {
										relayGroup = availableGroups[0];
									}
								}
							}}
						>
							<Select.Trigger aria-label="前置中转" class={SELECT_TRIGGER_CLASS}>
								<span class="truncate">{formatStaticExitRelayLabel(relayStrategy)}</span>
							</Select.Trigger>
							<Select.Content align="end" class={SELECT_CONTENT_CLASS}>
								{#each STATIC_EXIT_RELAY_STRATEGIES as option (option.value)}
									<Select.Item value={option.value} label={option.label} class={SELECT_ITEM_CLASS}>
										{#snippet children({ selected })}
											<span class={selected ? 'font-medium text-m-blue-text' : 'text-m-text'}>
												{option.label}
											</span>
										{/snippet}
									</Select.Item>
								{/each}
							</Select.Content>
						</Select.Root>
					</div>
					<p class="mt-0.5 text-[12px] leading-[17px] text-m-muted">
						{selectedRelayOption.description}
					</p>
				</div>

				{#if relayStrategy === 'specific-group'}
					<div class="m-divider-row bg-m-fill/40 px-4 py-2.5">
						{#if availableGroups.length > 0}
							<div class="flex min-h-[44px] items-center justify-between gap-3">
								<span class="flex-none text-[15px] leading-[20px] font-normal text-m-text">中转分组</span>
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
									<Select.Content align="end" class={SELECT_CONTENT_CLASS}>
										{#each availableGroups as groupName (groupName)}
											<Select.Item value={groupName} label={groupName} class={SELECT_ITEM_CLASS}>
												{#snippet children({ selected })}
													<span class={selected ? 'font-medium text-m-blue-text' : 'text-m-text'}>
														{groupName}
													</span>
												{/snippet}
											</Select.Item>
										{/each}
									</Select.Content>
								</Select.Root>
							</div>
						{:else}
							<p class="py-1 text-[12px] leading-[17px] text-m-muted">
								当前暂无可用代理分组，导入订阅后可在此选择中转分组。
							</p>
						{/if}
					</div>
				{/if}
			{/if}

			<div class="m-divider-row px-4 pt-1.5 pb-3">
				<div class="flex min-h-[44px] items-center justify-between gap-3">
					<span class="flex-none text-[16px] leading-[22px] font-normal text-m-text">生效范围</span>
					<Select.Root
						type="single"
						value={scope}
						onValueChange={(v) => {
							if (isStaticExitScope(v)) {
								scope = v;
							}
						}}
					>
						<Select.Trigger aria-label="生效范围" class={SELECT_TRIGGER_CLASS}>
							<span class="truncate">{formatStaticExitScopeLabel(scope)}</span>
						</Select.Trigger>
						<Select.Content align="end" class={SELECT_CONTENT_CLASS}>
							{#each STATIC_EXIT_SCOPES as option (option.value)}
								<Select.Item value={option.value} label={option.label} class={SELECT_ITEM_CLASS}>
									{#snippet children({ selected })}
										<span class={selected ? 'font-medium text-m-blue-text' : 'text-m-text'}>
											{option.label}
										</span>
									{/snippet}
								</Select.Item>
							{/each}
						</Select.Content>
					</Select.Root>
				</div>
				<p class="mt-0.5 text-[12px] leading-[17px] text-m-muted">
					{selectedScopeOption.description}
				</p>
			</div>

			{#if scope === 'ai-and-custom'}
				<div class="m-divider-row px-4 py-3 transition-colors focus-within:bg-m-fill/60">
					<label for="static-exit-custom-domains" class="block text-[13px] leading-[18px] font-normal text-m-sub">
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
						class="mt-1.5 min-h-[64px] rounded-[var(--m-r-field)] border border-transparent bg-m-fill px-3 py-2 font-num tnum text-[14px] leading-[20px] text-m-text shadow-none caret-m-blue placeholder:text-m-placeholder transition-colors focus-visible:border-m-blue/40 focus-visible:bg-m-card focus-visible:shadow-none focus-visible:ring-0"
					/>
				</div>
			{/if}
		</Card>

		{#if formError || !validation.ok}
			<p
				role="alert"
				class="mx-4 mt-3 rounded-[12px] bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-red-text"
			>
				{formError || (!validation.ok ? validation.error : '')}
			</p>
		{/if}

		<!-- Card 5: Bottom Network Topology (sample data clearly labeled) -->
		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal text-m-sub">
			网络拓扑
		</div>
		<Card variant="mobile" class="mx-4 mb-0 px-4 py-4">
			<div class="flex items-center justify-between gap-2">
				<span class="text-[16px] leading-[22px] font-semibold text-m-text">网络拓扑</span>
				<span class="font-num tnum text-[12px] leading-[17px] font-normal text-m-muted">
					示例数据 · {topology.proxyCount} 条静态代理
				</span>
			</div>

			<div class="mt-2 flex flex-wrap items-center gap-3.5 text-[12px] leading-[17px] text-m-sub">
				<span class="inline-flex items-center gap-1.5">
					<span class="size-2.5 rounded-[3px] bg-m-green" aria-hidden="true"></span>
					<span>范围</span>
				</span>
				<span class="inline-flex items-center gap-1.5">
					<span class="size-2.5 rounded-[3px] bg-m-blue" aria-hidden="true"></span>
					<span>{topology.middleLegend}</span>
				</span>
				<span class="inline-flex items-center gap-1.5">
					<span class="size-2.5 rounded-[3px] bg-m-tile-indigo" aria-hidden="true"></span>
					<span>静态代理</span>
				</span>
			</div>

			<div class="mt-3 w-full">
				<svg
					viewBox={`0 0 ${topologyLayout.width} ${topologyLayout.height}`}
					class="block h-auto w-full"
					role="img"
					aria-label="静态出口代理网络拓扑示例图"
				>
					<!-- Curved flow links -->
					{#each topologyLayout.curves as curve (curve.id)}
						<path
							d={curve.d}
							fill="none"
							stroke={curve.active ? 'var(--m-blue)' : 'var(--m-dim)'}
							stroke-width={curve.active ? 1.8 : 1.35}
							stroke-opacity={curve.active ? 0.72 : 0.65}
							stroke-linecap="round"
						/>
					{/each}

					<!-- Left column: Scope -->
					{#each topologyLayout.leftNodes as node (node.id)}
						{#if node.sampleCount !== undefined}
							<text
								x={node.x + node.w - 4}
								y={node.y - 4}
								text-anchor="end"
								font-size="10"
								font-family="var(--font-sans)"
								fill="var(--m-muted)"
							>
								{node.sampleCount}
							</text>
						{/if}
						<rect
							x={node.x}
							y={node.y}
							width={node.w}
							height={node.h}
							rx="10"
							fill="color-mix(in srgb, var(--m-green) 8%, var(--m-card))"
							stroke="var(--m-green)"
							stroke-width={node.active ? 1.5 : 1.15}
						/>
						<text
							x={node.x + 10}
							y={node.cy}
							dominant-baseline="central"
							font-size="11.5"
							font-weight="500"
							font-family="var(--font-sans)"
							fill="var(--m-green-text)"
						>
							{node.displayLabel}
						</text>
					{/each}

					<!-- Middle column: Relay / Routing -->
					{#each topologyLayout.middleNodes as node (node.id)}
						<rect
							x={node.x}
							y={node.y}
							width={node.w}
							height={node.h}
							rx="10"
							fill="var(--m-blue-soft)"
							stroke="var(--m-blue)"
							stroke-width={node.active ? 1.6 : 1.15}
						/>
						<text
							x={node.x + 10}
							y={node.cy}
							dominant-baseline="central"
							font-size="11.5"
							font-weight="500"
							font-family="var(--font-sans)"
							fill="var(--m-blue-text)"
						>
							{node.displayLabel}
						</text>
					{/each}

					<!-- Right column: Static Proxies (names only, never host/port) -->
					{#each topologyLayout.rightNodes as node (node.id)}
						<rect
							x={node.x}
							y={node.y}
							width={node.w}
							height={node.h}
							rx="10"
							fill="color-mix(in srgb, var(--m-tile-indigo) 9%, var(--m-card))"
							stroke="var(--m-tile-indigo)"
							stroke-width={node.active ? 1.6 : 1.15}
						/>
						<text
							x={node.x + 10}
							y={node.cy}
							dominant-baseline="central"
							font-size="11.5"
							font-weight="500"
							font-family="var(--font-sans)"
							fill="var(--m-text)"
						>
							{node.displayLabel}
						</text>
					{/each}
				</svg>
			</div>
		</Card>
		<p class="shrink-0 px-8 pt-2 text-[12px] leading-[17px] text-m-muted">
			拓扑只显示名称和走向，不显示服务器地址或端口。图中数量是示例。
		</p>
	</form>
</div>
