<script lang="ts">
	import { Tooltip as TooltipPrimitive } from "bits-ui";
	import { cn } from "$lib/utils.js";
	import type { WithoutChildrenOrChild } from "$lib/utils.js";
	import TooltipPortal from "./tooltip-portal.svelte";
	import type { ComponentProps, Snippet } from "svelte";

	const uid = $props.id();
	let {
		id = uid,
		ref = $bindable(null),
		class: className,
		sideOffset = 6,
		collisionPadding = 8,
		side = "top",
		children,
		arrowClasses,
		portalProps,
		...restProps
	}: WithoutChildrenOrChild<TooltipPrimitive.ContentProps> & {
		children: Snippet;
		arrowClasses?: string;
		portalProps?: WithoutChildrenOrChild<ComponentProps<typeof TooltipPortal>>;
	} = $props();
</script>

<TooltipPortal {...portalProps}>
	<TooltipPrimitive.Content
		{id}
		bind:ref
		data-slot="tooltip-content"
		{sideOffset}
		{side}
		{collisionPadding}
		class={cn(
			"data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 data-[state=delayed-open]:animate-in data-[state=delayed-open]:fade-in-0 data-[state=delayed-open]:zoom-in-95 data-closed:animate-out data-closed:fade-out-0 data-closed:zoom-out-95 data-[side=bottom]:slide-in-from-top-2 data-[side=left]:slide-in-from-right-2 data-[side=right]:slide-in-from-left-2 data-[side=top]:slide-in-from-bottom-2 inline-flex items-center gap-1.5 rounded-md px-3 py-1.5 text-xs has-data-[slot=kbd]:pr-1.5 **:data-[slot=kbd]:relative **:data-[slot=kbd]:isolate **:data-[slot=kbd]:z-50 **:data-[slot=kbd]:rounded-sm z-[var(--layer-menu)] w-fit max-w-[min(24rem,calc(100vw-1rem))] max-h-[min(24rem,calc(100vh-1rem))] overflow-y-auto whitespace-pre-wrap [overflow-wrap:anywhere] select-text origin-(--bits-tooltip-content-transform-origin) border border-border bg-popover text-popover-foreground shadow-md",
			className
		)}
		{...restProps}
	>
		{#snippet child({ props, wrapperProps })}
			<div {...wrapperProps}>
				<!-- bits-ui 2.19 omits these attributes from the floating content props. -->
				<div {...props} {id} role="tooltip">
					{@render children?.()}
					<TooltipPrimitive.Arrow>
						{#snippet child({ props })}
							<div {...props}>
								<div
									class={cn("size-2.5 translate-y-[calc(-50%_-_2px)] rotate-45 rounded-[2px] bg-popover fill-popover", arrowClasses)}
									data-side={props["data-side"]}
								></div>
							</div>
						{/snippet}
					</TooltipPrimitive.Arrow>
				</div>
			</div>
		{/snippet}
	</TooltipPrimitive.Content>
</TooltipPortal>
