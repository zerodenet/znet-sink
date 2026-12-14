import { expect, test, type Page } from '@playwright/test';

test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

async function open(page: Page, scenario = '') {
  await page.route('https://**/*', (route) => route.abort());
  await page.goto(`/mobile-v2-update-confirmation.html?scenario=${scenario}`);
  const check = page.getByRole('button', { name: '检查更新', exact: true });
  await expect(check).toBeEnabled();
  await expect(page.getByRole('button', { name: '更新渠道' })).toHaveText('稳定版');
  return { check, dialog: page.getByRole('dialog', { name: '发现新版本' }), download: page.getByRole('button', { name: '下载更新', exact: true }) };
}

async function updateCalls(page: Page) {
  return page.evaluate(() => window.androidUpdateFixture.calls.filter((call) => call.command.startsWith('mobile_app_update_') && call.command !== 'mobile_app_update_status'));
}

test('manual check and download share one review; cancel, Escape, outside tap and Android Back do not dispatch', async ({ page }) => {
  const { check, dialog, download } = await open(page);
  await check.evaluate((button: HTMLButtonElement) => { button.click(); button.click(); });
  await expect(dialog).toBeVisible();
  await expect(dialog).toContainText('1.0.0');
  await expect(dialog).toContainText('1.1.0');
  await expect(dialog).toContainText('67.1 MB');
  expect(await page.evaluate(() => window.androidUpdateFixture.calls.filter((c) => c.command === 'mobile_release_catalog' && c.args.source === 'client').length)).toBe(1);
  expect(await updateCalls(page)).toEqual([]);
  await dialog.getByRole('button', { name: '取消' }).click();
  await expect(dialog).toBeHidden();
  await expect(check).toBeFocused();

  await download.click();
  await expect(dialog).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(download).toBeFocused();

  await download.click();
  await expect(dialog).toBeVisible();
  expect(await page.evaluate(() => window.dispatchEvent(new CustomEvent('mobile:back', { cancelable: true })))).toBe(false);
  await expect(dialog).toBeHidden();

  await download.click();
  await expect(dialog).toBeVisible();
  await page.locator('[data-slot="dialog-overlay"]').click({ position: { x: 8, y: 8 } });
  await expect(dialog).toBeHidden();
  expect(await updateCalls(page)).toEqual([]);
});

test('one tap dispatches one owned download, never installation; live page progress prevents repeat review', async ({ page }) => {
  const { check, dialog, download } = await open(page, 'validated-304');
  await check.click();
  await expect(dialog).toBeVisible();
  await dialog.getByRole('button', { name: '确认更新' }).evaluate((button: HTMLButtonElement) => { button.click(); button.click(); });
  await expect(dialog).toBeHidden();
  await expect(page.getByRole('status').filter({ hasText: '正在准备下载' })).toBeVisible();
  expect(await updateCalls(page)).toEqual([{
    command: 'mobile_app_update_download',
    args: { channel: 'stable', tag: 'v1.1.0', assetId: '56', expectedSha256: 'a'.repeat(64), operationId: expect.stringMatching(/^[0-9a-f-]{36}$/) },
  }]);
  await page.evaluate(() => window.androidUpdateFixture.patchUpdate({ state: 'downloading', downloadedBytes: '16777216' }));
  await check.click();
  await expect(page.getByText('25%', { exact: true })).toBeVisible();
  await expect(dialog).toBeHidden();
  await expect(download).toBeHidden();
  expect(await updateCalls(page)).toHaveLength(1);
});

for (const scenario of ['current', 'unknown-version', 'expired', 'no-compatible-apk', 'debug-build', 'unsupported', 'store', 'active', 'error']) {
  test(`no confirmation for ${scenario}`, async ({ page }) => {
    const { check, dialog, download } = await open(page, scenario);
    await check.click();
    await expect(check).toBeEnabled();
    await expect(dialog).toBeHidden();
    await expect(download).toBeHidden();
    if (scenario === 'current') await expect(page.getByRole('status').filter({ hasText: '当前已是最新版本' })).toBeVisible();
    expect(await updateCalls(page)).toEqual([]);
  });
}

test('automatic cache updates and kernel checks never open reviews; asset and channel changes retire old review', async ({ page }) => {
  const { dialog, download } = await open(page, 'auto');
  await expect(download).toBeVisible();
  await expect(dialog).toBeHidden();
  await page.getByRole('button', { name: '刷新最新内核版本' }).click();
  await expect(dialog).toBeHidden();

  await download.click();
  await expect(dialog).toBeVisible();
  await page.evaluate(() => window.androidUpdateFixture.publishCache('57'));
  await expect(dialog).toBeHidden();
  await download.click();
  await expect(dialog).toBeVisible();
  await page.evaluate(() => window.androidUpdateFixture.publishCache('57', false));
  await expect(dialog).toBeHidden();
  await expect(download).toBeHidden();

  await page.evaluate(() => window.androidUpdateFixture.publishCache('57'));
  await download.click();
  await expect(dialog).toBeVisible();
  await page.evaluate(() => window.androidUpdateFixture.publishCache('58', true, 'preview'));
  await expect(dialog).toBeHidden();
  await expect(page.getByRole('button', { name: '更新渠道' })).toHaveText('测试版');
  expect(await updateCalls(page)).toEqual([]);
});

test('confirm re-reads the native owner and cannot dispatch against a changed state', async ({ page }) => {
  const { check, dialog } = await open(page);
  await check.click();
  await expect(dialog).toBeVisible();
  await page.evaluate(() => window.androidUpdateFixture.patchUpdate({ state: 'queued', operationId: 'abcd1234-aaaa-bbbb-cccc-123456abcdef' }));
  await dialog.getByRole('button', { name: '确认更新' }).click();
  await expect(dialog).toBeHidden();
  await expect(page.getByRole('status').filter({ hasText: '正在准备下载' })).toBeVisible();
  expect(await updateCalls(page)).toEqual([]);
});

test('long versions and larger text fit a narrow mobile dialog without clipping either action', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 600 });
  const { check, dialog } = await open(page, 'long');
  await page.evaluate(() => { document.documentElement.style.fontSize = '22px'; });
  await check.click();
  await expect(dialog).toBeVisible();
  expect(await dialog.locator('[data-slot="dialog-body"]').evaluate((el) => el.scrollWidth - el.clientWidth)).toBe(0);
  for (const name of ['取消', '确认更新']) await expect(dialog.getByRole('button', { name })).toBeInViewport();
});
