import { invoke } from '@tauri-apps/api/core';
import type { ApplyOutcome } from '$lib/types/domain';
import type { ClientHostsConfig, HostsSnapshot } from '$lib/types/hosts';

export async function getHostsSnapshot(): Promise<HostsSnapshot> {
  return invoke<HostsSnapshot>('gui_hosts_snapshot');
}

export async function saveHostsConfig(
  config: ClientHostsConfig,
): Promise<[HostsSnapshot, ApplyOutcome | null]> {
  return invoke<[HostsSnapshot, ApplyOutcome | null]>('gui_hosts_save', { config });
}

export async function reloadMountedHostsFiles(): Promise<[HostsSnapshot, ApplyOutcome | null]> {
  return invoke<[HostsSnapshot, ApplyOutcome | null]>('gui_hosts_reload');
}
