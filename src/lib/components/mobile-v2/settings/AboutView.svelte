<script lang="ts">
	import { detectKernelVersion } from '$lib/services/kernel-version';
	import { getMobilePlatformSnapshot } from '$lib/features/mobile/runtime';
	import { inspectAndroidKernel, kernelProbeLabel } from '$lib/features/mobile/android-kernel';
	import { onMount } from 'svelte';
	import { getName, getVersion } from '@tauri-apps/api/app';
	import { ArrowUpRight, Cpu, Scale, Star } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Switch } from '$lib/components/ui/switch';
	import { openExternalUrl } from '$lib/services/platform';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const CLIENT_REPO_URL = 'https://github.com/zerodenet/znet-sink';
	const CORE_REPO_URL = 'https://github.com/zerodenet/core';
	const OFFICIAL_WEBSITE = 'zerodenet.org';

	const isTauriRuntime =
		typeof window !== 'undefined' &&
		Boolean((window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__);

	let appName = $state('ZNet Sink');
	let bundledVersion = $state<string | null>(null);
	let resolvedVersion = $state<string | null>(null);

	onMount(() => {
		let cancelled = false;
		if (isTauriRuntime) {
			void getMobilePlatformSnapshot().then(async (platform) => {
				if (cancelled || platform.platform !== 'android') return;
				const probe = await inspectAndroidKernel(detectKernelVersion);
				if (!cancelled) bundledVersion = probe.version ?? kernelProbeLabel[probe.state];
			}).catch(() => { /* Leave the runtime version as a fallback. */ });
		}
		void Promise.allSettled([getName(), getVersion()]).then(([nameRes, verRes]) => {
			if (cancelled) return;
			if (nameRes.status === 'fulfilled' && nameRes.value.trim()) {
				appName = nameRes.value.trim();
			}
			if (verRes.status === 'fulfilled' && verRes.value.trim()) {
				resolvedVersion = verRes.value.trim();
			}
		});
		return () => {
			cancelled = true;
		};
	});

	const versionDisplay = $derived.by(() => {
		const raw = (resolvedVersion ?? mobileApp.appVersion ?? '').trim();
		if (!raw) return '—';
		return raw.startsWith('v') ? raw : `v${raw}`;
	});

	const coreVersionDisplay = $derived.by(() => {
		if (bundledVersion) return bundledVersion;
		const raw = (mobileApp.coreVersion ?? '').trim();
		if (!raw || raw === '未知' || raw === '内核未接入') return '版本未知';
		return raw;
	});

	async function handleOpenExternalLink(url: string) {
		try {
			await openExternalUrl(url);
		} catch {
			mobileApp.showToast('无法打开外部链接，请在浏览器中手动访问');
		}
	}
</script>

{#snippet starRowContent()}
	<span
		class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-[#F59E0B]/[0.12] text-m-amber-text m-dark:bg-[#FBBF24]/[0.15]"
		aria-hidden="true"
	>
		<Star size={18} strokeWidth={1.75} fill="currentColor" />
	</span>
	<span class="min-w-0 flex-1">
		<span class="block text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
			支持
		</span>
		<span class="mt-0.5 block truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			觉得不错，Star 一下！
		</span>
	</span>
	<ArrowUpRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
{/snippet}

{#snippet clientRepoRowContent()}
	<span
		class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-fill text-m-body"
		aria-hidden="true"
	>
		<svg viewBox="0 0 24 24" class="size-[18px] fill-current" aria-hidden="true">
			<path
				d="M12 .297c-6.63 0-12 5.373-12 12 0 5.303 3.438 9.8 8.205 11.385.6.113.82-.258.82-.577 0-.285-.01-1.04-.015-2.04-3.338.724-4.042-1.61-4.042-1.61C4.422 18.07 3.633 17.7 3.633 17.7c-1.087-.744.084-.729.084-.729 1.205.084 1.838 1.236 1.838 1.236 1.07 1.835 2.809 1.305 3.495.998.108-.776.417-1.305.76-1.605-2.665-.3-5.466-1.332-5.466-5.93 0-1.31.465-2.38 1.235-3.22-.135-.303-.54-1.523.105-3.176 0 0 1.005-.322 3.3 1.23.96-.267 1.98-.399 3-.405 1.02.006 2.04.138 3 .405 2.28-1.552 3.285-1.23 3.285-1.23.645 1.653.24 2.873.12 3.176.765.84 1.23 1.91 1.23 3.22 0 4.61-2.805 5.625-5.475 5.92.42.36.81 1.096.81 2.22 0 1.606-.015 2.896-.015 3.286 0 .315.21.69.825.57C20.565 22.092 24 17.592 24 12.297c0-6.627-5.373-12-12-12"
			/>
		</svg>
	</span>
	<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
		项目源码
	</span>
	<span class="ml-auto inline-flex min-w-0 items-center justify-end gap-1 font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
		<span class="truncate">zerodenet/znet-sink</span>
		<ArrowUpRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
	</span>
{/snippet}

{#snippet coreRepoRowContent()}
	<span
		class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-fill text-m-body"
		aria-hidden="true"
	>
		<Cpu size={18} strokeWidth={1.75} />
	</span>
	<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
		内核源码
	</span>
	<span class="ml-auto inline-flex min-w-0 items-center justify-end gap-1 font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
		<span class="truncate">zerodenet/core</span>
		<ArrowUpRight size={16} strokeWidth={2} class="flex-none text-m-dim" aria-hidden="true" />
	</span>
{/snippet}

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="关于我们" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(32px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<!-- Hero -->
		<div class="flex flex-col items-center px-6 pt-6 pb-4 text-center">
			<img
				src="/app-icon-bg.png"
				alt={appName}
				class="size-[80px] rounded-full object-contain m-dark:ring-1 m-dark:ring-m-edge"
			/>
			<div class="mt-3 text-[22px] leading-[28px] font-semibold tracking-normal text-m-text">
				{appName}
			</div>
			<div class="mt-1 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
				零域网络代理客户端
			</div>
		</div>

		<!-- 应用信息 -->
		<div class="shrink-0 px-8 pt-3 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			应用信息
		</div>
		<Card variant="mobile" class="m-divider-list mx-4 mb-0">
			<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4 py-3">
				<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">版本号</span>
				<span class="min-w-0 truncate text-right font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
					{versionDisplay}
				</span>
			</div>
			<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4 py-3">
				<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">Zero Core</span>
				<span class="min-w-0 truncate text-right font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
					{coreVersionDisplay}
				</span>
			</div>
			<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4 py-3">
				<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">官网地址</span>
				<span class="min-w-0 truncate text-right font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
					{OFFICIAL_WEBSITE}
				</span>
			</div>
		</Card>

		<!-- 开源与支持 -->
		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			开源与支持
		</div>
		<Card variant="mobile" class="m-divider-list mx-4 mb-0">
			{#if isTauriRuntime}
				<button
					data-slot="surface-button"
					type="button"
					class="m-divider-row m-divider-inset-icon flex min-h-[56px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => void handleOpenExternalLink(CLIENT_REPO_URL)}
				>
					{@render starRowContent()}
				</button>

				<button
					data-slot="surface-button"
					type="button"
					class="m-divider-row m-divider-inset-icon flex min-h-[52px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => void handleOpenExternalLink(CLIENT_REPO_URL)}
				>
					{@render clientRepoRowContent()}
				</button>

				<button
					data-slot="surface-button"
					type="button"
					class="m-divider-row m-divider-inset-icon flex min-h-[52px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					onclick={() => void handleOpenExternalLink(CORE_REPO_URL)}
				>
					{@render coreRepoRowContent()}
				</button>
			{:else}
				<a
					href={CLIENT_REPO_URL}
					target="_blank"
					rel="noopener noreferrer"
					class="m-divider-row m-divider-inset-icon flex min-h-[56px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				>
					{@render starRowContent()}
				</a>

				<a
					href={CLIENT_REPO_URL}
					target="_blank"
					rel="noopener noreferrer"
					class="m-divider-row m-divider-inset-icon flex min-h-[52px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				>
					{@render clientRepoRowContent()}
				</a>

				<a
					href={CORE_REPO_URL}
					target="_blank"
					rel="noopener noreferrer"
					class="m-divider-row m-divider-inset-icon flex min-h-[52px] w-full items-center gap-3 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				>
					{@render coreRepoRowContent()}
				</a>
			{/if}

			<div class="m-divider-row m-divider-inset-icon flex min-h-[52px] items-center gap-3 px-4 py-2.5">
				<span
					class="grid size-[30px] flex-none place-items-center rounded-[var(--m-r-tile)] bg-m-fill text-m-body"
					aria-hidden="true"
				>
					<Scale size={18} strokeWidth={1.75} />
				</span>
				<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
					开源许可
				</span>
				<span class="ml-auto flex-none text-right font-num tnum text-[15px] leading-[20px] font-normal text-m-sub">
					MPL-2.0
				</span>
			</div>
		</Card>

		{#if import.meta.env.DEV}
			<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
				开发预览（仅开发版可见）
			</div>
			<Card variant="mobile" class="mx-4 mb-0">
				<div class="flex min-h-[56px] items-center gap-3 px-4 py-2.5">
					<div class="min-w-0 flex-1">
						<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">交互演示数据</div>
						<div class="mt-0.5 truncate font-num tnum text-[13px] leading-[18px] font-normal text-m-muted">
							get-gate-pro · 24 节点 · 42 连接
						</div>
					</div>
					<Switch
						size="ios"
						aria-label="交互演示数据"
						checked={mobileApp.devDemoEnabled}
						onCheckedChange={(v) => mobileApp.setDemoMode(v)}
					/>
				</div>
			</Card>
		{/if}

		<p class="mt-6 px-6 text-center text-[12px] leading-[16px] font-normal text-m-muted">
			© {new Date().getFullYear()} ZeroDenet. All rights reserved.
		</p>
	</div>
</div>
