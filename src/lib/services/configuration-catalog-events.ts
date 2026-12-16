import { listen } from '@tauri-apps/api/event';
import { proxyConfigSignal } from './proxy-config-signal.svelte';
import { ruleSetSignal } from './rule-set-signal.svelte';

function refreshDesktopCatalog() {
  proxyConfigSignal.markChanged(true);
  ruleSetSignal.markChanged();
}

/** App-level bridge keeping views synchronized after scheduler/plugin updates. */
export function listenConfigurationSources(onUpdated: () => void = refreshDesktopCatalog): Promise<() => void> {
  return listen('proxy-configs:updated', onUpdated);
}
