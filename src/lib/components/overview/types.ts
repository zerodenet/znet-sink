import type { GuiConnectionItem, GuiDnsQueryRecord, PolicyGroup, ProxyMode } from '$lib/types/gui-api';
import type { DeviceLoadSamplePoint } from '$lib/features/observations/runtime-signals.svelte';
import type { OverviewObservabilityDigest } from '$lib/features/observations/overview-digest.svelte';
import type { Destination } from './model';

export interface OverviewFeedback { pending: string; target: string; message: string; error: boolean }
export interface OverviewProfiles { selected: string; loading: boolean; error: string | null; options: { value: string; label: string; disabled?: boolean }[] }
export interface OverviewNetwork { ip: string; description: string; countryCode?: string; location?: string; loading: boolean; error: string | null }
export interface OverviewWidgetData {
  speedHistory: readonly { up: number; down: number }[];
  connectionHistory: readonly number[];
  activeConnections: number;
  trafficUnavailable: string | null;
  trafficStatusLabel?: string | null;
  trafficRecovering?: boolean;
  /** Host-aggregated 1Hz observability digest (preferred in desktop runtime). */
  digest?: OverviewObservabilityDigest | null;
  /** Optional raw arrays used by browser/Playwright fixtures when no Rust host runs. */
  activeConnectionItems?: readonly GuiConnectionItem[];
  sessionConnectionItems?: readonly GuiConnectionItem[];
  recentDnsQueries?: readonly GuiDnsQueryRecord[];
  supportsRecentDnsQueries: boolean;
  supportsDeviceLoad: boolean;
  deviceLoadHistory: readonly DeviceLoadSamplePoint[];
  rawPolicyGroups: readonly PolicyGroup[];
}
export interface OverviewActions {
  navigate: (target: Destination) => void;
  refresh: () => void;
  chooseProfile: (id: string) => void;
  choosePolicy: (group: string, target: string) => void;
  setMode: (mode: ProxyMode) => void;
  setTun: (enabled: boolean) => void;
  recoverTun: () => void;
}
