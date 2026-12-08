<script lang="ts">
	import { onMount } from 'svelte';
	import { TriangleAlert } from '@lucide/svelte';
	import * as Sheet from '$lib/components/ui/sheet';
	import { mobileApp, type MobileFlowCloseScope } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';

	let inspecting = $state(true);
	let closing = $state(false);
	let scope = $state<MobileFlowCloseScope | null>(null);
	let closeError = $state<string | null>(null);
	let inspectSeq = 0;
	let mounted = true;

	async function loadScope() {
		const seq = ++inspectSeq;
		inspecting = true;
		closeError = null;
		scope = null;
		try {
			const nextScope = await mobileApp.inspectCloseConnectionsScope();
			if (!mounted || seq !== inspectSeq) {
				if (nextScope.inventoryId) {
					mobileApp.discardCloseConnectionsScope(nextScope.inventoryId);
				}
				return;
			}
			scope = nextScope;
			if (!nextScope.ok) {
				closeError = nextScope.error || '读取当前活动连接失败，请稍后重试。';
			}
		} finally {
			if (mounted && seq === inspectSeq) {
				inspecting = false;
			}
		}
	}

	onMount(() => {
		mounted = true;
		void loadScope();
		return () => {
			mounted = false;
			inspectSeq += 1;
			mobileApp.discardCloseConnectionsScope();
		};
	});

	function handleCancel() {
		if (closing) return;
		inspectSeq += 1;
		mobileApp.discardCloseConnectionsScope();
		mobileNav.closeSheet();
	}

	const canConfirm = $derived(
		!inspecting &&
			!closing &&
			Boolean(scope?.ok && scope.inventoryId && (scope?.closableCount ?? 0) > 0),
	);

	async function handleConfirmClose() {
		if (!canConfirm || !scope || !scope.inventoryId) return;
		closing = true;
		closeError = null;
		try {
			const res = await mobileApp.closeAllConnections(scope.inventoryId);
			if (!mounted) return;
			if (res.ok) {
				mobileNav.closeSheet();
			} else {
				closeError = res.message || '关闭连接失败，请重新核对后重试。';
			}
		} finally {
			if (mounted) {
				closing = false;
			}
		}
	}
</script>

<Sheet.Root
	open={true}
	onOpenChange={(open) => {
		if (!open && !closing) handleCancel();
	}}
>
	<Sheet.Content variant="mobile">
		<div
			class="mx-auto mb-2.5 grid size-11 place-items-center rounded-full bg-m-red-soft text-m-red"
			aria-hidden="true"
		>
			<TriangleAlert size={22} strokeWidth={1.75} />
		</div>

		<Sheet.Title class="mb-2 text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">
			{#if inspecting}
				核对当前活动连接
			{:else if scope?.ok}
				关闭当前核对的 {scope.closableCount} 条连接？
			{:else}
				无法核对可关闭连接
			{/if}
		</Sheet.Title>

		<Sheet.Description class="mx-2 mb-4 text-center text-[14px] leading-[1.55] font-normal text-m-body">
			{#if inspecting}
				<span class="block">正在从内核读取当前实例的可关闭连接快照…</span>
			{:else if scope?.ok}
				{#if scope.closableCount === 0}
					<span class="block">
						{scope.totalInspected === 0
							? '当前快照中没有活动连接。'
							: `本次核对的 ${scope.totalInspected} 条连接当前均不可关闭。`}
					</span>
				{:else}
					<span class="block">
						将断开本次核对到的 <span class="font-num tnum font-semibold text-m-text">{scope.closableCount}</span> 条可关闭连接{#if scope.unclosableCount > 0}（另有 <span class="font-num tnum">{scope.unclosableCount}</span> 条不可关闭）{/if}。
					</span>
					{#if scope.truncated}
						<span class="mt-1 block text-[12px] leading-[1.45] text-m-muted">
							本次最多核对 <span class="font-num tnum">{scope.limit}</span> 条连接，列表已截断，窗口外连接不会受影响，并非全部连接。
						</span>
					{:else}
						<span class="mt-0.5 block">仅作用于本次核对快照，正在进行的下载或通话可能会中断。</span>
					{/if}
				{/if}
			{:else}
				<span class="block">未能取得内核真实连接快照，尚未发出关闭命令。</span>
			{/if}
		</Sheet.Description>

		{#if closeError}
			<p
				role="alert"
				class="mb-3 rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-red-text"
			>
				{closeError}
			</p>
		{/if}

		<div class="flex gap-3">
			<button
				data-slot="surface-button"
				type="button"
				disabled={closing}
				onclick={handleCancel}
				class="flex h-[50px] flex-1 items-center justify-center rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				取消
			</button>

			{#if !inspecting && !scope?.ok}
				<button
					data-slot="surface-button"
					type="button"
					disabled={inspecting || closing}
					onclick={() => void loadScope()}
					class="flex h-[50px] flex-1 items-center justify-center rounded-[var(--m-r-cta)] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					重新核对
				</button>
			{:else}
				<button
					data-slot="surface-button"
					type="button"
					disabled={!canConfirm}
					onclick={() => void handleConfirmClose()}
					class="flex h-[50px] flex-1 items-center justify-center rounded-[var(--m-r-cta)] bg-m-red text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					{closing
						? '正在关闭…'
						: scope?.truncated
							? '关闭当前核对连接'
							: '确认关闭'}
				</button>
			{/if}
		</div>
	</Sheet.Content>
</Sheet.Root>
