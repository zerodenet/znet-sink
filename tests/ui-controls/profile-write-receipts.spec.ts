import { expect, test } from '@playwright/test';
import { openMobileMenusFixture } from './mobile-v2-menus-fixture';

const scenarios = [
  'failed', 'unknown', 'missing', 'invalid', 'incomplete', 'mixed', 'duplicate',
  'stop', 'replace', 'lost', 'wrong-action', 'refused', 'contradictory', 'unguarded',
] as const;
type Scenario = typeof scenarios[number];

for (const scenario of scenarios) {
  test(`profile write admission: ${scenario}`, async ({ page }) => {
    await openMobileMenusFixture(page);
    const result = await page.evaluate(async (mode: Scenario) => {
      // Use the modules already loaded by the shell, not the desktop fixture aliases.
      const loaded = (suffix: string) => {
        const entry = performance.getEntriesByType('resource').find(e => new URL(e.name).pathname.endsWith(suffix));
        if (!entry) throw new Error('Missing shell module: ' + suffix);
        return import(entry.name);
      };
      const config: typeof import('../../src/lib/services/config') = await loaded('/services/config.ts');
      const { mobileApp }: typeof import('../../src/lib/features/mobile-v2/state.svelte') = await loaded('/mobile-v2/state.svelte.ts');
      const host = (window as unknown as { __TAURI_INTERNALS__: { invoke(cmd: string, args?: unknown): Promise<unknown> } }).__TAURI_INTERNALS__;
      const invoke = host.invoke;
      const calls: string[] = [];
      host.invoke = async (cmd, args) => {
        if (cmd === 'gui_mobile_platform_snapshot') return { ...await invoke(cmd, args) as object, kernelState: 'ready' };
        if (cmd === 'proxy_config_remove') {
          calls.push('remove');
          if (mode === 'lost') throw new Error('合成诊断哨兵');
          throw { code: mode === 'stop' ? 'config_apply_not_submitted' : 'config_apply_failed', message: '合成诊断哨兵' };
        }
        if (cmd === 'proxy_config_sync_all_subscriptions') {
          calls.push('batch');
          const item = { id: 'pending', name: '', message: '未完成' };
          const failed = { ...item, status: 'failed' };
          const errors = mode === 'mixed' ? [failed, { ...item, id: 'paused', status: 'unknown' }]
            : mode === 'duplicate' ? [failed, failed] : mode === 'missing' ? [item]
            : mode === 'incomplete' ? [{ ...failed, message: undefined }] : [{ ...item, status: mode }];
          return { total: errors.length + 1, succeeded: 1, failed: errors.length, errors };
        }
        if (cmd === 'proxy_config_set_active') {
          calls.push('switch');
          return { trigger: 'switch-config', profileId: 'prof-2', status: 'failed',
            coreInstanceId: mode === 'contradictory' ? 'instance' : null,
            configRevision: mode === 'unguarded' ? '2' : null };
        }
        return invoke(cmd, args);
      };
      const guard = { expectedActiveId: 'prof-1', expectedRevision: 2, expectedSelectionGeneration: 0 };
      const select = () => config.setActiveProxyConfig('prof-2', mode === 'unguarded' ? undefined : guard);
      const failure = (error: unknown) => {
        if (JSON.stringify(error).includes('合成诊断哨兵')) throw new Error('private diagnostic exposed');
        return (error as { code: string }).code;
      };
      if (mode === 'stop' || mode === 'replace' || mode === 'lost' || mode === 'wrong-action') {
        const gateway = mobileApp.createProfileRemovalGateway();
        const { targetId, guard } = await gateway.preview('prof-1');
        const code = await gateway.commit({ targetId, guard, action: mode === 'stop' || mode === 'wrong-action' ? { kind: 'stop' }
          : { kind: 'replace', replacementId: 'prof-2' } }).catch(failure);
        await gateway.reconcile(targetId);
        const preview = await gateway.preview(targetId);
        return { calls, code, locked: config.profileWriteUnconfirmed(null), pending: preview.pending };
      }
      if (mode === 'refused' || mode === 'contradictory' || mode === 'unguarded') {
        return { code: await select().catch(failure), calls, locked: config.profileWriteUnconfirmed(null) };
      }
      const batch = await config.syncAllSubscriptionConfigs().then(result => result.failed, failure);
      const locked = config.profileWriteUnconfirmed(null);
      const failedLocked = config.profileWriteUnconfirmed('pending');
      await select().catch(failure);
      return { calls, locked, failedLocked, batch };
    }, scenario);
    if (['stop', 'replace', 'lost', 'wrong-action'].includes(scenario)) {
      const lost = scenario === 'lost' || scenario === 'wrong-action';
      expect(result).toEqual({ calls: ['remove'], code: lost ? 'config_apply_uncertain' : 'conflict', locked: lost, pending: lost });
    } else if (['refused', 'contradictory', 'unguarded'].includes(scenario)) {
      const locked = scenario !== 'refused';
      expect(result).toEqual({ calls: ['switch'], code: locked ? 'config_apply_uncertain' : 'config_apply_failed', locked });
    } else {
      const locked = scenario !== 'failed';
      const batch = scenario === 'mixed' ? 2 : ['failed', 'unknown'].includes(scenario) ? 1 : 'config_apply_uncertain';
      expect(result).toEqual({ calls: locked ? ['batch'] : ['batch', 'switch'], locked, failedLocked: locked && scenario !== 'mixed', batch });
    }
  });
}
