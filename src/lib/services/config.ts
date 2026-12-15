import { checkApply, isUnknownConfigApply } from './apply-outcome';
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
    .catch(() => {
      console.warn(`[config] TUN reconciliation after ${context} failed`);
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

// A rejected apply does not undo the host's save receipt.
function checkSavedApply(outcome: ApplyOutcome | null | undefined, id: string) {
  try {
    return checkApply(outcome);
  } catch (error) {
    if (error instanceof Error) {
      Object.assign(error, { details: { savedConfigId: id, savedConfigStage: 'activate' } });
    }
    throw error;
  }
}

export function configWriteFailure(error: unknown) {
  const cause = error as { code?: unknown; details?: { savedConfigId?: unknown; savedConfigStage?: unknown } } | null;
  const id = cause?.details?.savedConfigId;
  const stage = cause?.details?.savedConfigStage;
  return {
    savedId: typeof id === 'string' && id ? id : undefined,
    stage: stage === 'activate' || stage === 'sync' || stage === 'memory' ? stage : undefined,
    // Creation validates its input before persistence. Later failures carry the saved ID.
    rejectedBeforeSave: !id && cause?.code === 'invalid_argument',
  };
}

export async function createProxyConfig(
  input: CreateProxyConfigInput,
): Promise<[ProxyConfig, ApplyOutcome | null]> {
  const result = await invoke<[ProxyConfig, ApplyOutcome | null]>('proxy_config_create', { input });
  proxyConfigSignal.markChanged(Boolean(input.activate));
  ruleSetSignal.markChanged();
  if (checkSavedApply(result[1], result[0].id)) await reconcileTunAfterConfigMutation('proxy config create');
  return result;
}

export async function importProxyConfig(
  input: ImportProxyConfigInput,
): Promise<[ProxyConfig, ApplyOutcome | null]> {
  const result = await invoke<[ProxyConfig, ApplyOutcome | null]>('proxy_config_import', { input });
  proxyConfigSignal.markChanged(Boolean(input.activate));
  ruleSetSignal.markChanged();
  if (checkSavedApply(result[1], result[0].id)) await reconcileTunAfterConfigMutation('proxy config import');
  return result;
}

export async function updateProxyConfig(
  input: UpdateProxyConfigInput,
): Promise<[ProxyConfig, ApplyOutcome | null]> {
  const result = await profileWrite(input.id, async () => {
    const saved = await invoke<[ProxyConfig, ApplyOutcome | null]>('proxy_config_update', { input });
    if (saved?.[0]?.id !== input.id || saved[1] === undefined) uncertainReceipt();
    if (saved[1]?.status === 'unknown' || saved[1]?.status === 'in-progress') unresolved.add(input.id);
    return saved;
  });
  const applied = result[1]?.status === 'succeeded';
  proxyConfigSignal.markChanged(applied);
  ruleSetSignal.markChanged();
  if (checkSavedApply(result[1], result[0].id)) await reconcileTunAfterConfigMutation('proxy config update');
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
  if (checkSavedApply(outcome.applyOutcome, outcome.config.id)) await reconcileTunAfterConfigMutation('subscription add');
  return outcome;
}

export interface ProfileOperationGuard {
  expectedUrl?: string;
  expectedSelectionGeneration?: number;
  expectedRevision: number;
  expectedActiveId: string | null;
  recoverEmpty?: boolean;
}

function uncertainReceipt(): never {
  throw { code: 'config_apply_uncertain' };
}

// Per-WebView admission. A list read or a component remount never consumes a
// lost receipt. A switch/batch overlaps every row, including the prior active
// row (not necessarily known to the caller). Independent row writes may run.
const inFlight = new Set<string | null>();
const unresolved = new Set<string | null>();
const lostReceipts = new Map<string | null, string>();

function newOperationId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return Array.from(bytes, byte => byte.toString(16).padStart(2, '0')).join('');
}

type OperationStatus = 'pending' | 'committed' | 'published' | 'failed' | 'unknown';
type OperationReceipt = { operationId: string; kind: 'switch' | 'refresh'; status: OperationStatus };

// Explicit read only. Even a published operation cannot prove delivery to
// the original caller or authorize any subsequent write.
export async function inspectProfileOperation(row: string | null): Promise<OperationStatus | null> {
  const operationId = lostReceipts.get(row);
  if (!operationId) return null;
  const kind = row === null ? 'switch' : 'refresh';
  try {
    const receipt = await invoke<OperationReceipt | null>('proxy_config_operation_status', { operationId });
    if (receipt?.operationId === operationId && receipt.kind === kind &&
        ['pending', 'committed', 'published', 'failed', 'unknown'].includes(receipt.status)) return receipt.status;
  } catch {
    // Never expose transport diagnostics or use a missing record as a receipt.
  }
  return 'unknown';
}

function overlaps(keys: Set<string | null>, row: string | null) {
  return row === null ? keys.size > 0 : keys.has(null) || keys.has(row);
}

export function profileWriteUnconfirmed(row: string | null) {
  return overlaps(unresolved, row);
}

// Keep the original uncertainty classification. Only this local object (not
// a matching host payload) proves a row blocked a global write before invoke.
const blockedByRow = Object.freeze({ code: 'config_apply_uncertain' });

export function isBlockedByUnconfirmedRow(error: unknown) {
  return error === blockedByRow;
}

function beginProfileWrite(row: string | null) {
  if (profileWriteUnconfirmed(row)) {
    if (row === null && !unresolved.has(null)) throw blockedByRow;
    uncertainReceipt();
  }
  if (overlaps(inFlight, row)) throw { code: 'conflict' };
  inFlight.add(row);
}

function failProfileWrite(row: string | null, error: unknown, operationId?: string): never {
  const code = (error as { code?: unknown } | null)?.code;
  const unclassified = typeof code !== 'string' || !operationCodes.has(code);
  if (isUnknownConfigApply(error) || unclassified) {
    unresolved.add(row);
    if (operationId) lostReceipts.set(row, operationId);
    if (unclassified) uncertainReceipt();
  }
  throw error;
}

async function profileWrite<T>(row: string | null, write: () => Promise<T>, operationId?: string): Promise<T> {
  beginProfileWrite(row);
  try {
    return await write();
  } catch (error) {
    failProfileWrite(row, error, operationId);
  } finally {
    inFlight.delete(row);
  }
}

// A transport error can echo the command arguments, including expectedUrl.
// Only these machine-readable classifications can leave the guarded boundary.
const operationCodes = new Set([
  'invalid_argument', 'not_found', 'conflict', 'failed', 'download', 'config_apply_failed',
  'config_apply_uncertain', 'subscription_local_recovery_pending',
]);
const operationReasons = new Set([
  'config_empty', 'switch_preflight', 'subscription_duplicate', 'subscription_finalize_failed',
  'subscription_download', 'subscription_http', 'provider_download', 'provider_http', 'subscription_parse',
  'rule_transport', 'rule_http_transient', 'rule_http', 'rule_convert', 'rule_compile', 'rule_publish',
  'subscription_rules', 'kernel_config_schema', 'kernel_dns_validation', 'subscription_candidate', 'refresh_rollback',
]);
function guardedFailure(error: unknown): never {
  const failure = error as { code?: string; details?: { reason?: string } } | null;
  const reason = failure?.details?.reason;
  const details = reason && operationReasons.has(reason) ? { reason } : undefined;
  const code = failure?.code;
  if (code && operationCodes.has(code)) throw { code, details };
  if (details) throw { code: 'failed', details };
  uncertainReceipt();
}

function verifyApply(receipt: ApplyOutcome, id: string | null, revision: number, trigger: ApplyOutcome['trigger']) {
  if (!id || receipt?.trigger !== trigger || receipt.profileId !== id) uncertainReceipt();
  if (receipt.status === 'succeeded') {
    if (typeof receipt.coreInstanceId !== 'string' || !receipt.coreInstanceId.trim() ||
        receipt.configRevision !== String(revision)) uncertainReceipt();
  } else if (receipt.status === 'not-submitted' || receipt.status === 'failed') {
    if (receipt.coreInstanceId != null || receipt.configRevision != null) uncertainReceipt();
  } else {
    uncertainReceipt();
  }
}

function verifySync(outcome: SyncProxyConfigOutcome, id: string, guard?: ProfileOperationGuard) {
  if (outcome?.config?.id !== id || typeof outcome.contentUpdated !== 'boolean' ||
      !Number.isSafeInteger(outcome.ruleSetsUpdated) || outcome.ruleSetsUpdated < 0 ||
      outcome.applyOutcome === undefined) uncertainReceipt();
  const { config: row, applyOutcome: apply, contentUpdated, ruleSetsUpdated } = outcome;
  const sub = row.subscription;
  const trigger = contentUpdated ? 'subscription-updated' : ruleSetsUpdated > 0 ? 'rule-set-updated' : null;
  if (!Number.isSafeInteger(row.revision) || row.revision < 1 || !sub || row.managedSource ||
      sub.pendingApply || row.content == null) uncertainReceipt();
  if (apply?.status === 'failed') {
    if (sub.lastErrorReason !== 'refresh_rollback' || !sub.lastError) uncertainReceipt();
  } else if (sub.lastError || sub.lastErrorReason) {
    // A saved inactive node inventory can carry a routing diagnostic. It is
    // not a failed apply, nor permission to accept warnings on a live row.
    if (sub.routingState !== 'blocked' || !sub.lastError || apply !== null ||
        guard?.expectedActiveId === id || !Number.isSafeInteger(sub.nodeCount) ||
        (sub.nodeCount ?? 0) < 1) uncertainReceipt();
  }
  if (sub.routingState != null && (apply !== null || guard?.expectedActiveId === id)) uncertainReceipt();
  if (guard) {
    // Online refresh reserves one revision and finalizes another, even on
    // rollback. An offline check or 304 without application writes only once.
    const online = apply?.status === 'succeeded' || apply?.status === 'failed';
    if (row.revision !== guard.expectedRevision + (online ? 2 : 1) ||
        (guard.expectedUrl !== undefined && sub.url !== guard.expectedUrl) ||
        (guard.recoverEmpty && (!contentUpdated || apply !== null))) uncertainReceipt();
    const active = guard.expectedActiveId === id && !guard.recoverEmpty;
    if (apply === null && active && trigger) uncertainReceipt();
    if (apply !== null && !active) uncertainReceipt();
  }
  if (apply !== null) {
    if (!trigger) uncertainReceipt();
    verifyApply(apply, id, row.revision, trigger);
  }
}

function checkGuard(id: string | null, guard: ProfileOperationGuard) {
  const generation = guard.expectedSelectionGeneration;
  if (!id || !Number.isSafeInteger(guard.expectedRevision) || guard.expectedRevision < 1 ||
      (generation !== undefined && (!Number.isSafeInteger(generation) || generation < 0)) ||
      (guard.expectedActiveId !== null && !guard.expectedActiveId?.trim())) uncertainReceipt();
}

export async function syncSubscriptionConfig(id: string, requestId?: string, guard?: ProfileOperationGuard): Promise<SyncProxyConfigOutcome> {
  if (guard) checkGuard(id, guard);
  const operationId = newOperationId();
  const outcome = await profileWrite(id, async () => {
    const result = await invoke<SyncProxyConfigOutcome>('proxy_config_sync_subscription', {
      id, requestId, operationId, ...(guard && { guard }),
    }).catch(guardedFailure);
    verifySync(result, id, guard);
    return result;
  }, operationId);
  proxyConfigSignal.markChanged(outcome.applyOutcome?.status === 'succeeded');
  ruleSetSignal.markChanged();
  const apply = outcome.applyOutcome;
  checkSavedApply(apply?.status === 'failed' ? { status: 'failed', trigger: apply.trigger, profileId: id } : apply, id);
  return outcome;
}

export async function syncAllSubscriptionConfigs(): Promise<SyncAllOutcome> {
  const outcome = await profileWrite(null, async () => {
    const result = await invoke<SyncAllOutcome>('proxy_config_sync_all_subscriptions').catch(guardedFailure);
    if (!result || ![result.total, result.succeeded, result.failed].every(n => Number.isSafeInteger(n) && n >= 0) ||
        result.succeeded + result.failed !== result.total || !Array.isArray(result.errors) ||
        result.errors.length !== result.failed) uncertainReceipt();
    const seen = new Set<string>();
    for (const item of result.errors) {
      if (typeof item?.id !== 'string' || !item.id.trim() || seen.has(item.id) ||
          typeof item.name !== 'string' || typeof item.message !== 'string' || !item.message.trim() ||
          (item.status !== 'failed' && item.status !== 'unknown')) uncertainReceipt();
      seen.add(item.id);
    }
    for (const item of result.errors) if (item.status === 'unknown') unresolved.add(item.id);
    return result;
  });
  proxyConfigSignal.markChanged(true);
  ruleSetSignal.markChanged();
  return outcome;
}

export async function detachSubscriptionConfig(id: string): Promise<ProxyConfig> {
  const config = await profileWrite(id, () => invoke<ProxyConfig>('proxy_config_detach_subscription', { id }).catch(guardedFailure));
  proxyConfigSignal.markChanged(false);
  return config;
}

export async function setActiveProxyConfig(id: string | null, guard?: ProfileOperationGuard): Promise<ApplyOutcome> {
  if (guard) checkGuard(id, guard);
  const operationId = newOperationId();
  beginProfileWrite(null);
  try {
    const request = invoke<ApplyOutcome>('proxy_config_set_active', { id, operationId, ...(guard && { guard }) });
    const outcome = await (guard ? request.catch(guardedFailure) : request);
    if (!outcome) uncertainReceipt();
    if (guard) verifyApply(outcome, id, guard.expectedRevision, 'switch-config');
    if (guard && outcome.status === 'failed') throw { code: 'config_apply_failed' };
    if (!guard) {
      if (id === null) {
        if (outcome.trigger !== 'switch-config' || outcome.profileId != null || outcome.status !== 'not-submitted' ||
            outcome.coreInstanceId != null || outcome.configRevision != null) uncertainReceipt();
      } else {
        const revision = Number(outcome.configRevision);
        if (outcome.status === 'succeeded' && (!Number.isSafeInteger(revision) || revision < 1)) uncertainReceipt();
        verifyApply(outcome, id, revision, 'switch-config');
      }
      if (outcome.status === 'failed') throw { code: 'config_apply_failed' };
    }
    const applied = checkApply(outcome);
    if (applied) {
      try {
        await coreEvents.stop();
        await coreEvents.start();
      } catch {
        console.warn('[config] observation restart after setActive failed');
      }
    }
    proxyConfigSignal.markChanged(true);
    ruleSetSignal.markChanged();
    if (applied && !guard) await reconcileTunAfterConfigMutation('proxy config activation');
    return outcome;
  } catch (error) {
    failProfileWrite(null, error, operationId);
  } finally {
    inFlight.delete(null);
  }
}

export async function removeProxyConfig(
  input: RemoveProxyConfigInput,
): Promise<RemoveProxyConfigOutcome> {
  const { id, expectedRevision, expectedActive, expectedSelectionGeneration, replacementId, expectedReplacementRevision } = input;
  if (!id || !Number.isSafeInteger(expectedRevision) || expectedRevision < 1 || typeof expectedActive !== 'boolean' ||
      !Number.isSafeInteger(expectedSelectionGeneration) || expectedSelectionGeneration < 0 ||
      (replacementId == null && expectedReplacementRevision != null) ||
      (replacementId != null && (!expectedActive || !replacementId || replacementId === id ||
        !Number.isSafeInteger(expectedReplacementRevision) || (expectedReplacementRevision ?? 0) < 1))) {
    throw { code: 'conflict' };
  }
  const outcome = await profileWrite(expectedActive ? null : id, async () => {
    const result = await invoke<RemoveProxyConfigOutcome>('proxy_config_remove', { input }).catch(error => {
      // Only the active stop path certifies non-dispatch after cancelling its
      // reservation. Require a new preview, without admitting this code globally.
      if (error?.code === 'config_apply_not_submitted' && expectedActive && replacementId == null) {
        throw { code: 'conflict' };
      }
      if (error?.code === 'config_apply_failed' && replacementId == null) uncertainReceipt();
      return guardedFailure(error);
    });
    if (result?.removedId !== id || result.wasActive !== expectedActive || typeof result.stoppedRuntime !== 'boolean' ||
        result.nextActiveId === id || (result.nextActiveId !== null && !result.nextActiveId?.trim()) ||
        (expectedActive && result.nextActiveId !== (replacementId ?? null)) ||
        (result.stoppedRuntime && (!expectedActive || replacementId != null))) uncertainReceipt();
    return result;
  });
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
