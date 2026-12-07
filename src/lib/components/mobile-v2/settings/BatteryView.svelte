<script lang="ts">
	import { onMount } from 'svelte';
	import { Card } from '$lib/components/ui/card';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

	const STEPS = [
		{
			num: '1',
			title: '打开 Android 系统设置',
			desc: '进入「设置」→「应用」或「电池与性能 / 耗电管理」页面',
		},
		{
			num: '2',
			title: '找到 ZNet Sink 客户端',
			desc: '在全部应用列表中定位 ZNet Sink，进入应用电池设置',
		},
		{
			num: '3',
			title: '设为不优化 / 无限制',
			desc: '选择「不优化」或「允许后台高耗电 / 无限制」，避免锁屏休眠中断代理',
		},
	] as const;

	let opening = $state(false);
	let openingOem = $state(false);
	let openError = $state<string | null>(null);
	let openFeedback = $state<string | null>(null);

	const supported = $derived(Boolean(mobileApp.batteryOptimizationSupported ?? false));
	const ignoring = $derived(Boolean(mobileApp.ignoringBatteryOptimizations ?? false));
	const oemBatterySupported = $derived(Boolean(mobileApp.oemBatterySettingsSupported ?? false));
	const oemLabel = $derived(mobileApp.oemLabel ?? 'MIUI');

	onMount(() => {
		void mobileApp.refreshMobileSystemStatus();
		const handleReturn = () => {
			if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
			void mobileApp.refreshMobileSystemStatus();
		};
		window.addEventListener('focus', handleReturn);
		document.addEventListener('visibilitychange', handleReturn);
		return () => {
			window.removeEventListener('focus', handleReturn);
			document.removeEventListener('visibilitychange', handleReturn);
		};
	});

	async function handleOpenSettings() {
		if (!supported || opening) return;
		opening = true;
		openError = null;
		openFeedback = null;
		try {
			const opened = await mobileApp.openBatteryOptimizationSettings();
			if (!opened) {
				openError = mobileApp.lastActionError || '无法打开系统电池优化设置，请按下方步骤手动设置。';
			} else if (
				mobileApp.lastBatterySettingsTarget === 'system_battery' ||
				mobileApp.lastBatterySettingsTarget === 'app_details'
			) {
				openFeedback = '已打开系统电池/应用设置，请手动设为无限制';
			}
		} finally {
			opening = false;
		}
	}

	async function handleOpenOemBatterySettings() {
		if (!oemBatterySupported || openingOem) return;
		openingOem = true;
		openError = null;
		openFeedback = null;
		try {
			const opened = await mobileApp.openOemBatterySettings();
			if (!opened) {
				openError = mobileApp.lastActionError || '无法打开厂商省电策略页面，请按下方步骤手动设置。';
			} else if (mobileApp.lastBatterySettingsTarget === 'oem') {
				openFeedback = `已打开 ${oemLabel} 省电策略，请设为无限制。`;
			} else {
				openFeedback = '已打开系统电池/应用设置，请手动设为无限制';
			}
		} finally {
			openingOem = false;
		}
	}
