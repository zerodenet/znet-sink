<script lang="ts">
  import type { Snippet } from 'svelte';

  export interface SectionWorkspaceItem {
    id: string;
    label: string;
    group?: string;
  }

  interface Props {
    title: string;
    items: SectionWorkspaceItem[];
    activeId: string;
    onSelect: (id: string) => void;
    contentMode?: 'scroll' | 'contained';
    children: Snippet;
  }

  let {
    title,
    items,
    activeId,
    onSelect,
    contentMode = 'scroll',
    children,
  }: Props = $props();
</script>

<section class="section-workspace animate-fade-in">
  <nav class="section-nav" aria-label={title}>
    <div class="section-nav-header">{title}</div>
    {#each items as item, index (item.id)}
      {#if item.group && (index === 0 || items[index - 1]?.group !== item.group)}
        <div class="section-nav-group">{item.group}</div>
      {/if}
      <button data-slot="surface-button"
        type="button"
        class="section-nav-item"
        class:active={activeId === item.id}
        aria-current={activeId === item.id ? 'page' : undefined}
        onclick={() => onSelect(item.id)}
      >
        {item.label}
      </button>
    {/each}
  </nav>

  <div class="section-content" class:contained={contentMode === 'contained'}>
    {@render children()}
  </div>
</section>

<style>
  .section-workspace {
    display: flex;
    flex: 1;
    width: 100%;
    min-height: 0;
    overflow: hidden;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--card);
  }

  .section-nav {
    display: flex;
    width: min(136px, 30vw);
    min-width: 88px;
    flex-shrink: 0;
    flex-direction: column;
    gap: 2px;
    padding: 14px 8px;
    overflow-y: auto;
    border-right: 1px solid var(--border);
    background: var(--surface);
  }

  .section-nav-header {
    padding: 2px 8px 10px;
    color: var(--foreground);
    font-size: 12px;
    font-weight: 600;
    letter-spacing: -0.01em;
  }

  .section-nav-group {
    margin: 12px 8px 4px;
    color: var(--muted-foreground);
    font-size: 10.5px;
    font-weight: 600;
    letter-spacing: 0.03em;
  }

  .section-nav-group:first-of-type {
    margin-top: 2px;
  }

  .section-nav-item {
    display: flex;
    align-items: center;
    width: 100%;
    padding: 6.5px 10px;
    border: none;
    border-radius: 7px;
    background: transparent;
    color: var(--muted-foreground);
    font-size: 12.5px;
    font-weight: 500;
    text-align: left;
    cursor: pointer;
    transition: background 0.13s ease, color 0.13s ease;
  }

  .section-nav-item:hover {
    background: var(--muted);
    color: var(--foreground);
  }

  .section-nav-item.active {
    background: var(--accent);
    color: var(--accent-foreground);
    font-weight: 600;
  }

  .section-content {
    --section-pad-y: 16px;
    --section-pad-x: 20px;
    flex: 1;
    min-width: 0;
    min-height: 0;
    overflow-y: auto;
    padding: var(--section-pad-y) var(--section-pad-x);
  }

  .section-content.contained {
    display: flex;
    overflow: hidden;
  }

  @media (max-width: 500px) {
    .section-content {
      --section-pad-y: 10px;
      --section-pad-x: 12px;
    }

    .section-nav-item {
      padding: 6px;
      font-size: 11px;
    }
  }
</style>
