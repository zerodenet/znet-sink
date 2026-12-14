<script lang="ts">
	import type { ProxyDnsPreference } from '$lib/types/domain';

	let { value = $bindable(), disabled, onchange }: {
		value: ProxyDnsPreference;
		disabled: boolean;
		onchange?: () => void;
	} = $props();
</script>

<select aria-label="DNS 来源" class="min-h-11 text-sm text-m-text" bind:value {disabled} {onchange}>
	<option value="auto">自动</option>
	<option value="use-client">客户端</option>
	<option value="use-profile">配置自带</option>
</select>
