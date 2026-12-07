<script lang="ts">
  import { diagnosticTools } from 'virtual:znet-product';
  let { desktop = false } = $props();
</script>

<div class="diag-panel" class:desktop>
  {#each diagnosticTools as tool (tool.id)}
    <div class="tool-slot"><tool.panel /></div>
  {/each}
</div>

<style>
  .desktop {
    padding: 0 14px 12px;
    overscroll-behavior: contain;
    --diagnostic-field-height: var(--control-height);
    --diagnostic-section-gap: 10px;
    --diagnostic-block-gap: 8px;
    --diagnostic-label-gap: 4px;
    --diagnostic-form-gap: 6px;
    --diagnostic-align: end;
    --diagnostic-route-columns: minmax(160px, 2fr) minmax(70px, .7fr) minmax(90px, 1fr) minmax(120px, 1.4fr) auto;
    --diagnostic-route-span: auto;
  }
  @media (max-width: 740px) {
    .desktop { --diagnostic-route-columns: repeat(2, minmax(0, 1fr)); }
  }
  .diag-panel { display: flex; flex-direction: column; flex: 1; overflow-y: auto; min-height: 0; }
  .tool-slot + .tool-slot { border-top: 1px solid var(--border); padding-top: var(--diagnostic-section-gap, 16px); }
</style>
