<script lang="ts">
	import { ChevronRight, RefreshCw, TriangleAlert } from '@lucide/svelte';
	import * as Sheet from '$lib/components/ui/sheet';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';

	let {
		title,
		message,
		detail,
		retryLabel = '重试',
		onRetry,
		nested = false,
		onDismiss = () => mobileNav.closeSheet(),
	}: {
		title: string;
		message: string;
		detail?: string;
		retryLabel?: string;
		onRetry?: () => void | Promise<unknown>;
		nested?: boolean;
		onDismiss?: () => void;
	} = $props();

	let detailOpen = $state(false);

	function sanitizeChineseDetail(raw?: string): string | null {
		if (!raw) return null;
		// Strip stack frames, error prefixes, and version strings so raw English stack traces never appear.
		const firstLine = raw
			.split(/\r?\n/)
			.map((line) => line.trim())
			.find((line) => line.length > 0 && !/^(at\s+|caused by:|stack:)/i.test(line));
		if (!firstLine) return null;

		const cleaned = firstLine
			.replace(/\bv?\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?\b/g, '')
			.replace(/\s{2,}/g, ' ')
			.trim();

		if (/[\u4e00-\u9fff]/.test(cleaned)) {
			return cleaned;
		}

		const lower = cleaned.toLowerCase();
		if (lower.includes('timeout') || lower.includes('timed out')) {
			return '远端服务器响应超时，请检查网络连接后重试。';
		}
		if (lower.includes('network') || lower.includes('dns') || lower.includes('connect') || lower.includes('fetch')) {
			return '网络连接异常，无法访问远端地址，请稍后重试。';
		}
		if (lower.includes('parse') || lower.includes('yaml') || lower.includes('json') || lower.includes('invalid')) {
			return '配置内容格式未能通过校验，请检查后重试。';
		}
		if (lower.includes('permission') || lower.includes('denied') || lower.includes('unauthorized')) {
			return '当前权限不足或认证失败，请检查配置权限后重试。';
		}
		return '操作未能完成，请检查网络连接和配置内容后重试。';
	}

	const safeDetail = $derived(sanitizeChineseDetail(detail));
</script>

<Sheet.Root
	open={true}
	onOpenChange={(open) => {
		if (!open) onDismiss();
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
			{title}
		</Sheet.Title>

		<Sheet.Description class="mx-2 mb-4 text-center text-[14px] leading-[1.5] font-normal text-m-body">
			{message}
		</Sheet.Description>

		{#if safeDetail && safeDetail !== message.trim()}
			<div class="mb-3 overflow-hidden rounded-[14px] bg-m-card shadow-(--m-card-shadow)">
				<button
					data-slot="surface-button"
					type="button"
					aria-expanded={detailOpen}
					onclick={() => (detailOpen = !detailOpen)}
					class="flex w-full items-center justify-between px-4 py-3 text-left text-[15px] leading-[1.35] font-medium text-m-body transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				>
					<span>详情</span>
					<ChevronRight
						size={16}
						strokeWidth={2}
						class="flex-none text-m-dim transition-transform duration-150 {detailOpen ? 'rotate-90' : ''}"
						aria-hidden="true"
					/>
				</button>

				{#if detailOpen}
					<div class="border-t-[0.5px] border-m-line px-4 py-3 text-[12px] leading-[1.45] font-normal text-m-muted">
						{safeDetail}
					</div>
				{/if}
			</div>
		{/if}

		<div class="flex gap-3">
			<button
				data-slot="surface-button"
				type="button"
				onclick={onDismiss}
				class="flex h-[50px] flex-1 items-center justify-center gap-1 rounded-[14px] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				稍后
			</button>

			{#if onRetry}
				<button
					data-slot="surface-button"
					type="button"
					onclick={() => {
						// The nested import dialog owns its dismissal; keep the draft mounted.
						if (nested) {
							if (mobileNav.sheet?.kind === 'profile-add') void onRetry?.();
							return;
						}
						if (mobileNav.sheet?.kind !== 'error') return;
						// Closing invalidates the lazy sheet's reactive props.
						const retry = onRetry;
						if (mobileNav.sheet.onRetry !== retry) return;
						mobileNav.closeSheet();
						void retry();
					}}
					class="flex h-[50px] flex-1 items-center justify-center gap-1.5 rounded-[14px] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					<RefreshCw size={16} strokeWidth={2} aria-hidden="true" />
					{retryLabel}
				</button>
			{/if}
		</div>
	</Sheet.Content>
</Sheet.Root>
