import { getAppConfig } from '$lib/services/core';
import { isBlockedByUnconfirmedRow, listProxyConfigs, removeProxyConfig } from '$lib/services/config';
import { getMobilePlatformSnapshot } from '$lib/features/mobile/runtime';
import { subscriptionUnconfirmed } from '$lib/services/subscription-outcome.svelte';
import type { ProxyConfig } from '$lib/types/domain';
import { removalInput, type RemovalGateway, type RemovalPreview } from './types';

function pending(row: ProxyConfig) {
  return subscriptionUnconfirmed(row.id) || row.subscription?.pendingApply != null ||
    row.subscription?.lastErrorReason === 'unknown' || !Number.isSafeInteger(row.revision) || row.revision < 1;
}

function safeFailure(cause: unknown): never {
  const code = isBlockedByUnconfirmedRow(cause) ? 'conflict' : (cause as { code?: unknown } | null)?.code;
  if (code === 'conflict' || code === 'not_found' || code === 'invalid_argument' || code === 'permission_denied' ||
      code === 'mode_restricted' || code === 'forbidden' || code === 'unsupported' || code === 'config_apply_failed') {
    throw { code, message: '配置状态或权限已变化，请重新核对删除范围' };
  }
  throw { code: 'config_apply_uncertain', message: '无法确认配置状态，请刷新核对' };
}

// The UI plan is a projection. Actual deletion/activation belongs to the
// unified configuration owner and must recheck the target in its transaction.
async function readPreview(id: string) {
    const [app, configs, platform] = await Promise.all([
      getAppConfig(), listProxyConfigs(), getMobilePlatformSnapshot(),
    ]).catch(safeFailure);
    const target = configs.find(config => config.id === id);
    if (!target) throw { code: 'not_found', message: '未找到目标配置' };
    const generation = app.selectionGeneration;
    if (generation == null || !Number.isSafeInteger(generation) || generation < 0 || app.activeProxyConfigId === undefined) {
      throw { code: 'conflict', message: '无法确认当前选择，请刷新后重新确认删除范围' };
    }
    const active = app.activeProxyConfigId === id;
    const state = platform.vpnState === 'taken-over' || platform.kernelState === 'ready' ? 'running'
      : platform.kernelState === 'unavailable' && platform.vpnState === 'off' ? 'offline'
      : 'platform_unknown';
    const alternatives = configs.filter(config => config.id !== id && (config.content != null || config.managedSource?.sealed));
    const revisions = new Map(alternatives.map(row => [row.id, row.revision]));
    const preview: RemovalPreview = {
      targetId: id, targetName: target.name, targetVersion: String(target.revision), active,
      sourceType: target.subscription ? 'subscription' : 'local',
      guard: JSON.stringify([target.id, target.revision, active, app.selectionGeneration, active ? [...revisions] : []]),
      subscriptions: target.subscription ? [{ id, name: target.name }] : [],
      // Only sealed entries have their available content withheld from the UI.
      replacements: alternatives
        .map(config => ({ id: config.id, name: config.name,
          reason: pending(config) ? '应用结果尚未确认' : null })),
      runtime: { state, coreInstanceId: platform.coreInstanceId ?? null,
        configRevision: platform.configRevision ?? null, managedPid: null },
      blockedReason: target.managedSource ? '插件托管配置必须由所属插件删除' : null,
      pending: Boolean(app.pendingProxyConfigActivation || pending(target)),
      overrideCount: Number(target.preserveRules != null) + Number((target.dnsPreference ?? 'auto') !== 'auto'),
    };
    return { preview, revisions, generation };
}

export const profileRemovalGateway: RemovalGateway = {
  async preview(id) {
    return (await readPreview(id)).preview;
  },
  async commit(input) {
    // This second preview only reads. On failure discard the stale confirmation,
    // without classifying a later remove IPC failure as a preflight refusal.
    const { preview, revisions, generation } = await readPreview(input.targetId).catch(() => {
      throw { code: 'conflict', message: '无法确认当前选择，请重新确认删除范围' };
    });
    if (preview.blockedReason || preview.pending || (input.action.kind === 'stop' && preview.runtime.state === 'platform_unknown')) {
      throw { code: 'conflict', message: preview.blockedReason ?? '无法确认运行状态，未删除配置' };
    }
    if (input.guard !== preview.guard || !removalInput(preview, input.action)) {
      throw { code: 'conflict', message: '配置已变化，请重新确认删除范围' };
    }
    const result = await removeProxyConfig({ id: input.targetId,
      expectedSelectionGeneration: generation,
      replacementId: input.action.kind === 'replace' ? input.action.replacementId : undefined,
      ...(input.action.kind === 'replace' && { expectedReplacementRevision: revisions.get(input.action.replacementId) }),
      expectedRevision: Number(preview.targetVersion), expectedActive: preview.active,
    }).catch(safeFailure);
    return { status: 'confirmed', message: '已删除配置', removedId: result.removedId,
      replacementId: result.wasActive ? result.nextActiveId ?? null : null,
      runtimeStopped: result.stoppedRuntime || preview.runtime.state === 'offline' };
  },
  async reconcile(id) {
    const configs = await listProxyConfigs().catch(safeFailure);
    const exists = configs.some(cfg => cfg.id === id);
    // Absence from a list is not a receipt for the admitted replacement or stop.
    return { status: 'unconfirmed', message: exists
      ? '配置仍在列表中，无法确认原操作' : '配置已不在列表中，但未收到原操作的确认回执',
      removedId: null, replacementId: null, runtimeStopped: false };
  },
};
