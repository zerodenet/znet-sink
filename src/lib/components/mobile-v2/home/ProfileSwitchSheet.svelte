<script lang="ts">
	import { Check, Plus } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import * as Sheet from '$lib/components/ui/sheet';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { formatRelativeUpdated } from '$lib/features/mobile-v2/helpers';
</script>

<Sheet.Root
	open={true}
	onOpenChange={(open) => {
		if (!open) mobileNav.closeSheet();
	}}
>
	<Sheet.Content variant="mobile" title="切换配置">
		<Card variant="mobile" class="mb-3">
			{#if mobileApp.profiles.length > 0}
				{#each mobileApp.profiles as profile (profile.id)}
					<button
						data-slot="surface-button"
						type="button"
						aria-pressed={profile.active}
						onclick={() => void mobileApp.selectProfile(profile.id)}
						class="flex min-h-[52px] w-full items-center gap-2.5 border-b-[0.5px] border-m-line px-4 py-3 text-left transition-colors last:border-b-0 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					>
						<div class="min-w-0 flex-1">
							<div class="truncate text-[15px] leading-[1.35] font-semibold tracking-[-0.01em] text-m-text">
								{profile.name}
							</div>
							<div class="font-num tnum mt-0.5 truncate text-[12px] leading-[1.45] font-normal text-m-muted">
								{profile.kind === 'subscription' ? '订阅' : '本地'} · {profile.nodeCount} 个节点 · {formatRelativeUpdated(
									profile.updatedAtMs,
								)}
							</div>
						</div>
						{#if profile.active}
							<Check size={20} strokeWidth={2.4} class="flex-none text-m-blue" aria-hidden="true" />
						{/if}
					</button>
				{/each}
			{:else}
				<div class="px-4 py-6 text-center text-[14px] leading-[1.45] font-normal text-m-muted">
					暂无可用配置，请先导入订阅或本地文件。
				</div>
			{/if}
		</Card>

		<div class="flex gap-3">
			<button
				data-slot="surface-button"
				type="button"
				onclick={() => {
					mobileNav.openProfiles();
				}}
				class="flex h-[50px] flex-1 items-center justify-center gap-1.5 rounded-[14px] bg-m-card text-[16px] font-semibold text-m-text shadow-(--m-card-shadow) transition-transform active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				管理配置
			</button>

			<button
				data-slot="surface-button"
				type="button"
				onclick={() => {
					mobileNav.open('import');
				}}
				class="flex h-[50px] flex-1 items-center justify-center gap-1.5 rounded-[14px] bg-m-accent-solid text-[16px] font-semibold text-white transition-transform active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				<Plus size={16} strokeWidth={2.3} aria-hidden="true" />
				导入
			</button>
		</div>
	</Sheet.Content>
</Sheet.Root>
