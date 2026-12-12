<script lang="ts">
	import { untrack } from 'svelte';
	import { Trash2 } from '@lucide/svelte';
	import * as Sheet from '$lib/components/ui/sheet';
	import { Choice } from '$lib/components/ui/choice';
	import FieldSelect from '$lib/components/ui/select/field-select.svelte';
	import { RemovalSession } from '$lib/features/profile-removal/session';
	import type { RemovalAction } from '$lib/features/profile-removal/types';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { formatMobileErrorMessage, mobileApp } from '$lib/features/mobile-v2/state.svelte';

	let {
		profileId,
		profileName,
	}: {
		profileId: string;
		profileName: string;
	} = $props();

	let mode = $state<'replace' | 'stop' | ''>('');
	let replacementId = $state('');

	const session = new RemovalSession(
		untrack(() => mobileApp.createProfileRemovalGateway()),
		(next) => {
			view = next;
		},
		(result) => {
			void mobileApp.finalizeProfileRemoval(result, profileName);
		},
	);
	let view = $state(session.view);

	$effect(() => {
		const id = profileId;
		untrack(() => {
			mode = '';
			replacementId = '';
			if (id) void session.open(id);
			else session.close();
		});
		return () => {
			session.close();
		};
	});

	const replacementOptions = $derived(
		(view.preview?.replacements ?? []).map((item) => ({
			value: item.id,
			label: item.reason ? `${item.name}（${item.reason}）` : item.name,
			disabled: Boolean(item.reason),
		})),
	);

	const hasUsableReplacements = $derived(
		(view.preview?.replacements ?? []).some((item) => !item.reason),
	);

	const isPlatformUnknown = $derived(
		Boolean(view.preview?.active && view.preview.runtime.state === 'platform_unknown'),
	);

	const stopActionBlocked = $derived(isPlatformUnknown);

	$effect(() => {
		if (stopActionBlocked && mode === 'stop') {
			mode = '';
		}
	});

	const action = $derived<RemovalAction | null>(
		!view.preview
			? null
			: !view.preview.active
				? { kind: 'inactive' }
				: mode === 'replace' && replacementId
					? { kind: 'replace', replacementId }
					: mode === 'stop' && !stopActionBlocked
						? { kind: 'stop' }
						: null,
	);

	const canSubmit = $derived(
		!view.loading &&
			!view.busy &&
			!view.unconfirmed &&
			Boolean(view.preview && !view.preview.blockedReason && action),
	);

	const runtimeLabel = $derived.by(() => {
		const state = view.preview?.runtime.state;
		if (state === 'running') return '内核运行中';
		if (state === 'offline') return '本地内核未运行';
		return '运行状态未确认';
	});

	const displayName = $derived(view.preview?.targetName || profileName);

	const friendlyBlockedReason = $derived.by(() => {
		const raw = view.preview?.blockedReason?.trim();
		if (!raw) return '';
		if (
			view.preview?.runtime.state === 'platform_unknown' ||
			raw.includes('平台 VPN/运行服务状态') ||
			raw.includes('真实服务适配')
		) {
			return '当前配置正在使用中，请先切换到其他配置后再删除。';
		}
		return raw;
	});

	function handleClose() {
		if (view.busy) return;
		mobileNav.closeSheet();
	}

	function handleConfirm() {
		if (!action || !canSubmit) return;
		void session.commit(action);
	}
</script>

<Sheet.Root
	open={true}
	onOpenChange={(open) => {
		if (!open) handleClose();
	}}
