import { expect, type Page } from '@playwright/test';
import { openMobileMenusFixture } from './mobile-v2-menus-fixture';

// Hydrate the existing shell's active profile through the actual mobile-v2 detail route.
export async function mobileDetail(page: Page, fields: Record<string, unknown>, height = 800) {
  await openMobileMenusFixture(page, { width: 320, height });
  const calls = await page.evaluateHandle(async fields => {
    const { __TAURI_INTERNALS__: bridge, __mobileUiPolishFixture: shell } = window as unknown as {
      __TAURI_INTERNALS__: { invoke(command: string, args?: Record<string, unknown>): Promise<unknown> };
      __mobileUiPolishFixture: { openPage(page: string, params: { profileId: string }): void };
    };
    const invoke = bridge.invoke;
    // Each detail scenario owns a snapshot; hydration is not a host write.
    const rows = structuredClone(await invoke('proxy_config_list')) as Array<{
      id: string; revision: number; subscription?: Record<string, unknown>;
    }>;
    const target = rows.find(row => row.id === 'prof-1');
    if (!target) throw new Error('Missing mobile subscription fixture profile');
    const sub = { enabled: true, updateIntervalSecs: 3600, format: 'auto',
      url: new URL('/sample', location.origin).href, ...fields };
    target.subscription = sub;
    const log = { writes: [] as unknown[], reads: 0, revision: target.revision };
    bridge.invoke = async (command, args) => {
      if (command === 'proxy_config_list') {
        log.reads++;
        return structuredClone(rows);
      }
      if (command === 'proxy_config_get') return structuredClone(rows.find(row => row.id === args?.id));
      if (command.startsWith('proxy_config_')) {
        log.writes.push([command, args?.id]);
        if (command === 'proxy_config_sync_subscription' && args?.id === target.id) {
          const candidateRevision = target.revision;
          Object.assign(sub, { nodeCount: 17, pendingApply: { candidateRevision, startedAtUnixMs: 100 } });
          target.revision++;
          log.revision = target.revision;
          throw { code: 'config_apply_uncertain', message: '结果未知 private-canary' };
        }
        throw new Error(command);
      }
      return invoke(command, args);
    };
    shell.openPage('profile-detail', { profileId: target.id });
    return log;
  }, fields);
  await expect(page.locator('[data-active-route="profile-detail"]')).toBeVisible();
  await expect(page.getByText('远程订阅', { exact: true })).toBeVisible();
  return calls;
}
