<script lang="ts">
	import { Dialog as DialogPrimitive } from "bits-ui";
	import { cn, type WithoutChildrenOrChild } from "$lib/utils.js";
	import type { Snippet } from "svelte";

	let {
		ref = $bindable(null),
		class: className,
		variant = "default",
		title,
		onOpenAutoFocus,
		children,
		...restProps
	}: WithoutChildrenOrChild<DialogPrimitive.ContentProps> & {
		variant?: "default" | "mobile";
		title?: string;
		children: Snippet;
	} = $props();

	function handleOpenAutoFocus(event: Event) {
		if (onOpenAutoFocus) {
			onOpenAutoFocus(event);
			return;
		}
		if (variant === "mobile") {
			event.preventDefault();
			ref?.focus({ preventScroll: true });
		}
	}
</script>

<DialogPrimitive.Portal>
	<DialogPrimitive.Overlay
		data-slot="sheet-overlay"
		data-variant={variant}
		class={cn(
			"fixed inset-0 z-[var(--layer-dialog)] data-[state=open]:animate-in data-[state=open]:fade-in-0 data-[state=closed]:animate-out data-[state=closed]:fade-out-0 duration-150",
			variant === "mobile" ? "bg-m-scrim" : "bg-black/45"
		)}
	/>
	<DialogPrimitive.Content
		bind:ref
		data-slot="sheet-content"
		data-variant={variant}
		onOpenAutoFocus={handleOpenAutoFocus}
		class={cn(
			"fixed inset-x-0 bottom-0 z-[var(--layer-dialog)] mx-auto max-h-[84dvh] w-full max-w-[540px] overflow-y-auto rounded-t-[var(--m-r-sheet)] px-4 pt-2 pb-[max(16px,env(safe-area-inset-bottom,0px))] outline-none data-[state=open]:animate-in data-[state=open]:slide-in-from-bottom data-[state=closed]:animate-out data-[state=closed]:slide-out-to-bottom duration-200",
			variant === "mobile"
				? "motion-safe:will-change-transform bg-m-sheet text-m-text shadow-[0_-12px_40px_rgba(0,0,0,0.16)] m-dark:shadow-[0_-12px_40px_rgba(0,0,0,0.65),inset_0_1px_0_rgba(255,255,255,0.08)]"
				: "border-t border-border bg-background text-foreground shadow-lg",
			className
		)}
		{...restProps}
	>
		<div
			class={cn(
				"mx-auto mt-1 mb-3 h-[5px] w-9 rounded-full",
				variant === "mobile" ? "bg-m-dim" : "bg-muted-foreground/30"
			)}
			aria-hidden="true"
		></div>
		{#if title}
			<DialogPrimitive.Title
				class={cn(
					"mb-3 text-center text-[17px] leading-[22px] font-semibold tracking-[-0.015em]",
					variant === "mobile" ? "text-m-text" : "text-foreground"
				)}
			>
				{title}
			</DialogPrimitive.Title>
		{/if}
		{@render children()}
	</DialogPrimitive.Content>
</DialogPrimitive.Portal>
