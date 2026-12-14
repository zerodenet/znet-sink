<script lang="ts">
	import { Progress as ProgressPrimitive } from "bits-ui";
	import { cn, type WithoutChildrenOrChild } from "$lib/utils.js";

	let {
		ref = $bindable(null),
		class: className,
		indicatorClass,
		variant = "default",
		max = 100,
		value = 0,
		...restProps
	}: WithoutChildrenOrChild<ProgressPrimitive.RootProps> & {
		indicatorClass?: string;
		variant?: "default" | "mobile";
	} = $props();

	const pct = $derived(
		max > 0 ? Math.max(0, Math.min(100, ((value ?? 0) / max) * 100)) : 0,
	);
</script>

<ProgressPrimitive.Root
	bind:ref
	data-slot="progress"
	data-variant={variant}
	{value}
	{max}
	class={cn(
		"relative h-1.5 w-full overflow-hidden rounded-full",
		variant === "mobile" ? "bg-m-fill" : "bg-secondary",
		className
	)}
	{...restProps}
>
	<div
		data-slot="progress-indicator"
		class={cn(
			"h-full rounded-full transition-[width] duration-200 ease-out",
			variant === "mobile" ? "bg-m-blue" : "bg-primary",
			pct > 0 && "min-w-[8px]",
			indicatorClass
		)}
		style="width: {pct}%"
	></div>
</ProgressPrimitive.Root>
