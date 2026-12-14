import { getAppConfig } from '$lib/services/core';
import { listProxyConfigs, removeProxyConfig } from '$lib/services/config';
import { getMobilePlatformSnapshot } from '$lib/features/mobile/runtime';
import { removalInput, type RemovalGateway } from './types';

// The UI plan is a projection. Actual deletion/activation belongs to the
// unified configuration owner and must recheck the target in its transaction.
export const profileRemovalGateway: RemovalGateway = {
  async preview(id) {
    const [app, configs, platform] = await Promise.all([
      getAppConfig(), listProxyConfigs(), getMobilePlatformSnapshot(),
    ]);
    const target = configs.find(config => config.id === id);
    if (!target) throw { code: 'not_found', message: '未找到目标配置' };
    const active = app.activeProxyConfigId === id;
    const state = platform.vpnState === 'taken-over' || platform.kernelState === 'ready' ? 'running'
      : platform.kernelState === 'unavailable' && platform.vpnState === 'off' ? 'offline'
      : 'platform_unknown';
    return {
      targetId: id, targetName: target.name, targetVersion: String(target.revision), active,
      sourceType: target.subscription ? 'subscription' : 'local',
      guard: JSON.stringify([target.revision, active]),
      subscriptions: target.subscription ? [{ id, name: target.name }] : [],
      // Only sealed entries have their available content withheld from the UI.
      replacements: configs.filter(config => config.id !== id && (config.content != null || config.managedSource?.sealed))
        .map(config => ({ id: config.id, name: config.name,
          reason: config.subscription?.pendingApply ? '应用结果尚未确认' : null })),
      runtime: { state, coreInstanceId: platform.coreInstanceId ?? null,
        configRevision: platform.configRevision ?? null, managedPid: null },
      blockedReason: target.managedSource ? '插件托管配置必须由所属插件删除' : null,
      pending: Boolean(app.pendingProxyConfigActivation || target.subscription?.pendingApply),
      overrideCount: Number(target.preserveRules != null) + Number((target.dnsPreference ?? 'auto') !== 'auto'),
    };
  },
  async commit(input) {
    const preview = await profileRemovalGateway.preview(input.targetId);
    if (preview.blockedReason || preview.pending || (input.action.kind === 'stop' && preview.runtime.state === 'platform_unknown')) {
      throw { code: 'conflict', message: preview.blockedReason ?? '无法确认运行状态，未删除配置' };
    }
    if (input.guard !== preview.guard || !removalInput(preview, input.action)) {
      throw { code: 'conflict', message: '配置已变化，请重新确认删除范围' };
    }
    const result = await removeProxyConfig({ id: input.targetId,
      replacementId: input.action.kind === 'replace' ? input.action.replacementId : undefined,
      expectedRevision: Number(preview.targetVersion), expectedActive: preview.active,
    });
    return { status: 'confirmed', message: '已删除配置', removedId: result.removedId,
      replacementId: result.wasActive ? result.nextActiveId ?? null : null,
      runtimeStopped: result.stoppedRuntime || preview.runtime.state === 'offline' };
  },
  async reconcile(id) {
    const configs = await listProxyConfigs();
    const exists = configs.some(cfg => cfg.id === id);
    // Absence from a list is not a receipt for the admitted replacement or stop.
    return { status: 'unconfirmed', message: exists
      ? '配置仍在列表中，无法确认原操作' : '配置已不在列表中，但未收到原操作的确认回执',
      removedId: null, replacementId: null, runtimeStopped: false };
  },
};
