<script lang="ts">
  import { Waypoints } from '@lucide/svelte';

  let {
    size = 20,
    strokeWidth,
  }: {
    size?: number;
    strokeWidth?: number;
  } = $props();

  const resolvedStroke = $derived(strokeWidth ?? (size <= 16 ? 2 : 1.75));
</script>

<Waypoints {size} strokeWidth={resolvedStroke} aria-hidden="true" />
