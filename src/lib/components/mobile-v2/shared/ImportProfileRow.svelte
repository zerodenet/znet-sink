<script lang="ts">
	import { Layers, Plus } from '@lucide/svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
</script>

<button
	data-slot="surface-button"
	type="button"
	aria-label="导入配置"
	onclick={() => mobileNav.openProfileAddSheet('remote')}
	class="flex w-full items-center gap-2.5 rounded-[var(--m-r-card)] px-4 py-3.5 text-left transition-colors active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
>
	<span class="grid size-10 flex-none place-items-center rounded-[11px] bg-m-fill text-m-sub" aria-hidden="true">
		<Layers size={20} />
	</span>
	<span class="min-w-0 flex-1">
		<span class="block truncate text-[17px] leading-[22px] font-semibold tracking-[-0.015em] text-m-text">暂无配置</span>
		<span class="mt-1 block truncate text-[13px] leading-[18px] text-m-sub">订阅链接或本地文件</span>
	</span>
	<span class="flex h-8 flex-none items-center gap-1 rounded-full bg-m-accent-solid px-3 text-[14px] font-medium text-white">
		<Plus size={15} aria-hidden="true" />导入
	</span>
</button>
