<script lang="ts">
  import type { ComponentProps } from 'svelte';
  import { List as BaseList } from '$lib/components/ui/tabs';
  import { cn } from '$lib/utils';

  type Surface = 'segment' | 'transparent';

  let {
    surface = 'segment',
    class: className,
    ...restProps
  }: ComponentProps<typeof BaseList> & { surface?: Surface } = $props();
</script>

<BaseList
  class={cn(
    'znet-tabs-list',
    surface === 'transparent' && 'znet-tabs-list-transparent',
    className,
  )}
  {...restProps}
/>

<style>
  :global(
    [data-slot='tabs-list'].znet-tabs-list:not(.znet-tabs-list-transparent)[data-variant='default']
  ) {
    background: var(--segment-bg);
    box-shadow: inset 0 0 0 1px var(--segment-border, transparent);
  }

  :global(
    [data-slot='tabs-list'].znet-tabs-list:not(.znet-tabs-list-transparent)[data-variant='default']
      [data-slot='tabs-trigger'].znet-tabs-trigger:is([data-state='active'], [data-active])
  ) {
    background: var(--segment-active-bg);
    color: var(--segment-active-fg, var(--foreground));
    font-weight: 600;
    box-shadow: var(--segment-active-shadow);
  }

  :global(
    [data-slot='tabs'][data-orientation='vertical']
      [data-slot='tabs-list'].znet-tabs-list-transparent[data-variant='default']
      [data-slot='tabs-trigger'].znet-tabs-trigger:is([data-state='active'], [data-active])
  ) {
    background: var(--accent);
    color: var(--accent-foreground);
    font-weight: 600;
    border-color: transparent;
    box-shadow: none;
  }
</style>
