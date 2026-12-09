<script lang="ts">
	import {
		Check,
		ChevronLeft,
		Clock,
		Copy,
		Eye,
		Pencil,
		Share,
		Trash2,
	} from '@lucide/svelte';
	import * as Sheet from '$lib/components/ui/sheet';
	import { copyTextToClipboard } from '$lib/services/clipboard';
	import { getProxyConfig } from '$lib/services/config';
	import type { MobileProfileItem } from '$lib/features/mobile-v2/demo-data';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';

	type MoreSubView = 'menu' | 'interval' | 'content';

	const INTERVAL_OPTIONS = [
		{ hours: 0, label: '关闭' },
		{ hours: 6, label: '每 6 小时' },
		{ hours: 12, label: '每 12 小时' },
		{ hours: 24, label: '每 24 小时' },
		{ hours: 168, label: '每 7 天' },
	] as const;

	let {
		open = $bindable(true),
		profile = null,
		onOpenChange,
		onRequestDelete,
	}: {
		open?: boolean;
		profile: MobileProfileItem | null;
		onOpenChange?: (v: boolean) => void;
		onRequestDelete?: (p: MobileProfileItem) => void;
	} = $props();

	let subView = $state<MoreSubView>('menu');
	let actionError = $state<string | null>(null);
	let savingInterval = $state(false);
	let loadingContent = $state(false);
	let exporting = $state(false);
	let contentPreview = $state('');
	let subViewSeq = 0;
	function returnToMenu() {
		subViewSeq++;
		loadingContent = false;
		actionError = null;
		subView = 'menu';
	}

	$effect(() => {
		if (open) {
			returnToMenu();
			contentPreview = '';
		}
		return () => { subViewSeq++; };
	});

	function closeSheet() {
		open = false;
		onOpenChange?.(false);
	}

	function formatIntervalValue(hours?: number): string {
		if (!hours || hours <= 0) return '关闭';
		if (hours === 168) return '每 7 天';
		return `每 ${hours} 小时`;
	}

	function detectConfigExtension(content: string): '.json' | '.yaml' {
		const trimmed = content.trim();
		if (trimmed.startsWith('{') || trimmed.startsWith('[')) {
			try {
				JSON.parse(trimmed);
				return '.json';
			} catch {
				// Not valid JSON; treat as YAML.
			}
		}
		return '.yaml';
	}

	async function readRealConfigContent(profileId: string): Promise<string | null> {
		const full = await getProxyConfig(profileId);
		if (typeof full.content === 'string' && full.content.trim().length > 0) {
			return full.content;
		}
		if (full.content != null) {
			return JSON.stringify(full.content, null, 2);
		}
		return null;
	}

	async function copyTextHonestly(text: string, successLabel: string): Promise<boolean> {
		const seq = subViewSeq;
		actionError = null;
		try {
			await copyTextToClipboard(text);
			if (seq !== subViewSeq) return false;
			mobileApp.showToast(successLabel);
			return true;
		} catch {
			if (seq !== subViewSeq) return false;
			actionError = '写入系统剪贴板失败，请长按内容手动复制。';
			mobileApp.showToast('复制失败，请长按手动复制');
			return false;
		}
	}

	async function handleCopySubscriptionUrl() {
		if (!profile?.url) return;
		const ok = await copyTextHonestly(profile.url, '已复制订阅链接');
		if (ok) closeSheet();
	}

	async function handleSelectInterval(hours: number) {
		if (!profile || profile.kind !== 'subscription' || savingInterval) return;
		actionError = null;
		savingInterval = true;
		const seq = subViewSeq;
		try {
			const ok = await mobileApp.updateProfileAutoUpdate(profile.id, hours);
			if (seq !== subViewSeq) return;
			if (ok) {
				returnToMenu();
			} else {
				actionError = '保存自动更新间隔失败，请稍后重试。';
			}
		} catch (err) {
			if (seq !== subViewSeq) return;
			actionError =
				err instanceof Error && /[\u4e00-\u9fff]/.test(err.message)
					? err.message
					: '保存自动更新间隔失败，请稍后重试。';
			mobileApp.showToast('保存自动更新间隔失败');
		} finally {
			savingInterval = false;
		}
	}

	async function handleOpenContentPreview() {
		if (!profile) return;
		const seq = ++subViewSeq;
		actionError = null;
		subView = 'content';
		loadingContent = true;
		contentPreview = '';
		try {
			const realContent = await readRealConfigContent(profile.id);
			if (seq !== subViewSeq) return;
			if (realContent) {
				contentPreview = realContent;
			} else {
				actionError = '未读取到配置正文，请先更新或重新导入该配置。';
			}
		} catch {
			if (seq === subViewSeq) actionError = '读取配置内容失败，当前环境未能访问本地配置存储。';
		} finally {
			if (seq === subViewSeq) loadingContent = false;
		}
	}

	async function handleExport() {
		if (!profile || exporting) return;
		actionError = null;
		exporting = true;
		try {
			let payload: string | null = null;
			try {
				payload = await readRealConfigContent(profile.id);
			} catch {
				payload = null;
			}

			if (!payload) {
				actionError = '无法读取该配置的完整内容，暂不支持导出。';
				mobileApp.showToast('读取配置内容失败，无法导出');
				return;
			}

			const ext = detectConfigExtension(payload);
			const isAndroidWebView =
				Boolean(mobileApp.platform?.mobile) ||
				(typeof navigator !== 'undefined' && /android/i.test(navigator.userAgent));

			if (isAndroidWebView) {
				const copied = await copyTextHonestly(payload, `已复制完整配置内容（${ext}）`);
				if (copied) closeSheet();
				return;
			}

			if (typeof document !== 'undefined' && typeof URL !== 'undefined' && typeof Blob !== 'undefined') {
				const mimeType = ext === '.json' ? 'application/json;charset=utf-8' : 'text/yaml;charset=utf-8';
				const blob = new Blob([payload], { type: mimeType });
				const objectUrl = URL.createObjectURL(blob);
				const link = document.createElement('a');
				link.href = objectUrl;
				const safeName = profile.name.replace(/[^\w\u4e00-\u9fa5.-]+/g, '_') || 'profile';
				link.download = `${safeName}${ext}`;
				document.body.appendChild(link);
				link.click();
				link.remove();
				URL.revokeObjectURL(objectUrl);
				closeSheet();
				mobileApp.showToast('已导出配置文件', `${safeName}${ext}`);
				return;
			}

			const copied = await copyTextHonestly(payload, `已复制完整配置内容（${ext}）`);
			if (copied) closeSheet();
		} catch {
			actionError = '导出配置失败，请稍后重试。';
			mobileApp.showToast('导出配置失败');
		} finally {
			exporting = false;
		}
	}

	function handleDelete() {
		if (!profile) return;
		const target = profile;
		if (onRequestDelete) {
			onRequestDelete(target);
			return;
		}
		mobileNav.openSheet({
			kind: 'profile-delete',
			profileId: target.id,
			profileName: target.name,
		});
	}
