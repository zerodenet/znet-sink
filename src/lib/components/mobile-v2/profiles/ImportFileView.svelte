<script lang="ts">
	import { Check, FileText, FolderOpen } from '@lucide/svelte';
	import { Card } from '$lib/components/ui/card';
	import { Input } from '$lib/components/ui/input';
	import { Switch } from '$lib/components/ui/switch';
	import { MobileImportFileTooLarge, readMobileImportFile } from '$lib/features/mobile-v2/import-file';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';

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
	let readingFile = $state(false);
	let fileReadSequence = 0;
	let fileInputRef = $state<HTMLElement | null>(null);

	const candidates = $derived<FileCandidate[]>([
		...(pickedFile ? [pickedFile] : []),
		...mobileApp.importableFiles.filter((item) => item.name !== pickedFile?.name),
	]);

	const selectedFile = $derived(
		candidates.find((item) => item.name === selectedName) ?? candidates[0] ?? null,
	);

	const canImport = $derived(Boolean(selectedFile) && !importing && !readingFile);

	async function handleLocalFile(event: Event) {
		const input = event.currentTarget as HTMLInputElement | null;
		const file = input?.files?.[0];
		if (!file || importing) return;
		if (input) input.value = '';
		const sequence = ++fileReadSequence;
		readingFile = true;
		try {
			const { name, content, sizeKb } = await readMobileImportFile(file);
			if (sequence !== fileReadSequence) return;
			pickedFile = {
				name,
				meta: `${sizeKb} KB · 本机文件`,
				content,
			};
			selectedName = name;
		} catch (cause) {
			if (sequence !== fileReadSequence) return;
			mobileApp.showToast(cause instanceof MobileImportFileTooLarge
				? cause.message
				: '读取本机文件失败，请重试');
		} finally {
			if (sequence === fileReadSequence) readingFile = false;
		}
	}

	async function handleImport() {
		if (!selectedFile || !canImport) return;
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
	{#snippet importBtn()}
		<button
			data-slot="surface-button"
			type="button"
			disabled={!canImport}
			class="flex min-h-11 min-w-11 items-center justify-center rounded-full px-3 text-[16px] leading-[22px] font-medium text-m-blue-text active:opacity-70 disabled:cursor-not-allowed disabled:text-m-disabled-fg"
			onclick={() => void handleImport()}
		>
			{importing ? '导入中' : '导入'}
		</button>
	{/snippet}

	<MobileSubHeader title="从文件导入" right={importBtn} />

	<div class="min-h-0 flex-1 overflow-y-auto pt-2 pb-[max(28px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		{#if candidates.length > 0}
			<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3">
				{#each candidates as file (file.name)}
					{@const isSelected = selectedFile?.name === file.name}
					<button
						data-slot="surface-button"
						type="button"
						aria-pressed={isSelected}
						class="m-divider-row flex min-h-[60px] w-full items-center gap-3 px-4 py-2.5 text-left transition-opacity duration-150 active:bg-m-bg/60 active:opacity-75"
						onclick={() => (selectedName = file.name)}
					>
						<span class="grid size-[34px] flex-none place-items-center rounded-[10px] bg-m-fill text-m-body" aria-hidden="true">
							<FileText size={18} strokeWidth={1.75} />
						</span>

						<span class="min-w-0 flex-1">
							<span class="block truncate text-[16px] leading-[22px] font-medium text-m-text">{file.name}</span>
							<span class="font-num tnum block truncate text-[13px] leading-[18px] font-normal text-m-sub">{file.meta}</span>
						</span>

						{#if isSelected}
							<Check size={18} strokeWidth={1.75} class="flex-none text-m-blue" aria-hidden="true" />
						{/if}
					</button>
				{/each}
			</Card>
		{:else}
			<Card variant="mobile" class="mx-4 mb-3 items-center px-6 py-8 text-center">
				<span class="mb-3 grid size-12 place-items-center rounded-2xl bg-m-fill text-m-sub" aria-hidden="true">
					<FileText size={22} strokeWidth={1.75} />
				</span>
				<p class="text-[16px] leading-[22px] font-medium text-m-text">尚未选择配置文件</p>
				<p class="mt-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
					点击下方按钮从本机选取 YAML、JSON 或纯文本配置。
				</p>
			</Card>
		{/if}

		<Card variant="mobile" class="m-divider-list m-divider-inset-text mx-4 mb-3">
			<div class="m-divider-row flex min-h-[60px] items-center justify-between gap-3 px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal text-m-text">保留配置自带分流规则</div>
					<div class="text-[13px] leading-[18px] font-normal text-m-sub">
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
			<div class="m-divider-row flex min-h-[60px] items-center justify-between gap-3 px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal text-m-text">优先使用配置自带 DNS</div>
					<div class="text-[13px] leading-[18px] font-normal text-m-sub">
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

		<div class="mx-4 flex flex-col gap-3">
			<button
				data-slot="surface-button"
				type="button"
				class="flex h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-card text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98]"
				onclick={() => fileInputRef?.click()}
			>
				<FolderOpen size={18} strokeWidth={1.75} aria-hidden="true" />
				<span>选择本机文件</span>
			</button>

			<button
				data-slot="surface-button"
				type="button"
				disabled={!canImport}
				class="flex h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-accent-solid text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg"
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

		<p class="px-8 pt-2.5 text-[12px] leading-[17px] font-normal text-m-muted">
			支持 YAML、Zero JSON 与纯文本配置文件。
		</p>
	</div>
</div>
