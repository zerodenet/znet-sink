<script lang="ts">
	import { Select as SelectPrimitive } from "bits-ui";
	import SelectPortal from "./select-portal.svelte";
	import SelectScrollUpButton from "./select-scroll-up-button.svelte";
	import SelectScrollDownButton from "./select-scroll-down-button.svelte";
	import { cn, type WithoutChild } from "$lib/utils.js";
	import type { ComponentProps } from "svelte";
	import type { WithoutChildrenOrChild } from "$lib/utils.js";
	import { MOBILE_MENU_SURFACE_CLASS } from "./mobile-menu";

	// Desktop default keeps the shadcn popover look. The mobile variant uses --m-* tokens, animates
	// from the trigger side without sliding, and lets touch scroll the list itself (no scroll arrows).
	const DESKTOP_CONTENT_CLASS =
		"border-border bg-popover text-popover-foreground text-xs data-open:animate-in data-closed:animate-out data-closed:fade-out-0 data-open:fade-in-0 data-closed:zoom-out-95 data-open:zoom-in-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 rounded-md border shadow-md duration-100 data-[side=inline-start]:slide-in-from-right-2 data-[side=inline-end]:slide-in-from-left-2";
	const MOBILE_CONTENT_CLASS = `${MOBILE_MENU_SURFACE_CLASS} origin-(--bits-floating-transform-origin) data-open:animate-in data-closed:animate-out data-open:fade-in-0 data-closed:fade-out-0 data-open:zoom-in-98 data-closed:zoom-out-98 duration-150 ease-out`;

	let {
		ref = $bindable(null),
		class: className,
		viewportClass,
		showScrollButtons = true,
		sideOffset = 4,
		collisionPadding = 8,
		portalProps,
		children,
		preventScroll = true,
		variant = "default",
		...restProps
	}: WithoutChild<SelectPrimitive.ContentProps> & {
		portalProps?: WithoutChildrenOrChild<ComponentProps<typeof SelectPortal>>;
		viewportClass?: string;
		showScrollButtons?: boolean;
		variant?: "default" | "mobile";
	} = $props();

	const scrollButtons = $derived(showScrollButtons && variant !== "mobile");
</script>

<SelectPortal {...portalProps}>
	<SelectPrimitive.Content
		bind:ref
		{sideOffset}
		{collisionPadding}
		{preventScroll}
		data-slot="select-content"
		data-variant={variant}
		class={cn(
			variant === "mobile" ? MOBILE_CONTENT_CLASS : DESKTOP_CONTENT_CLASS,
			"min-w-36 max-w-[calc(100vw-1rem)] max-h-[min(20rem,calc(100dvh-1rem),var(--bits-floating-available-height,20rem))] relative isolate z-[var(--layer-menu)] overflow-hidden",
			className
		)}
		{...restProps}
	>
		{#if scrollButtons}
			<SelectScrollUpButton />
		{/if}
		<SelectPrimitive.Viewport
			class={cn(
				"w-full min-h-0 min-w-(--bits-floating-anchor-width) max-h-72 scroll-my-1",
				variant === "mobile" && "overscroll-contain touch-pan-y",
				viewportClass
			)}
		>
			{@render children?.()}
		</SelectPrimitive.Viewport>
		{#if scrollButtons}
			<SelectScrollDownButton />
		{/if}
	</SelectPrimitive.Content>
</SelectPortal>