</script>

<Sheet.Root
	{open}
	onOpenChange={(next) => {
		open = next;
		onOpenChange?.(next);
	}}
>
	<Sheet.Content variant="mobile" title={profile?.name ?? '配置操作'}>
		{#if profile}
			{#if actionError}
				<p
					class="mb-2.5 rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-red-text"
					role="alert"
				>
					{actionError}
				</p>
			{/if}

			{#if subView === 'menu'}
				<div class="m-divider-list m-divider-inset-text overflow-hidden rounded-[var(--m-r-card-sheet)] bg-m-card shadow-(--m-card-shadow)">
					<button
						data-slot="surface-button"
						type="button"
						class="m-divider-row flex min-h-[50px] w-full items-center gap-3 px-4 py-3 text-left text-[16px] leading-[22px] font-normal text-m-text transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={() => {
							const id = profile.id;
							mobileNav.open('profile-detail', { profileId: id });
						}}
					>
						<Pencil size={20} strokeWidth={1.75} class="flex-none text-m-body" aria-hidden="true" />
						<span class="min-w-0 flex-1 truncate">编辑名称或链接</span>
					</button>

					<button
						data-slot="surface-button"
						type="button"
						disabled={profile.kind !== 'subscription'}
						class="m-divider-row flex min-h-[50px] w-full items-center gap-3 px-4 py-3 text-left text-[16px] leading-[22px] font-normal text-m-text transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
						onclick={() => {
							actionError = null;
							subView = 'interval';
						}}
					>
						<Clock size={20} strokeWidth={1.75} class="flex-none text-m-body" aria-hidden="true" />
						<span class="min-w-0 flex-1 truncate">自动更新间隔</span>
						<span class="font-num tnum flex-none text-[13px] leading-[18px] font-normal text-m-sub">
							{profile.kind === 'subscription'
								? formatIntervalValue(profile.autoUpdateHours)
								: '仅远程订阅'}
						</span>
					</button>

					<button
						data-slot="surface-button"
						type="button"
						disabled={!profile.url}
						class="m-divider-row flex min-h-[50px] w-full items-center gap-3 px-4 py-3 text-left text-[16px] leading-[22px] font-normal text-m-text transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
						onclick={() => void handleCopySubscriptionUrl()}
					>
						<Copy size={20} strokeWidth={1.75} class="flex-none text-m-body" aria-hidden="true" />
						<span class="min-w-0 flex-1 truncate">复制订阅链接</span>
						{#if !profile.url}
							<span class="flex-none text-[13px] leading-[18px] font-normal text-m-muted">本地无链接</span>
						{/if}
					</button>

					<button
						data-slot="surface-button"
						type="button"
						class="m-divider-row flex min-h-[50px] w-full items-center gap-3 px-4 py-3 text-left text-[16px] leading-[22px] font-normal text-m-text transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={() => void handleOpenContentPreview()}
					>
						<Eye size={20} strokeWidth={1.75} class="flex-none text-m-body" aria-hidden="true" />
						<span class="min-w-0 flex-1 truncate">查看配置内容</span>
					</button>

					<button
						data-slot="surface-button"
						type="button"
						disabled={exporting}
						class="m-divider-row flex min-h-[50px] w-full items-center gap-3 px-4 py-3 text-left text-[16px] leading-[22px] font-normal text-m-text transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
						onclick={() => void handleExport()}
					>
						<Share size={20} strokeWidth={1.75} class="flex-none text-m-body" aria-hidden="true" />
						<span class="min-w-0 flex-1 truncate">{exporting ? '正在导出…' : '导出'}</span>
					</button>

					<button
						data-slot="surface-button"
						type="button"
						class="m-divider-row flex min-h-[50px] w-full items-center gap-3 px-4 py-3 text-left text-[16px] leading-[22px] font-normal text-m-red-text transition-opacity duration-150 active:bg-m-red-soft/50 active:opacity-75"
						onclick={handleDelete}
					>
						<Trash2 size={20} strokeWidth={1.75} class="flex-none text-m-red" aria-hidden="true" />
						<span class="min-w-0 flex-1 truncate">删除</span>
					</button>
				</div>
			{:else if subView === 'interval'}
				<div class="m-divider-list m-divider-inset-text overflow-hidden rounded-[var(--m-r-card-sheet)] bg-m-card shadow-(--m-card-shadow)">
					<button
						data-slot="surface-button"
						type="button"
						class="m-divider-row flex min-h-[48px] w-full items-center gap-2 px-3 py-2 text-left text-[15px] leading-[20px] font-medium text-m-blue-text transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={returnToMenu}
					>
						<ChevronLeft size={18} strokeWidth={1.75} aria-hidden="true" />
						<span>返回 · 自动更新间隔</span>
					</button>
					{#each INTERVAL_OPTIONS as opt (opt.hours)}
						{@const isSelected = (profile.autoUpdateHours ?? 0) === opt.hours}
						<button
							data-slot="surface-button"
							type="button"
							disabled={savingInterval}
							aria-pressed={isSelected}
							class="m-divider-row flex min-h-[48px] w-full items-center justify-between px-4 py-2.5 text-left text-[15px] leading-[20px] transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75 disabled:cursor-not-allowed disabled:text-m-disabled-fg {isSelected
								? 'font-medium text-m-blue-text'
								: 'font-normal text-m-text'}"
							onclick={() => void handleSelectInterval(opt.hours)}
						>
							<span class="font-num tnum">{opt.label}</span>
							{#if isSelected}
								<Check size={16} strokeWidth={2} class="text-m-blue" aria-hidden="true" />
							{/if}
						</button>
					{/each}
				</div>
			{:else if subView === 'content'}
				<div class="overflow-hidden rounded-[var(--m-r-card-sheet)] bg-m-card shadow-(--m-card-shadow)">
					<button
						data-slot="surface-button"
						type="button"
						class="flex min-h-[48px] w-full items-center gap-2 border-b-[0.5px] border-m-line px-3 py-2 text-left text-[15px] leading-[20px] font-medium text-m-blue-text transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={returnToMenu}
					>
						<ChevronLeft size={18} strokeWidth={1.75} aria-hidden="true" />
						<span>返回 · 配置内容（只读）</span>
					</button>
					<div class="p-3.5">
						{#if loadingContent}
							<p class="py-6 text-center text-[13px] font-normal text-m-muted">正在读取配置内容…</p>
						{:else if contentPreview}
							<pre
								class="max-h-[240px] overflow-auto rounded-xl bg-m-bg p-3 font-mono text-[12px] leading-[1.5] whitespace-pre-wrap break-all text-m-body select-text"
							>{contentPreview}</pre>
							<button
								data-slot="surface-button"
								type="button"
								class="mt-3 flex h-[48px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-blue-soft text-[16px] leading-[22px] font-medium text-m-blue-text transition-transform duration-150 active:scale-[0.98]"
								onclick={() => void copyTextHonestly(contentPreview, '已复制配置内容')}
							>
								<Copy size={16} strokeWidth={2} aria-hidden="true" />
								<span>复制内容</span>
							</button>
						{:else}
							<p class="py-6 text-center text-[13px] font-normal text-m-muted">
								暂无可展示的配置正文。
							</p>
						{/if}
					</div>
				</div>
			{/if}

			<button
				data-slot="surface-button"
				type="button"
				class="mt-3 flex h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98]"
				onclick={closeSheet}
			>
				取消
			</button>
		{/if}
	</Sheet.Content>
</Sheet.Root>
