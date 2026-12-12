import { listen } from '@tauri-apps/api/event';
import { proxyConfigSignal } from './proxy-config-signal.svelte';
import { ruleSetSignal } from './rule-set-signal.svelte';

/** App-level bridge keeping views synchronized after scheduler/plugin updates. */
export function listenConfigurationSources(): Promise<() => void> {
  return listen('proxy-configs:updated', () => {
    proxyConfigSignal.markChanged(true);
    ruleSetSignal.markChanged();
  });
}
