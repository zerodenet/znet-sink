<script lang="ts">
	import { Check, ChevronLeft, FileText, FolderOpen } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';

	interface FileCandidate {
		name: string;
		meta: string;
		content?: string;
	}

	let pickedFile = $state<FileCandidate | null>(null);
	let selectedName = $state('');
	let preserveRules = $state(true);
	let preferProfileDns = $state(false);
	let importing = $state(false);
	let fileInputRef = $state<HTMLElement | null>(null);

	const candidates = $derived<FileCandidate[]>([
		...(pickedFile ? [pickedFile] : []),
		...mobileApp.importableFiles.filter((item) => item.name !== pickedFile?.name),
	]);

	const selectedFile = $derived(
		candidates.find((item) => item.name === selectedName) ?? candidates[0] ?? null,
	);

	const canImport = $derived(Boolean(selectedFile) && !importing);

	async function handleLocalFile(event: Event) {
		const input = event.currentTarget as HTMLInputElement | null;
		const file = input?.files?.[0];
		if (!file) return;
		try {
			const content = await file.text();
			const sizeKb = Math.max(1, Math.round(file.size / 1024));
			pickedFile = {
				name: file.name,
				meta: `${sizeKb} KB · 本机文件`,
				content,
			};
			selectedName = file.name;
		} catch {
			mobileApp.showToast('读取本机文件失败，请重试');
		} finally {
			if (input) input.value = '';
		}
	}

	async function handleImport() {
		if (!selectedFile || importing) return;
		importing = true;
		try {
			const content = selectedFile.content ?? `name: ${selectedFile.name}\n`;
			await mobileApp.importLocalConfig(content, selectedFile.name, {
				preserveRules,
				preferProfileDns,
			});
		} finally {
			importing = false;
		}
	}
</script>

<div class="flex min-h-0 flex-1 flex-col bg-m-bg">
	<header class="relative flex min-h-[56px] flex-none items-center justify-between bg-m-bg px-4 pt-2 pb-2.5">
		<button
			data-slot="surface-button"
			type="button"
			aria-label="返回"
			class="z-10 grid size-11 flex-none place-items-center rounded-full bg-m-card text-m-blue shadow-[0_1px_2px_rgba(0,0,0,0.05)] active:scale-95 m-dark:shadow-none m-dark:ring-1 m-dark:ring-m-edge m-orange:shadow-(--m-card-shadow) m-pink:shadow-(--m-card-shadow) m-lavender:shadow-(--m-card-shadow)"
			onclick={() => mobileNav.back()}
		>
			<ChevronLeft size={20} strokeWidth={1.75} aria-hidden="true" />
		</button>

		<h1 class="pointer-events-none absolute inset-x-16 truncate text-center text-[17px] leading-[1.25] font-semibold m-android:font-bold tracking-[-0.015em] text-m-text">
			从文件导入
		</h1>

		<button
			data-slot="surface-button"
			type="button"
			disabled={!canImport}
			class="z-10 flex min-h-11 min-w-11 items-center justify-center rounded-full px-3 text-[16px] font-semibold text-m-blue active:opacity-70 disabled:cursor-not-allowed disabled:opacity-45"
			onclick={() => void handleImport()}
		>
			{importing ? '导入中' : '导入'}
		</button>
	</header>

	<div class="min-h-0 flex-1 overflow-y-auto pt-1 pb-[max(28px,env(safe-area-inset-bottom,0px))]">
		{#if candidates.length > 0}
			<Card variant="mobile" class="mx-4 mb-3 rounded-2xl">
				{#each candidates as file (file.name)}
					{@const isSelected = selectedFile?.name === file.name}
					<button
						data-slot="surface-button"
						type="button"
						aria-pressed={isSelected}
						class="flex min-h-[58px] w-full items-center gap-3 border-b-[0.5px] border-m-line px-4 py-2.5 text-left last:border-b-0 transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={() => (selectedName = file.name)}
					>
						<span class="grid size-[34px] flex-none place-items-center rounded-xl bg-m-fill text-m-body" aria-hidden="true">
							<FileText size={18} strokeWidth={1.75} />
						</span>

						<span class="min-w-0 flex-1">
							<span class="block truncate text-[15px] leading-[1.35] font-medium tracking-[-0.01em] text-m-text">{file.name}</span>
							<span class="font-num tnum mt-0.5 block truncate text-[12px] leading-[1.45] font-normal text-m-muted">{file.meta}</span>
						</span>

						{#if isSelected}
							<Check size={18} strokeWidth={1.75} class="flex-none text-m-blue" aria-hidden="true" />
						{/if}
					</button>
				{/each}
			</Card>
		{:else}
			<Card variant="mobile" class="mx-4 mb-3 items-center rounded-2xl px-6 py-9 text-center">
				<span class="mb-3 grid size-12 place-items-center rounded-2xl bg-m-fill text-m-sub" aria-hidden="true">
					<FileText size={22} strokeWidth={1.75} />
				</span>
				<p class="text-[16px] leading-[1.35] font-semibold tracking-[-0.015em] text-m-text">尚未选择配置文件</p>
				<p class="mt-1.5 text-[12px] leading-[1.45] font-normal text-m-muted">
					点击下方按钮从本机选取 YAML、JSON 或纯文本配置。
				</p>
			</Card>
		{/if}

		<Card variant="mobile" class="mx-4 mb-3 rounded-2xl">
			<div class="flex min-h-[52px] items-center justify-between gap-3 border-b-[0.5px] border-m-line px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[15px] leading-[21px] font-normal text-m-text">保留配置自带分流规则</div>
					<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
						关闭则改用客户端默认规则
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="保留配置自带分流规则"
					bind:checked={preserveRules}
					disabled={importing}
				/>
			</div>
			<div class="flex min-h-[52px] items-center justify-between gap-3 px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[15px] leading-[21px] font-normal text-m-text">优先使用配置自带 DNS</div>
					<div class="mt-0.5 text-[12px] leading-[17px] font-normal text-m-muted">
						开启后优先使用配置里的 DNS
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="优先使用配置自带 DNS"
					bind:checked={preferProfileDns}
					disabled={importing}
				/>
			</div>
		</Card>

		<div class="mx-4 flex flex-col gap-2.5">
			<button
				data-slot="surface-button"
				type="button"
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-xl bg-m-card text-[16px] font-semibold text-m-blue shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98]"
				onclick={() => fileInputRef?.click()}
			>
				<FolderOpen size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>选择本机文件</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={!canImport}
				class="flex h-[50px] w-full items-center justify-center rounded-[14px] bg-m-accent-solid text-[16px] font-semibold m-android:font-bold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:opacity-45"
				onclick={() => void handleImport()}
			>
				{importing ? '正在导入…' : '确认导入'}
			</button>

			<Input
				bind:ref={fileInputRef}
				type="file"
				accept=".yaml,.yml,.json,.txt"
				aria-label="选择本机配置文件"
				onchange={handleLocalFile}
				class="sr-only"
			/>
		</div>

		<p class="px-7 pt-2.5 text-[12px] leading-[1.45] font-normal text-m-muted">
			支持 YAML、Zero JSON 与纯文本配置文件。
		</p>
	</div>
</div>
