<script lang="ts">
  import { ToggleGroup } from 'bits-ui';
  import type { Snippet } from 'svelte';
  import { cn } from '$lib/utils';

  type Size = 'default' | 'icon' | 'comfortable' | 'mobile' | 'mobile-compact';

  type Props = Omit<ToggleGroup.ItemProps, 'children' | 'child'> & {
    size?: Size;
    activeTextClass?: string;
    children?: Snippet;
  };

  let {
    value,
    size = 'default',
    activeTextClass,
    class: className,
    children,
    ...restProps
  }: Props = $props();

  const isMobile = $derived(size === 'mobile' || size === 'mobile-compact');
  const mobileActiveText = $derived(activeTextClass ?? 'data-[state=on]:text-m-blue-text');
</script>

<ToggleGroup.Item
  {value}
  data-slot="segmented-item"
  data-mobile-compact={isMobile ? '' : undefined}
  class={cn(
    size === 'mobile'
      ? [
          'relative inline-flex h-[38px] min-w-0 flex-1 items-center justify-center rounded-[9px] bg-transparent px-2 text-[15px] leading-[20px] font-normal text-m-body whitespace-nowrap shadow-none outline-none after:absolute after:-inset-y-1.5 after:inset-x-0 focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue disabled:pointer-events-none disabled:opacity-45 data-[state=off]:bg-transparent data-[state=off]:text-m-body data-[state=off]:shadow-none data-[state=on]:bg-m-seg-active data-[state=on]:font-medium data-[state=on]:shadow-[0_1px_2.5px_rgba(0,0,0,0.08),0_0.5px_1px_rgba(0,0,0,0.04)] m-dark:data-[state=on]:shadow-[0_1px_3px_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.08)]',
          mobileActiveText,
        ]
      : size === 'mobile-compact'
        ? [
            'relative inline-flex h-[28px] min-w-[44px] items-center justify-center rounded-[7px] bg-transparent px-3 text-[13px] leading-[18px] font-normal text-m-body whitespace-nowrap shadow-none outline-none after:absolute after:-inset-y-2 after:inset-x-0 focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue disabled:pointer-events-none disabled:opacity-45 data-[state=off]:bg-transparent data-[state=off]:text-m-body data-[state=off]:shadow-none data-[state=on]:bg-m-seg-active data-[state=on]:font-medium data-[state=on]:shadow-[0_1px_2px_rgba(0,0,0,0.12)] m-dark:data-[state=on]:shadow-[0_1px_2px_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.08)]',
            mobileActiveText,
          ]
        : [
            'znet-segmented-item',
            size === 'icon' && 'znet-segmented-item-icon',
            size === 'comfortable' && 'znet-segmented-item-comfortable',
          ],
    className,
  )}
  {...restProps}
>
  {@render children?.()}
</ToggleGroup.Item>

<style>
  :global([data-slot='segmented-item'].znet-segmented-item) {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 6px;
    min-width: 0;
    height: var(--control-height-compact);
    padding: 0 10px;
    border: 0;
    border-radius: 5px;
    background: transparent;
    color: var(--muted-foreground);
    font: inherit;
    font-size: 11.5px;
    font-weight: 500;
    line-height: 1;
    white-space: nowrap;
    cursor: pointer;
    transition:
      background 0.12s ease,
      color 0.12s ease,
      box-shadow 0.12s ease;
  }

  :global([data-slot='segmented-item'].znet-segmented-item:hover:not(:disabled):not([data-state='on'])) {
    background: var(--segment-hover-bg, transparent);
    color: var(--foreground);
  }

  :global([data-slot='segmented-item'].znet-segmented-item[data-state='on']) {
    background: var(--segment-active-bg);
    color: var(--segment-active-fg, var(--foreground));
    font-weight: 600;
    box-shadow: var(--segment-active-shadow);
  }

  :global([data-slot='segmented-item'].znet-segmented-item:focus-visible) {
    outline: 2px solid var(--ring);
    outline-offset: 1px;
  }

  :global([data-slot='segmented-item'].znet-segmented-item:disabled) {
    opacity: 0.45;
    cursor: not-allowed;
  }

  :global([data-slot='segmented-item'].znet-segmented-item-icon) {
    width: var(--control-height-compact);
    padding: 0;
  }

  :global([data-slot='segmented-item'].znet-segmented-item-comfortable) {
    height: 36px;
    padding: 0 12px;
    border-radius: 6px;
  }
</style>
