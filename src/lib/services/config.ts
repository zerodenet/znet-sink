import { checkApply } from './apply-outcome';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { coreEvents } from './core-events.svelte';
import { proxyConfigSignal } from './proxy-config-signal.svelte';
import { ruleSetSignal } from './rule-set-signal.svelte';
import { reconcileGuiTunRuntime } from './tun';
import type {
  AddSubscriptionInput,
  ApplyOutcome,
  BuiltinRuleSet,
  ConfigTargetCatalog,
  CreateProxyConfigInput,
  EndpointImpactReport,
  ImportProxyConfigInput,
  ProxyConfig,
  ProxyDnsPreference,
  RemoveProxyConfigInput,
  RemoveProxyConfigOutcome,
  RouteEditorSnapshot,
  RuleSetUpdateSummary,
  SaveRoutesInput,
  SaveRoutesOutcome,
  SaveUserRuleSetInput,
  SaveUserRoutesInput,
  SaveUserRoutesOutcome,
  SyncAllOutcome,
  SyncProxyConfigOutcome,
  UpdateProxyConfigInput,
  UserRouteRulesSnapshot,
  UserRuleSet,
  UserRuleSetLibrary,
} from '$lib/types/domain';

export type {
  ApplyOutcome,
  BuiltinRuleSet,
  ProxyConfig,
  ProxyDnsPreference,
  RemoveProxyConfigOutcome,
  RouteEditorSnapshot,
  RuleSetUpdateSummary,
  SaveRoutesOutcome,
  SaveUserRuleSetInput,
  SaveUserRoutesInput,
  SaveUserRoutesOutcome,
  SyncAllOutcome,
  SyncProxyConfigOutcome,
  UserRouteRulesSnapshot,
  UserRuleSet,
  UserRuleSetLibrary,
};

function reconcileTunAfterConfigMutation(context: string): Promise<void> {
  return reconcileGuiTunRuntime()
    .then(() => undefined)
    .catch((error) => {
      console.warn(`[config] TUN reconciliation after ${context} failed`, error);
    });
}

// ── Unified ProxyConfig CRUD (ordinary & subscription configs) ──

export async function listProxyConfigs(): Promise<ProxyConfig[]> {
  void proxyConfigSignal.revision;
  return invoke('proxy_config_list');
}

export async function getProxyConfig(id: string): Promise<ProxyConfig> {
  return invoke('proxy_config_get', { id });
}

export async function createProxyConfig(
  input: CreateProxyConfigInput,
): Promise<[ProxyConfig, ApplyOutcome | null]> {
  const result = await invoke<[ProxyConfig, ApplyOutcome | null]>('proxy_config_create', { input });
  proxyConfigSignal.markChanged(Boolean(input.activate));
  ruleSetSignal.markChanged();
  if (checkApply(result[1])) await reconcileTunAfterConfigMutation('proxy config create');
  return result;
}

export async function importProxyConfig(
  input: ImportProxyConfigInput,
): Promise<[ProxyConfig, ApplyOutcome | null]> {
  const result = await invoke<[ProxyConfig, ApplyOutcome | null]>('proxy_config_import', { input });
  proxyConfigSignal.markChanged(Boolean(input.activate));
  ruleSetSignal.markChanged();
  if (checkApply(result[1])) await reconcileTunAfterConfigMutation('proxy config import');
  return result;
}

export async function updateProxyConfig(
  input: UpdateProxyConfigInput,
): Promise<[ProxyConfig, ApplyOutcome | null]> {
  const result = await invoke<[ProxyConfig, ApplyOutcome | null]>('proxy_config_update', { input });
  const applied = result[1]?.status === 'succeeded';
  proxyConfigSignal.markChanged(applied);
  ruleSetSignal.markChanged();
  if (checkApply(result[1])) await reconcileTunAfterConfigMutation('proxy config update');
  return result;
}

export type SubscriptionProgress = { requestId: string; configId: string } & (
  | { stage: 'fetching_config' | 'parsing_config' | 'saving_config' | 'applying_config' }
  | { stage: 'loading_rules'; completed: number; total: number }
);