>
	<Sheet.Content variant="mobile">
		<div
			class="mx-auto mb-2.5 grid size-11 place-items-center rounded-full bg-m-red-soft text-m-red"
			aria-hidden="true"
		>
			<Trash2 size={22} strokeWidth={1.75} />
		</div>

		<Sheet.Title class="mb-2 text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">
			删除配置
		</Sheet.Title>

		<Sheet.Description class="mx-2 mb-3 text-center text-[14px] leading-[1.5] font-normal text-m-body">
			{#if view.loading}
				正在核对「{profileName}」的关联与运行状态…
			{:else if view.preview?.blockedReason}
				「{displayName}」当前正在使用中，暂时无法直接删除。
			{:else if view.preview?.active}
				「{displayName}」当前正在使用中（{runtimeLabel}），请选择删除后的处理方式。
			{:else}
				确定删除「{displayName}」吗？本地保存的配置与节点列表将被移除。
			{/if}
		</Sheet.Description>

		<div class="mb-4 max-h-[45dvh] space-y-2.5 overflow-y-auto px-0.5">
			{#if view.error}
				<p
					role="alert"
					class="rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-red-text"
				>
					{formatMobileErrorMessage(view.error, '删除预检或提交失败')}
				</p>
			{/if}

			{#if view.result && view.unconfirmed}
				<p
					role="status"
					class="rounded-xl bg-m-blue-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-blue-text"
				>
					{view.result.message}
				</p>
			{/if}

			{#if view.preview}
				{#if view.preview.subscriptions.length > 0}
					<div class="rounded-xl bg-m-bg px-3.5 py-2.5 text-[12px] leading-[17px] text-m-muted">
						关联订阅（{view.preview.subscriptions.map((s) => s.name).join('、')}）将保留并解除关联，不会删除来源地址。
					</div>
				{/if}

				{#if view.preview.blockedReason}
					<p
						role="status"
						class="rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-red-text"
					>
						{friendlyBlockedReason}
					</p>
				{:else if view.preview.active && !view.unconfirmed}
					{#if isPlatformUnknown}
						<p
							role="status"
							class="rounded-xl bg-m-note-bg px-3.5 py-2.5 text-[12px] leading-[1.45] font-medium text-m-note-fg"
						>
							请先切换到其他配置后再删除当前配置。
						</p>
					{/if}
					<fieldset data-mobile-theme-bridge="" disabled={view.busy} class="space-y-2 rounded-2xl bg-m-card p-3 shadow-(--m-card-shadow)">
						<legend class="sr-only">删除使用中的配置后</legend>

						{#if hasUsableReplacements}
							<label class="flex min-h-[44px] cursor-pointer items-center gap-2.5 py-1 text-[14px] leading-[1.4] font-medium text-m-text">
								<Choice
									type="radio"
									name="mobile-profile-removal-action"
									checked={mode === 'replace'}
									onchange={() => {
										mode = 'replace';
										session.clearError();
									}}
								/>
								<span>切换为其他配置并删除</span>
							</label>
							{#if mode === 'replace'}
								<!-- Field spans the card content width so its menu covers the option below cleanly. -->
								<div class="pb-1">
									<FieldSelect
										variant="mobile"
										class="min-h-11 text-[14px]"
										aria-label="选择替代配置"
										value={replacementId}
										options={replacementOptions}
										placeholder="请选择替代配置"
										disabled={view.busy}
										onValueChange={(value) => {
											replacementId = value;
											session.clearError();
										}}
									/>
								</div>
							{/if}
						{/if}

						<label
							class="flex min-h-[44px] items-start gap-2.5 py-1 text-[14px] leading-[1.4] font-medium text-m-text {stopActionBlocked
								? 'cursor-not-allowed opacity-45'
								: 'cursor-pointer'}"
						>
							<span class="pt-0.5">
								<Choice
									type="radio"
									name="mobile-profile-removal-action"
									disabled={view.busy || stopActionBlocked}
									checked={mode === 'stop'}
									onchange={() => {
										if (!stopActionBlocked) {
											mode = 'stop';
											session.clearError();
										}
									}}
								/>
							</span>
							<span class="min-w-0 flex-1">
								<span class="block">停止代理并删除</span>
								<span class="mt-0.5 block text-[12px] leading-[1.45] font-normal text-m-muted">
									{stopActionBlocked
										? '暂不支持直接停止并删除，请先切换到其他配置后再删除。'
										: hasUsableReplacements
											? '先停止运行并释放连接，再删除当前配置，不自动启用其他配置。'
											: '这是唯一可用配置，将先停止代理并释放连接，再删除此配置。'}
								</span>
							</span>
						</label>
					</fieldset>
				{/if}
			{/if}
		</div>

		<div class="flex gap-2.5 pb-1">
			{#if view.preview?.blockedReason}
				<button
					data-slot="surface-button"
					type="button"
					disabled={view.busy}
					class="flex h-[50px] flex-1 items-center justify-center rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={handleClose}
				>
					知道了
				</button>
			{:else}
				<button
					data-slot="surface-button"
					type="button"
					disabled={view.busy}
					class="flex h-[50px] flex-1 items-center justify-center rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={handleClose}
				>
					取消
				</button>

				{#if view.unconfirmed}
					<button
						data-slot="surface-button"
						type="button"
						disabled={view.busy}
						class="flex h-[50px] flex-1 items-center justify-center rounded-[var(--m-r-cta)] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => void session.reconcile()}
					>
						{view.busy ? '核对中…' : '核对原操作'}
					</button>
				{:else if !view.loading && !view.preview}
					<button
						data-slot="surface-button"
						type="button"
						disabled={view.busy || !profileId}
						class="flex h-[50px] flex-1 items-center justify-center rounded-[var(--m-r-cta)] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => {
							mode = '';
							replacementId = '';
							if (profileId) void session.open(profileId);
						}}
					>
						重新预检
					</button>
				{:else}
					<button
						data-slot="surface-button"
						type="button"
						disabled={!canSubmit}
						class="flex h-[50px] flex-1 items-center justify-center rounded-[var(--m-r-cta)] bg-m-red text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={handleConfirm}
					>
						{view.busy
							? '等待确认…'
							: view.preview?.active && mode === 'stop'
								? '停止并删除'
								: view.preview?.active && mode === 'replace'
									? '切换并删除'
									: '删除'}
					</button>
				{/if}
			{/if}
		</div>
	</Sheet.Content>
</Sheet.Root>
