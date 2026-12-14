<script lang="ts">
	import { Switch as SwitchPrimitive } from "bits-ui";
	import { cn, type WithoutChildrenOrChild } from "$lib/utils.js";

	let {
		ref = $bindable(null),
		class: className,
		checked = $bindable(false),
		size = "default",
		...restProps
	}: WithoutChildrenOrChild<SwitchPrimitive.RootProps> & {
		size?: "sm" | "default" | "ios";
	} = $props();
</script>

<SwitchPrimitive.Root
	bind:ref
	bind:checked
	data-slot="switch"
	data-size={size}
	class={cn(
		"focus-visible:border-ring focus-visible:ring-ring/30 aria-invalid:ring-destructive/20 dark:aria-invalid:ring-destructive/40 aria-invalid:border-destructive shrink-0 rounded-full focus-visible:ring-3 aria-invalid:ring-3 peer group/switch relative inline-flex items-center transition-[background-color,border-color,box-shadow] outline-none after:absolute after:-inset-x-3 after:-inset-y-2 data-disabled:cursor-not-allowed data-disabled:opacity-45",
		size === "ios"
			? "!h-[31px] !min-h-[31px] !w-[51px] !min-w-[51px] border-0 p-[2px] data-[state=checked]:bg-m-accent-solid data-[state=unchecked]:bg-m-switch-off"
			: "data-[state=checked]:bg-success data-[state=unchecked]:bg-input border border-foreground/10 shadow-inner p-px data-[size=default]:h-5 data-[size=default]:w-9 data-[size=sm]:h-4 data-[size=sm]:w-7",
		className
	)}
	{...restProps}
>
	<SwitchPrimitive.Thumb
		data-slot="switch-thumb"
		class={cn(
			"bg-white rounded-full pointer-events-none block ring-0 transition-transform",
			size === "ios"
				? "size-[27px] shadow-[0_2px_6px_rgba(0,0,0,0.18),0_1px_1px_rgba(0,0,0,0.06)] m-dark:shadow-[0_2px_6px_rgba(0,0,0,0.5),0_0_0_0.5px_rgba(255,255,255,0.06)] data-[state=checked]:translate-x-5 data-[state=unchecked]:translate-x-0"
				: "shadow-sm group-data-[size=default]/switch:size-4 group-data-[size=sm]/switch:size-3 data-[state=checked]:group-data-[size=default]/switch:translate-x-4 data-[state=checked]:group-data-[size=sm]/switch:translate-x-3 data-[state=unchecked]:translate-x-0 rtl:data-[state=checked]:-translate-x-full"
		)}
	/>
</SwitchPrimitive.Root>