</script>

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="电池优化" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		<Card variant="mobile" class="mx-4 mb-3 p-4">
			<div class="flex items-start gap-2.5">
				{#if ignoring}
					<span class="inline-flex h-[20px] flex-none items-center rounded-[6px] bg-[#E3F7E9] px-2 text-[11px] leading-none font-semibold text-[#1B7F3A] m-dark:bg-[#13331F] m-dark:text-m-green m-orange:bg-[#E4F3E9] m-orange:text-m-green m-pink:bg-[#E4F3EC] m-pink:text-m-green m-lavender:bg-[#E3F1EA] m-lavender:text-m-green">
						已忽略
					</span>
					<div class="min-w-0 flex-1">
						<div class="text-[14px] leading-[1.4] font-semibold text-m-text">
							电池优化状态：已忽略（后台保活已就绪）
						</div>
						<p class="mt-1 text-[12px] leading-[1.45] font-normal text-m-muted">
							系统已允许 ZNet Sink 跳过省电限制，锁屏或切换后台时不易被系统回收。
						</p>
					</div>
				{:else if supported}
					<span class="inline-flex h-[20px] flex-none items-center rounded-[6px] bg-[#FFE8BC] px-2 text-[11px] leading-none font-semibold text-[#8A5A00] m-dark:bg-[#3E2F16] m-dark:text-m-note-fg m-orange:bg-[#F3DFB5] m-orange:text-m-note-fg m-pink:bg-[#F3DFB5] m-pink:text-m-note-fg m-lavender:bg-[#F6E2CF] m-lavender:text-m-note-fg">
						未忽略
					</span>
					<div class="min-w-0 flex-1">
						<div class="text-[14px] leading-[1.4] font-semibold text-m-text">
							电池优化状态：未忽略（锁屏后可能被系统限制）
						</div>
						<p class="mt-1 text-[12px] leading-[1.45] font-normal text-m-muted">
							建议在系统弹窗中允许 ZNet Sink 忽略电池优化，返回本页后状态将自动刷新。
						</p>
					</div>
				{:else}
					<span class="inline-flex h-[20px] flex-none items-center rounded-[6px] bg-[#FFE8BC] px-2 text-[11px] leading-none font-semibold text-[#8A5A00] m-dark:bg-[#3E2F16] m-dark:text-m-note-fg m-orange:bg-[#F3DFB5] m-orange:text-m-note-fg m-pink:bg-[#F3DFB5] m-pink:text-m-note-fg m-lavender:bg-[#F6E2CF] m-lavender:text-m-note-fg">
						手动引导
					</span>
					<div class="min-w-0 flex-1">
						<div class="text-[14px] leading-[1.4] font-semibold text-m-text">
							电池优化状态：仅 Android 设备支持自动检测
						</div>
						<p class="mt-1 text-[12px] leading-[1.45] font-normal text-m-muted">
							当前环境不支持直接拉起 Android 系统电池设置，请在 Android 设备中按下方步骤手动配置。
						</p>
					</div>
				{/if}
			</div>

			{#if supported}
				<button
					data-slot="surface-button"
					type="button"
					disabled={opening}
					class="mt-3.5 flex min-h-[48px] w-full items-center justify-center rounded-2xl bg-m-accent-solid px-4 text-[15px] leading-[1.3] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={() => void handleOpenSettings()}
				>
					{opening
						? '正在打开系统设置…'
						: ignoring
							? '查看系统电池设置'
							: '前往系统开启电池豁免'}
				</button>
				{#if oemBatterySupported}
					<button
						data-slot="surface-button"
						type="button"
						disabled={openingOem}
						class="mt-2.5 flex min-h-[44px] w-full items-center justify-center rounded-2xl bg-m-blue-soft px-4 text-[14px] leading-[1.3] font-semibold text-m-blue transition-opacity duration-150 active:opacity-75 disabled:cursor-not-allowed disabled:opacity-45 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => void handleOpenOemBatterySettings()}
					>
						{openingOem ? '正在打开省电策略…' : `打开 ${oemLabel} 省电策略（设为无限制）`}
					</button>
				{/if}
				{#if openFeedback}
					<p class="mt-2 rounded-xl bg-m-blue-soft px-3 py-2 text-[12px] leading-[1.45] font-medium text-m-blue" role="status">
						{openFeedback}
					</p>
				{/if}
				{#if openError}
					<p class="mt-2 text-[12px] leading-[1.45] font-medium text-m-red" role="alert">
						{openError}
					</p>
				{/if}
			{/if}
		</Card>

		<div class="shrink-0 px-7 pt-1 pb-1.5 text-[13px] leading-[1.3] font-medium tracking-[0.01em] text-m-muted">
			手动操作步骤（MIUI / ColorOS / HarmonyOS 补充）
		</div>
		<Card variant="mobile" class="mx-4 mb-3">
			{#each STEPS as step (step.num)}
				<div class="flex min-h-[56px] items-start gap-3 border-b-[0.5px] border-m-line px-4 py-3 last:border-b-0">
					<div
						class="font-num tnum grid size-7 flex-none place-items-center rounded-full bg-m-accent-solid text-[14px] leading-none font-semibold text-white"
						aria-hidden="true"
					>
						{step.num}
					</div>
					<div class="min-w-0 flex-1">
						<div class="text-[15px] leading-[1.35] font-medium tracking-[-0.01em] text-m-text">
							{step.title}
						</div>
						<p class="mt-0.5 text-[12px] leading-[1.45] font-normal text-m-muted">{step.desc}</p>
					</div>
				</div>
			{/each}
		</Card>

		<p class="shrink-0 px-7 text-[12px] leading-[1.45] font-normal text-m-muted">
			不同品牌 Android 菜单名称略有差异，常见路径为：设置 → 应用管理 → ZNet Sink → 电池 → 不受限制。
		</p>
	</div>
</div>
