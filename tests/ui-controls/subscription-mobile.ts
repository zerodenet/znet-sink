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
    const rows = await invoke('proxy_config_list') as Array<Record<string, unknown>>;
    const sub = { enabled: true, updateIntervalSecs: 3600, format: 'auto',
      url: new URL('/sample', location.origin).href, ...fields };
    Object.assign(rows[0], { revision: 1, subscription: sub });
    const log = { writes: [] as unknown[], reads: 0 };
    bridge.invoke = async (command, args) => {
      if (command === 'proxy_config_list') {
        log.reads++;
        return structuredClone(rows);
      }
      if (command === 'proxy_config_get') return structuredClone(rows.find(row => row.id === args?.id));
      if (command.startsWith('proxy_config_')) {
        log.writes.push([command, args?.id]);
        if (command === 'proxy_config_sync_subscription') {
          Object.assign(sub, { nodeCount: 17, pendingApply: { candidateRevision: 2, startedAtUnixMs: 100 } });
          rows[0].revision = 3;
          throw { code: 'config_apply_uncertain', message: '结果未知 private-canary' };
        }
        throw new Error(command);
      }
      return invoke(command, args);
    };
    shell.openPage('profile-detail', { profileId: 'prof-1' });
    return log;
  }, fields);
  await expect(page.locator('[data-active-route="profile-detail"]')).toBeVisible();
  await expect(page.getByText('远程订阅', { exact: true })).toBeVisible();
  return calls;
}
