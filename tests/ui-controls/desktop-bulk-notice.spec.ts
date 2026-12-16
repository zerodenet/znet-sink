import { expect, test } from '@playwright/test';
import type { SyncAllOutcome } from '../../src/lib/types/domain';

const failed = { id: 'private-a', name: 'private-name', message: 'private-detail', status: 'failed' } as const;
const unknown = { ...failed, id: 'private-b', status: 'unknown' } as const;

for (const { errors, expected } of [
  { errors: [failed, unknown], expected: '订阅更新：成功 1/3，失败 1，结果未知 1。请刷新配置列表核对。' },
  { errors: [unknown], expected: '订阅更新：成功 2/3，失败 0，结果未知 1。请刷新配置列表核对。' },
  { errors: [failed], expected: '更新完成：成功 2/3，失败 1' },
  { errors: [], expected: '已更新 3 份订阅配置' },
]) {
  test('desktop bulk notice: ' + expected, async ({ page }) => {
    const result: SyncAllOutcome = { total: 3, succeeded: 3 - errors.length, failed: errors.length, errors };
    // The desktop fixture returns an empty batch. Override only that export for this page.
    await page.route(/\/config\.ts(?:\?t=\d+)?$/, async route => {
      if (new URL(route.request().url()).pathname !== '/config.ts') return route.continue();
      await route.fulfill({
        contentType: 'application/javascript',
        body: `export * from '/config.ts?bulk-fixture';
          export const syncAllSubscriptionConfigs = async () => (${JSON.stringify(result)});`,
      });
    });
    await page.goto('/?panel=profiles&mode=unified');
    await page.getByRole('button', { name: '更新全部订阅' }).click();
    const notice = page.getByRole('status').filter({ has: page.locator('.toast-msg') });
    await expect(notice.locator('.toast-msg')).toHaveText(expected);
    await expect(notice).not.toContainText('private-');
    if (errors.length) await expect(notice).toContainText('警告');
  });
}
