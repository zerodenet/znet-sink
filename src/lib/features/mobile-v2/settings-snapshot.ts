import { getAppConfig, updateAppConfigWithOutcome } from '$lib/services/core';
import { checkApply } from '$lib/services/apply-outcome';
import type { AppConfig, AppConfigPatch } from '$lib/types/app-config';
import type { DnsConfig } from '$lib/types/dns';
import bypassDefaults from '$lib/constants/bypass-defaults.json';

export type AppBypassConfig = { localNetworks: boolean; rules: string[] };
export type AppDnsConfig = { enabled: boolean; config?: DnsConfig | null; dnsHijack?: boolean };
export type AppDnsConfigPatch = Partial<AppDnsConfig>;

export interface ProfileSettings {
  profileId: string;
  editedFields: string[];
  groupTolerances?: number[];
  applied?: boolean;
  sourceBypass?: AppBypassConfig | null;
  settings: {
    localProxy: AppConfig['systemProxy']['localProxy'];
    urlTest: AppConfig['core']['urlTest'];
    tun: AppConfig['systemProxy']['tun'];
    bypass: AppBypassConfig;
    dns: AppDnsConfig;
  };
}

export function projectSettings(config: AppConfig): ProfileSettings {
  const { localProxy, bypassRules, tun } = config.systemProxy;
  const urlTest = config.core.urlTest;
  const editedFields = [];
  if (localProxy.host !== '127.0.0.1' || localProxy.port !== 7890) editedFields.push('localProxy');
  if (urlTest.url !== 'http://cp.cloudflare.com/generate_204' || urlTest.toleranceMs !== 50) editedFields.push('urlTest');
  if (tun.mtu !== 1500 || tun.sniff != null || tun.sniffOverrideDestination != null || tun.dualStack === false) editedFields.push('tun');
  if (JSON.stringify(bypassRules) !== JSON.stringify(bypassDefaults)) editedFields.push('bypass');
  return {
    profileId: config.activeProxyConfigId ?? '', editedFields,
    settings: { localProxy, urlTest, tun, bypass: { localNetworks: false, rules: bypassRules },
      dns: { enabled: !config.dnsDisabled, config: config.dns, dnsHijack: tun.dnsHijack } },
  };
}

export async function getProfileSettings(): Promise<ProfileSettings> {
  return projectSettings(await getAppConfig());
}

type NetworkPatch = {
  localProxy?: NonNullable<AppConfigPatch['systemProxy']>['localProxy'];
  tun?: NonNullable<AppConfigPatch['systemProxy']>['tun'];
  urlTest?: NonNullable<AppConfigPatch['core']>['urlTest'];
  bypass?: AppBypassConfig;
};

export async function saveProfileSettings(snapshot: ProfileSettings, changes: NetworkPatch): Promise<ProfileSettings> {
  const current = await getAppConfig();
  if ((current.activeProxyConfigId ?? '') !== snapshot.profileId) throw new Error('当前配置已切换，请重新读取设置');
  const [config, outcome] = await updateAppConfigWithOutcome({
    systemProxy: { localProxy: changes.localProxy, tun: changes.tun, bypassRules: changes.bypass?.rules },
    core: changes.urlTest ? { urlTest: changes.urlTest } : undefined,
  });
  return { ...projectSettings(config), applied: checkApply(outcome) };
}

export function restoreProfileSettings(snapshot: ProfileSettings, section: string): Promise<ProfileSettings> {
  switch (section) {
    case 'localProxy': return saveProfileSettings(snapshot, { localProxy: { host: '127.0.0.1', port: 7890 } });
    case 'urlTest': return saveProfileSettings(snapshot, { urlTest: { url: 'http://cp.cloudflare.com/generate_204', toleranceMs: 50 } });
    case 'bypass': return saveProfileSettings(snapshot, { bypass: { localNetworks: true, rules: bypassDefaults } });
    default: throw new Error('此设置尚未提供恢复操作');
  }
}

export function isLocallyEdited(snapshot: ProfileSettings | null, prefix: string): boolean {
  return snapshot?.editedFields.some(field => field === prefix || field.startsWith(`${prefix}.`)) ?? false;
}
