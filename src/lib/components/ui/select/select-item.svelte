<script lang="ts">
	import { Select as SelectPrimitive } from "bits-ui";
	import { cn, type WithoutChild } from "$lib/utils.js";
	import CheckIcon from '@lucide/svelte/icons/check';
	import { MOBILE_MENU_CHECK_CLASS, MOBILE_MENU_ITEM_CLASS, MOBILE_MENU_SELECTED_CLASS } from "./mobile-menu";

	const DESKTOP_ITEM_CLASS =
		"focus:bg-accent focus:text-accent-foreground not-data-[variant=destructive]:focus:**:text-accent-foreground gap-2 rounded-sm py-1.5 pr-8 pl-2 text-xs focus:bg-accent data-highlighted:bg-accent data-highlighted:text-accent-foreground focus:text-accent-foreground";
	// Selected rows keep the soft accent while highlighted so the choice stays readable under a finger.
	const MOBILE_ITEM_CLASS = `${MOBILE_MENU_ITEM_CLASS} ${MOBILE_MENU_SELECTED_CLASS} gap-2`;

	let {
		ref = $bindable(null),
		class: className,
		value,
		label,
		children: childrenProp,
		variant = "default",
		...restProps
	}: WithoutChild<SelectPrimitive.ItemProps> & { variant?: "default" | "mobile" } = $props();
</script>

<SelectPrimitive.Item
	bind:ref
	{value}
	{label}
	data-slot="select-item"
	class={cn(
		variant === "mobile" ? MOBILE_ITEM_CLASS : DESKTOP_ITEM_CLASS,
		"[&_svg:not([class*='size-'])]:size-4 *:[span]:last:flex *:[span]:last:items-center *:[span]:last:gap-2 relative flex w-full cursor-default items-center outline-hidden select-none data-[disabled]:pointer-events-none data-[disabled]:opacity-45 [&_svg]:pointer-events-none [&_svg]:shrink-0",
		className
	)}
	{...restProps}
>
	{#snippet children({ selected, highlighted })}
		<span class={cn("absolute flex size-3.5 items-center justify-center", variant === "mobile" ? "end-3" : "end-2")}>
			{#if selected}
				<CheckIcon class={cn("cn-select-item-indicator-icon", variant === "mobile" && MOBILE_MENU_CHECK_CLASS)} />
			{/if}
		</span>
		{#if childrenProp}
			{@render childrenProp({ selected, highlighted })}
		{:else}
			{label || value}
		{/if}
	{/snippet}
</SelectPrimitive.Item>