export function listenSubscriptionConfigProgress(
  requestId: string,
  onProgress: (progress: SubscriptionProgress) => void,
): Promise<UnlistenFn> {
  return listen<SubscriptionProgress>('proxy-configs:sync-progress', ({ payload }) => {
    if (payload.requestId === requestId) onProgress(payload);
  });
}

export async function addSubscriptionConfig(
  input: AddSubscriptionInput,
  requestId?: string,
): Promise<SyncProxyConfigOutcome> {
  const outcome = await invoke<SyncProxyConfigOutcome>('proxy_config_add_subscription', { input, requestId });
  proxyConfigSignal.markChanged(Boolean(input.activate));
  ruleSetSignal.markChanged();
  if (checkApply(outcome.applyOutcome)) await reconcileTunAfterConfigMutation('subscription add');
  return outcome;
}

export async function syncSubscriptionConfig(id: string, requestId?: string): Promise<SyncProxyConfigOutcome> {
  const outcome = await invoke<SyncProxyConfigOutcome>('proxy_config_sync_subscription', { id, requestId });
  proxyConfigSignal.markChanged(outcome.applyOutcome?.status === 'succeeded');
  ruleSetSignal.markChanged();
  checkApply(outcome.applyOutcome);
  return outcome;
}

export async function syncAllSubscriptionConfigs(): Promise<SyncAllOutcome> {
  const outcome = await invoke<SyncAllOutcome>('proxy_config_sync_all_subscriptions');
  proxyConfigSignal.markChanged(true);
  ruleSetSignal.markChanged();
  return outcome;
}

export async function detachSubscriptionConfig(id: string): Promise<ProxyConfig> {
  const config = await invoke<ProxyConfig>('proxy_config_detach_subscription', { id });
  proxyConfigSignal.markChanged(false);
  return config;
}

export async function setActiveProxyConfig(id: string | null): Promise<ApplyOutcome> {
  const outcome = await invoke<ApplyOutcome>('proxy_config_set_active', { id });
  const applied = checkApply(outcome);
  if (applied) {
    try {
      await coreEvents.stop();
      await coreEvents.start();
    } catch (error) {
      console.warn('[config] observation restart after setActive failed', error);
    }
  }
  proxyConfigSignal.markChanged(true);
  ruleSetSignal.markChanged();
  if (applied) await reconcileTunAfterConfigMutation('proxy config activation');
  return outcome;
}

export async function removeProxyConfig(
  input: RemoveProxyConfigInput,
): Promise<RemoveProxyConfigOutcome> {
  const outcome = await invoke<RemoveProxyConfigOutcome>('proxy_config_remove', { input });
  proxyConfigSignal.markChanged(outcome.wasActive);
  ruleSetSignal.markChanged();
  if (outcome.wasActive) await reconcileTunAfterConfigMutation('proxy config removal');
  return outcome;
}

// ── Per-config Remote Rule Sets & Read-Only Built-In Library ──

export async function updateConfigRuleSet(
  configId: string,
  tag: string,
): Promise<[ProxyConfig, ApplyOutcome | null]> {
  const result = await invoke<[ProxyConfig, ApplyOutcome | null]>('proxy_config_update_rule_set', {
    configId,
    tag,
  });
  proxyConfigSignal.markChanged(result[1]?.status === 'succeeded');
  ruleSetSignal.markChanged();
  checkApply(result[1]);
  return result;
}

export async function updateAllConfigRuleSets(
  configId: string,
): Promise<[RuleSetUpdateSummary, ApplyOutcome | null]> {
  const result = await invoke<[RuleSetUpdateSummary, ApplyOutcome | null]>(
    'proxy_config_update_all_rule_sets',
    { configId },
  );
  proxyConfigSignal.markChanged(result[1]?.status === 'succeeded');
  ruleSetSignal.markChanged();
  checkApply(result[1]);
  return result;
}

export async function listBuiltinRuleSets(): Promise<BuiltinRuleSet[]> {
  return invoke('builtin_rule_set_list');
}

// ── Client-owned Rule Sets & Client-owned Custom Route Rules ──

