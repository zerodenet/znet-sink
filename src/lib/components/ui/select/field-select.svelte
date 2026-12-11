<script lang="ts">
  import type { ComponentProps } from 'svelte';
  import * as Select from './index';
  import { cn } from '$lib/utils.js';
  import FlaggedText from '$lib/components/FlaggedText.svelte';

  let {
    value = $bindable(''),
    options,
    onValueChange,
    disabled = false,
    placeholder = '请选择',
    variant = 'default',
    class: className,
    ...triggerProps
  }: Omit<ComponentProps<typeof Select.Trigger>, 'children' | 'value' | 'disabled'> & {
    value?: string;
    options: readonly { value: string; label: string; disabled?: boolean }[];
    onValueChange?: (value: string) => void;
    disabled?: boolean;
    placeholder?: string;
    /** `mobile` renders the floating list with Mobile v2 tokens; the trigger keeps field styling. */
    variant?: 'default' | 'mobile';
  } = $props();
</script>

<Select.Root type="single" bind:value {onValueChange} {disabled}>
  <Select.Trigger class={cn('w-full min-w-0', className)} {...triggerProps}>
    <span class="min-w-0 truncate"><FlaggedText text={options.find((option) => option.value === value)?.label ?? placeholder} /></span>
  </Select.Trigger>
  <!-- A full-width field owns its menu width on mobile, so the list lines up with the field edges. -->
  <Select.Content {variant} class={variant === 'mobile' ? 'w-(--bits-floating-anchor-width)' : undefined}>
    {#each options as option (option.value)}
      <Select.Item value={option.value} label={option.label} disabled={option.disabled} {variant}>
        <FlaggedText text={option.label} />
      </Select.Item>
    {/each}
  </Select.Content>
</Select.Root>
