import { invoke } from '@tauri-apps/api/core';

export interface MobilePlatformSnapshot {
  platform: 'android' | 'ios' | 'desktop';
  mobile: boolean;
  minimumAndroidApi: number;
  runtimeOwner: string;
  coreDistribution: string;
  bundledKernelAvailable?: boolean;
  adaptationState: string;
  vpnSupported: boolean;
  systemProxySupported?: boolean;
  reason: string | null;
  kernelState: string;
  vpnState: string;
  observationState: string;
  coreInstanceId: string | null;
  profileId: string | null;
  configRevision: string | null;
  unsupportedCapabilities?: MobileUnsupportedCapability[];
}

export interface MobileUnsupportedCapability {
  capabilityId: string;
  status: 'unsupported';
  limitationKind: 'not-adapted' | 'not-supported';
  reasonCode: string;
  reason: string;
  dependencyIds: string[];
}

export function getMobilePlatformSnapshot(): Promise<MobilePlatformSnapshot> {
  return invoke('gui_mobile_platform_snapshot');
}

export interface MobileSystemIntegrationStatus {
  autoStartSupported: boolean;
  autoStartEnabled: boolean;
  autoStartBackgroundLaunchRestricted?: boolean;
  batteryOptimizationSupported: boolean;
  ignoringBatteryOptimizations: boolean;
  oemAutoStartSettingsSupported?: boolean;
  oemBatterySettingsSupported?: boolean;
  oemLabel?: string | null;
  systemDarkMode?: boolean;
}

export type SettingsOpenTarget = 'oem' | 'system_battery' | 'app_details';

export interface SetAutoStartResult {
  enabled: boolean;
}

export interface OpenBatterySettingsResult {
  opened: boolean;
  ignoring: boolean;
  target: SettingsOpenTarget;
}

export interface OpenSettingsResult {
  opened: boolean;
  target: SettingsOpenTarget;
}

export function getMobileSystemIntegrationStatus(): Promise<MobileSystemIntegrationStatus> {
  return invoke('get_mobile_system_integration_status');
}

export function setNativeAutoStartEnabled(enabled: boolean): Promise<SetAutoStartResult> {
  return invoke('set_auto_start_enabled', { enabled });
}

export function openNativeBatteryOptimizationSettings(): Promise<OpenBatterySettingsResult> {
  return invoke('open_battery_optimization_settings');
}

export function openNativeOemBatterySettings(): Promise<OpenBatterySettingsResult> {
  return invoke('open_oem_battery_settings');
}

export function openNativeAutoStartSettings(): Promise<OpenSettingsResult> {
  return invoke('open_auto_start_settings');
}

export function setMobileSystemBarStyle(
  dark: boolean,
  barColor: string,
  navBarColor?: string,
): Promise<void> {
  return invoke('set_mobile_system_bar_style', {
    dark,
    barColor,
    navBarColor: navBarColor ?? barColor,
  });
}

export interface EffectiveDnsSnapshot {
  dns: Record<string, unknown>;
  digest: string;
}

export function getMobileEffectiveDnsSnapshot(): Promise<EffectiveDnsSnapshot> {
  return invoke('mobile_get_effective_dns_snapshot');
}

export function saveMobileEffectiveDnsCas(
  dns: Record<string, unknown>,
  expectedDigest: string,
): Promise<EffectiveDnsSnapshot> {
  return invoke('mobile_save_effective_dns_cas', { dns, expectedDigest });
}

export interface MobileSubscriptionScheduleSnapshot {
  foreground: boolean;
  checking: boolean;
  foregroundReconciliation: 'native-lifecycle';
  backgroundScheduling: 'not-adapted';
  storageError: boolean;
  generation: string;
  lastPassStartedAtUnixMs: number | null;
  lastPassFinishedAtUnixMs: number | null;
  deferred: number;
}

export async function getMobileSubscriptionScheduleSnapshot(): Promise<MobileSubscriptionScheduleSnapshot> {
  const value = await invoke<MobileSubscriptionScheduleSnapshot>('gui_mobile_subscription_schedule_snapshot');
  if (!value || value.foregroundReconciliation !== 'native-lifecycle' || value.backgroundScheduling !== 'not-adapted'
    || typeof value.storageError !== 'boolean' || typeof value.foreground !== 'boolean' || typeof value.checking !== 'boolean'
    || !/^\d+$/.test(value.generation) || !Number.isSafeInteger(value.deferred) || value.deferred < 0) {
    throw new Error('原生前台调度状态未确认，请重新读取');
  }
  return value;
}
