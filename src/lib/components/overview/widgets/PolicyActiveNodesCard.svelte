<script lang="ts">
  import { ChevronRight } from '@lucide/svelte';
  import FlaggedText from '$lib/components/FlaggedText.svelte';
  import { passiveRelayStateLabel, type OverviewModel } from '../model';

  let {
    model,
    onOpenPolicies,
  }: {
    model: OverviewModel;
    onOpenPolicies?: () => void;
  } = $props();

  const visibleGroups = $derived(model.groups.slice(0, 6));
  const alertByGroup = $derived(
    new Map(model.passiveRelayAlerts.map((alert) => [alert.policyTag, alert])),
  );
</script>

<section class="policy-list-card" aria-label="策略组当前节点">
  <header class="card-head">
    <span class="card-title">策略组当前节点</span>
    {#if onOpenPolicies}
      <button data-slot="surface-button" type="button" class="card-action" onclick={onOpenPolicies}>
        {model.groups.length > 0 ? `切换 (${model.groups.length})` : '管理'}<ChevronRight size={12} />
      </button>
    {/if}
  </header>

  {#if !model.ready}
    <div class="card-empty">内核未就绪，等待确认策略选择</div>
  {:else if visibleGroups.length === 0}
    <div class="card-empty">当前配置未声明策略组</div>
  {:else}
    <ul class="group-rows">
      {#each visibleGroups as group (group.name)}
        {@const alert = alertByGroup.get(group.name)}
        <li>
          <span class="group-name" title={group.name}><FlaggedText text={group.name} /></span>
          <span class="group-choice" title={group.selectionLabel}><FlaggedText text={group.selectionLabel} /></span>
          {#if alert}
            <span class="alert-pill">{passiveRelayStateLabel(alert.state)}</span>
          {:else}
            <span class="group-delay" class:danger={group.failed}>
              {group.failed ? '失败' : group.delay}
            </span>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  {#if model.groups.length > visibleGroups.length}
    <footer class="card-caption">已展示前 {visibleGroups.length} 组，共 {model.groups.length} 组</footer>
  {/if}
</section>

<style>
  .policy-list-card {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
    padding: 12px 14px;
    border-radius: 10px;
    background: var(--card);
    border: 1px solid var(--border);
  }
  .card-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .card-title {
    font-size: 12.5px;
    font-weight: 600;
    color: var(--foreground);
  }
  .card-action {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    font-size: 11px;
    color: var(--muted-foreground);
    padding: 2px 6px;
    border-radius: 5px;
    cursor: pointer;
    transition: background 0.12s ease, color 0.12s ease;
  }
  .card-action:hover {
    background: var(--muted);
    color: var(--foreground);
  }
  .card-action:focus-visible {
    outline: 2px solid var(--ring);
    outline-offset: 2px;
  }
  .card-empty {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    min-height: 92px;
    font-size: 11.5px;
    color: var(--muted-foreground);
    text-align: center;
  }
  .group-rows {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
    flex: 1;
  }
  .group-rows li {
    display: grid;
    grid-template-columns: minmax(56px, 0.85fr) minmax(0, 1.35fr) auto;
    align-items: center;
    gap: 8px;
    font-size: 11.5px;
  }
  .group-name {
    color: var(--muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .group-choice {
    color: var(--foreground);
    font-weight: 500;
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .group-delay {
    font-variant-numeric: tabular-nums;
    color: var(--muted-foreground);
    min-width: 44px;
    text-align: right;
  }
  .group-delay.danger {
    color: var(--destructive);
    font-weight: 500;
  }
  .alert-pill {
    font-size: 10px;
    padding: 1px 6px;
    border-radius: 999px;
    background: color-mix(in srgb, var(--warning) 16%, transparent);
    color: var(--warning);
    white-space: nowrap;
  }
  .card-caption {
    font-size: 10.5px;
    color: var(--muted-foreground);
    border-top: 1px solid var(--border);
    padding-top: 6px;
  }
</style>