export async function listUserRuleSets(): Promise<UserRuleSetLibrary> {
  void ruleSetSignal.revision;
  return invoke('gui_user_rule_sets_list');
}

export async function saveUserRuleSet(input: SaveUserRuleSetInput): Promise<UserRuleSetLibrary> {
  const library = await invoke<UserRuleSetLibrary>('gui_user_rule_set_save', { input });
  ruleSetSignal.markChanged();
  return library;
}

export async function updateUserRuleSet(tag: string): Promise<UserRuleSetLibrary> {
  try {
    return await invoke<UserRuleSetLibrary>('gui_user_rule_set_update', { tag });
  } finally {
    ruleSetSignal.markChanged();
  }
}

export async function deleteUserRuleSet(
  tag: string,
  expectedRevision?: string,
): Promise<UserRuleSetLibrary> {
  const library = await invoke<UserRuleSetLibrary>('gui_user_rule_set_delete', {
    tag,
    expectedRevision: expectedRevision ?? null,
  });
  ruleSetSignal.markChanged();
  return library;
}

export async function getUserRouteRulesSnapshot(): Promise<UserRouteRulesSnapshot> {
  void proxyConfigSignal.revision;
  void ruleSetSignal.revision;
  return invoke('gui_user_route_rules_snapshot');
}

export async function saveUserRouteRules(
  input: SaveUserRoutesInput,
  origin?: object,
): Promise<SaveUserRoutesOutcome> {
  const outcome = await invoke<SaveUserRoutesOutcome>('gui_user_route_rules_save', { input });
  proxyConfigSignal.markChanged(outcome.applied, origin);
  ruleSetSignal.markChanged();
  checkApply(outcome.applyOutcome);
  return outcome;
}

// ── Direct Route Editor ──

export async function getRouteEditorSnapshot(configId: string): Promise<RouteEditorSnapshot> {
  void proxyConfigSignal.revision;
  return invoke('gui_route_editor_snapshot', { configId });
}

export async function saveRouteEditor(input: SaveRoutesInput, origin?: object): Promise<SaveRoutesOutcome> {
  const outcome = await invoke<SaveRoutesOutcome>('gui_route_editor_save', { input });
  proxyConfigSignal.markChanged(outcome.applied, origin);
  ruleSetSignal.markChanged();
  checkApply(outcome.applyOutcome);
  return outcome;
}

export async function getConfigTargetCatalog(
  configId?: string | null,
): Promise<ConfigTargetCatalog> {
  void proxyConfigSignal.revision;
  return invoke('gui_config_target_catalog', { configId: configId ?? null });
}

export async function inspectEndpointImpact(tag: string): Promise<EndpointImpactReport> {
  return invoke('gui_inspect_endpoint_impact', { tag });
}

export interface SaveProxyDnsInput {
  configId: string;
  expectedRevision: number;
  dns: import('$lib/types/dns').DnsConfig | null;
  dnsPreference?: ProxyDnsPreference;
}

export interface SetProxyDnsPreferenceInput {
  configId: string;
  expectedRevision: number;
  preference: ProxyDnsPreference;
}

export async function saveProxyConfigDns(
  input: SaveProxyDnsInput,
): Promise<[ProxyConfig, ApplyOutcome | null]> {
  const result = await invoke<[ProxyConfig, ApplyOutcome | null]>('gui_save_proxy_dns', { input });
  const applied = result[1]?.status === 'succeeded';
  proxyConfigSignal.markChanged(applied);
  ruleSetSignal.markChanged();
  if (checkApply(result[1])) await reconcileTunAfterConfigMutation('proxy config dns update');
  return result;
}

export async function setProxyConfigDnsPreference(
  input: SetProxyDnsPreferenceInput,
): Promise<[ProxyConfig, ApplyOutcome | null]> {
  const result = await invoke<[ProxyConfig, ApplyOutcome | null]>('gui_set_proxy_dns_preference', {
    input,
  });
  const applied = result[1]?.status === 'succeeded';
  proxyConfigSignal.markChanged(applied);
  ruleSetSignal.markChanged();
  if (checkApply(result[1])) {
    await reconcileTunAfterConfigMutation('proxy config dns preference update');
  }
  return result;
}
