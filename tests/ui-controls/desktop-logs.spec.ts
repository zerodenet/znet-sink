import { test, expect, type Page } from '@playwright/test';

interface LogCall {
  command: string;
  args: Record<string, any>;
}

async function instrument(page: Page) {
  await page.addInitScript(() => {
    const win = window as unknown as {
      __logCalls: LogCall[];
      __logSaveMode: 'saved' | 'cancelled' | 'failed';
      __TAURI_INTERNALS__: {
        invoke: (command: string, args?: Record<string, any>) => Promise<unknown>;
      };
    };
    win.__logCalls = [];
    win.__logSaveMode = 'saved';
    win.__TAURI_INTERNALS__ = {
      invoke: async (command, args = {}) => {
        win.__logCalls.push({ command, args });
        if (command === 'log_copy_raw') {
          const request = args.request as { items: unknown[]; partial: boolean };
          return {
            status: 'copied',
            count: request.items.length,
            bytes: 128,
            partial: request.partial,
            path: null,
          };
        }
        if (command === 'log_save_raw') {
          const request = args.request as { items: unknown[]; partial: boolean };
          if (win.__logSaveMode === 'cancelled') {
            return { status: 'cancelled', count: request.items.length, bytes: 0, partial: request.partial, path: null };
          }
          if (win.__logSaveMode === 'failed') {
            throw { code: 'internal', message: '磁盘写入失败，未写入文件' };
          }
          return {
            status: 'saved',
            count: request.items.length,
            bytes: 512,
            partial: request.partial,
            path: '/fixture/znet-raw-logs.json',
          };
        }
        if (command === 'log_export_preview') {
          const request = args.request as { items: unknown[]; partial: boolean };
          return {
            planId: 'fixture-desktop-plan',
            createdAtUnixMs: '1',
            expiresAtUnixMs: '2',
            bytes: 150,
            count: request.items.length,
            classifiedCount: 0,
            unclassifiedCount: request.items.length,
            partial: request.partial,
            scope: { profileId: null, configRevision: '1', clientInstanceId: '1' },
          };
        }
        if (command === 'log_export_deliver') return { status: 'copied', document: null };
        if (command === 'log_export_discard') return;
        throw new Error(`unexpected RPC ${command}`);
      },
    };
  });
}

test('desktop raw copy actions copy directly, support repeats, and keep the redacted export separate', async ({ page }) => {
  await instrument(page);
  await page.goto('/?panel=profiles-shell&log-design&native-documents=desktop');
  await page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { name: '日志', exact: true }).click();
  const search = page.getByRole('textbox', { name: '搜索已加载日志' });
  await expect(page.locator('.log-row').first()).toBeVisible();

  // Uncategorized error with real message and structured fields.
  await search.fill('订阅更新失败');
  await expect(page.locator('.log-row')).toHaveCount(1);
  const rowCopy = page.getByRole('button', { name: '复制日志 #6', exact: true });
  await rowCopy.click();
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.locator('.copy-feedback')).toContainText('已复制日志 #6（原始正文与字段）');
  await rowCopy.click();
  await page.getByRole('button', { name: '复制最近错误', exact: true }).click();
  await page.getByRole('button', { name: '复制筛选结果', exact: true }).click();
  await expect(page.locator('.copy-feedback')).toContainText('已复制 1 条原始日志（含正文与字段）');

  const calls = await page.evaluate(() => (window as unknown as { __logCalls: LogCall[] }).__logCalls);
  const copies = calls.filter(call => call.command === 'log_copy_raw');
  expect(copies).toHaveLength(4);
  for (const copy of copies) {
    expect(copy.args.request.items).toEqual([
      { id: '6', occurredAtUnixMs: String(1791509837208 + 6000) },
    ]);
    expect(copy.args.request.searchApplied).toBe(true);
    expect(JSON.stringify(copy.args.request)).not.toContain('订阅更新失败');
    expect(JSON.stringify(copy.args.request)).not.toContain('transport');
  }
  expect(calls.some(call => call.command === 'log_export_preview')).toBe(false);

  // Raw actions did not change the filter or drop the row.
  await expect(search).toHaveValue('订阅更新失败');
  await expect(page.locator('.log-row')).toHaveCount(1);

  // Redacted export stays a separate, explicitly chosen action.
  await page.getByRole('button', { name: '脱敏导出', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '固定脱敏日志范围' });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('脱敏导出不会携带原始正文、任意字段、帧 payload 或搜索原文');
  await expect(dialog.getByRole('article', { name: '固定脱敏日志预览' })).toContainText('1 条日志');
  await expect(dialog.getByRole('button', { name: '系统分享原快照', exact: true })).toHaveCount(0);
  await expect(dialog.getByRole('button', { name: '保存原快照', exact: true })).toHaveCount(0);
  await dialog.getByRole('button', { name: '复制原脱敏快照', exact: true }).click();
  await expect(dialog).toContainText('脱敏日志已复制；原始正文和任意字段未交付');
  await dialog.getByRole('button', { name: '返回日志', exact: true }).click();
  await expect(search).toHaveValue('订阅更新失败');
  await expect(page.locator('.log-row')).toHaveCount(1);
});

