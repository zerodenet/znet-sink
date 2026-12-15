<script lang="ts">
	import * as Select from '$lib/components/ui/select';
	import type { ProxyDnsPreference } from '$lib/types/domain';

	const options = [
		{ value: 'auto', label: '自动' },
		{ value: 'use-client', label: '客户端' },
		{ value: 'use-profile', label: '配置自带' },
	] as const satisfies readonly { value: ProxyDnsPreference; label: string }[];

	let { value = $bindable(), disabled, onchange }: {
		value: ProxyDnsPreference;
		disabled: boolean;
		onchange?: () => void;
	} = $props();

	function change(next: string) {
		const option = options.find((item) => item.value === next);
		if (disabled || !option || option.value === value) return;
		value = option.value;
		onchange?.();
	}
</script>

<Select.Root type="single" {value} {disabled} onValueChange={change}>
	<Select.Trigger
		aria-label="DNS 来源"
		class="min-h-11 shrink-0 border-0 bg-transparent px-1 text-sm text-m-text shadow-none [&_svg]:text-m-dim"
	>
		{options.find((item) => item.value === value)?.label}
	</Select.Trigger>
	<Select.Content variant="mobile" align="end">
		{#each options as option (option.value)}
			<Select.Item value={option.value} label={option.label} variant="mobile" />
		{/each}
	</Select.Content>
</Select.Root>
