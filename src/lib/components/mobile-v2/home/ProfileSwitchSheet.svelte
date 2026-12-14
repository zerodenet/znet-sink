<script lang="ts">
	import { Check, Plus } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import * as Sheet from '$lib/components/ui/sheet';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import ProfileAvatar from '../shared/ProfileAvatar.svelte';
	import { formatRelativeUpdated } from '$lib/features/mobile-v2/helpers';
</script>

<Sheet.Root
	open={true}
	onOpenChange={(open) => {
		if (!open) mobileNav.closeSheet();
	}}
>
	<Sheet.Content variant="mobile" title="切换配置">
		<Card variant="mobile" class="m-divider-list m-divider-inset-icon mb-3 rounded-[var(--m-r-card-sheet)]">
			{#if mobileApp.profiles.length > 0}
				{#each mobileApp.profiles as profile (profile.id)}
					<button
						data-slot="surface-button"
						type="button"
						disabled={mobileApp.isSwitchingProfile}
						aria-busy={mobileApp.isSwitchingProfile}
						aria-pressed={profile.active}
						onclick={() => void mobileApp.selectProfile(profile.id)}
						class="m-divider-row flex min-h-[60px] w-full items-center gap-2.5 px-4 py-2.5 text-left transition-colors active:bg-m-bg/60 disabled:cursor-not-allowed disabled:opacity-50 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					>
						<ProfileAvatar {profile} size="sm" />
						<div class="min-w-0 flex-1">
							<div class="truncate text-[16px] leading-[22px] font-medium text-m-text">
								{profile.name}
							</div>
							<div class="font-num tnum truncate text-[13px] leading-[18px] font-normal text-m-sub">
								{profile.kind === 'subscription' ? '订阅' : '本地'} · {profile.nodeCount} 个节点 · {formatRelativeUpdated(
									profile.updatedAtMs,
								)}
							</div>
						</div>
						{#if profile.active}
							<Check size={20} strokeWidth={2} class="flex-none text-m-blue" aria-hidden="true" />
						{/if}
					</button>
				{/each}
			{:else}
				<div class="px-4 py-6 text-center text-[14px] leading-[20px] font-normal text-m-muted">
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
				class="flex h-[50px] flex-1 items-center justify-center gap-1.5 rounded-[14px] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				管理配置
			</button>

			<button
				data-slot="surface-button"
				type="button"
				onclick={() => {
					mobileNav.open('import');
				}}
				class="flex h-[50px] flex-1 items-center justify-center gap-1.5 rounded-[14px] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
			>
				<Plus size={16} strokeWidth={2} aria-hidden="true" />
				导入
			</button>
		</div>
	</Sheet.Content>
</Sheet.Root>