test('desktop raw save dialog explains partial scope and keeps filter on cancel or failure', async ({ page }) => {
  await instrument(page);
  await page.goto('/?panel=profiles-shell&native-documents=desktop');
  await page.getByRole('navigation', { name: '主导航' }).getByRole('tab', { name: '日志', exact: true }).click();
  const search = page.getByRole('textbox', { name: '搜索已加载日志' });
  await expect(page.locator('.log-row').first()).toBeVisible();
  await search.fill('日志 4999');
  await expect(page.locator('.log-row')).toHaveCount(1);

  await page.getByRole('button', { name: '保存日志', exact: true }).click();
  const dialog = page.getByRole('dialog', { name: '保存原始日志' });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('当前可见 1 条');
  await expect(dialog).toContainText('还有更早日志未加载');
  await expect(dialog).toContainText('仅保存当前已加载的筛选结果');
  await expect(dialog).toContainText('原始日志正文');

  // Cancel is not reported as success and keeps the filter.
  await page.evaluate(() => { (window as unknown as { __logSaveMode: string }).__logSaveMode = 'cancelled'; });
  await dialog.getByRole('button', { name: '选择保存位置并保存', exact: true }).click();
  await expect(dialog).toContainText('已取消保存，未写入文件');
  await expect(page.locator('.copy-feedback')).not.toContainText('已保存');
  await expect(search).toHaveValue('日志 4999');

  // Failure is visible and does not close the dialog or drop state.
  await page.evaluate(() => { (window as unknown as { __logSaveMode: string }).__logSaveMode = 'failed'; });
  await dialog.getByRole('button', { name: '选择保存位置并保存', exact: true }).click();
  await expect(dialog).toContainText('磁盘写入失败，未写入文件');
  await expect(page.locator('.copy-feedback')).not.toContainText('已保存');
  await expect(search).toHaveValue('日志 4999');
  await expect(page.locator('.log-row')).toHaveCount(1);

  // Saved receipt confirms local save with the partial range.
  await page.evaluate(() => { (window as unknown as { __logSaveMode: string }).__logSaveMode = 'saved'; });
  await dialog.getByRole('button', { name: '选择保存位置并保存', exact: true }).click();
  await expect(dialog).toHaveCount(0);
  await expect(page.locator('.copy-feedback')).toContainText('已保存 1 条原始日志到本机（仅当前已加载部分）');
  await expect(search).toHaveValue('日志 4999');
  await expect(page.locator('.log-row')).toHaveCount(1);

  const calls = await page.evaluate(() => (window as unknown as { __logCalls: LogCall[] }).__logCalls);
  const saves = calls.filter(call => call.command === 'log_save_raw');
  expect(saves).toHaveLength(3);
  for (const save of saves) {
    expect(save.args.request.partial).toBe(true);
    expect(save.args.request.items).toHaveLength(1);
    expect(save.args.request.items[0].id).toBe('4999');
    expect(JSON.stringify(save.args.request)).not.toContain('日志 4999');
  }
});
