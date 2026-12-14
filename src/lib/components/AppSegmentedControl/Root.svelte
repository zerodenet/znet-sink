<script lang="ts">
  import { ToggleGroup } from 'bits-ui';
  import type { Snippet } from 'svelte';
  import { cn } from '$lib/utils';

  type Props = Omit<
    ToggleGroup.RootProps,
    'type' | 'value' | 'onValueChange' | 'children' | 'child'
  > & {
    value?: string;
    onValueChange?: (value: string) => void;
    variant?: 'default' | 'mobile';
    compact?: boolean;
    children?: Snippet;
  };

  let {
    value = $bindable(''),
    onValueChange,
    variant = 'default',
    compact = false,
    disabled = false,
    class: className,
    children,
    ...restProps
  }: Props = $props();

  function handleValueChange(nextValue: string) {
    // Disallow unselecting the active segment in single-choice segmented controls.
    if (!nextValue) {
      return;
    }
    if (onValueChange) {
      // Controlled mode: let the parent decide whether to update `value` so rejected
      // async transitions (e.g. failed proxy mode switch) rebound cleanly.
      onValueChange(nextValue);
      return;
    }
    value = nextValue;
  }
</script>

<ToggleGroup.Root
  type="single"
  bind:value={() => value ?? '', () => {}}
  onValueChange={handleValueChange}
  {disabled}
  data-slot="segmented-root"
  data-variant={variant}
  class={cn(
    variant === 'mobile'
      ? compact
        ? 'inline-flex flex-none items-center rounded-[9px] bg-m-seg p-[2px]'
        : 'flex w-full items-center rounded-[12px] bg-m-seg p-[3px]'
      : 'znet-segmented-root',
    className,
  )}
  {...restProps}
>
  {@render children?.()}
</ToggleGroup.Root>

<style>
  :global([data-slot='segmented-root'].znet-segmented-root) {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 2px;
    border: 0;
    border-radius: var(--control-radius);
    background: var(--segment-bg);
    box-shadow: inset 0 0 0 1px var(--segment-border, transparent);
    flex-shrink: 0;
  }
</style>
