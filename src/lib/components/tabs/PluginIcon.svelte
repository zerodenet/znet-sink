<script lang="ts">
  import { Puzzle } from '@lucide/svelte';
  let { png, size = 38 }: { png?: string; size?: number } = $props();
</script>

<span class="plugin-icon" aria-hidden="true" style:width={size + 'px'} style:height={size + 'px'}>
  {#if png}
    <img src={'data:image/png;base64,' + png} width={size} height={size} alt="" />
  {:else}
    <Puzzle size={Math.round(size * .53)} />
  {/if}
</span>
<style>
  span:has(img) { border: 0; background: transparent; }
  img { border-radius: 24%; }
</style>
