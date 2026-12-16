import { expect, test } from '@playwright/test';
import { LONG_PROFILE_NAME, openMobileMenusFixture } from './mobile-v2-menus-fixture';

const notice = '删除此配置会一并删除本地订阅设置和来源地址记录，不会取消远端订阅。';

for (const action of ['inactive', 'replace', 'stop']) {
  test('subscription removal notice: ' + action, async ({ page }) => {
    await openMobileMenusFixture(page, { detailSubscriptionId: 'detail' });
    await page.evaluate(active => {
      const host = (window as unknown as { __TAURI_INTERNALS__: {
        invoke(cmd: string, args?: object): Promise<unknown>;
      } }).__TAURI_INTERNALS__;
      const invoke = host.invoke;
      host.invoke = async (cmd, args) => {
        const result = await invoke(cmd, args);
        if (cmd === 'gui_mobile_platform_snapshot') return { ...result as object, kernelState: 'ready' };
        return active && cmd === 'app_config_get' ? { ...result as object, activeProxyConfigId: 'detail' } : result;
      };
      (window as unknown as { __mobileUiPolishFixture: { openSheet(sheet: object): void } })
        .__mobileUiPolishFixture.openSheet({ kind: 'profile-delete', profileId: 'detail', profileName: '测试' });
    }, action !== 'inactive');
    const dialog = page.getByRole('dialog');
    if (action === 'inactive') await expect(dialog).toContainText('确定删除');
    else await dialog.getByText(action === 'replace' ? '切换为其他配置并删除' : '停止代理并删除', { exact: true }).click();
    expect(await dialog.getByText(notice, { exact: true }).count()).toBe(1);
    await dialog.getByRole('button', { name: '取消' }).click();
    await expect(dialog).toBeHidden();
  });
}

for (const entry of ['detail', 'more']) {
  test('delete history stays anonymous: ' + entry, async ({ page }) => {
    let logHits = 0;
    page.on('console', msg => { if (msg.text().includes(LONG_PROFILE_NAME)) logHits++; });
    await page.addInitScript(name => {
      let hits = 0;
      for (const method of ['pushState', 'replaceState'] as const) {
        const write = history[method].bind(history);
        history[method] = (...args: Parameters<History['pushState']>) => {
          if (JSON.stringify(args).includes(name)) hits++;
          write(...args);
        };
      }
      Object.defineProperty(window, 'deleteHistoryHits', { get: () => hits });
      window.addEventListener('fixture-remove', () => document.body.dataset.removed = 'yes');
    }, LONG_PROFILE_NAME);
    const profileId = 'prof-2';
    await openMobileMenusFixture(page, entry === 'detail'
      ? { route: 'profile-detail', routeParams: { profileId } }
      : { sheet: { kind: 'profile-more', profileId } });
    await page.getByRole('button', { name: entry === 'detail' ? '删除配置' : '删除', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: '删除配置' });
    const check = async () => {
      await expect(dialog).toContainText('确定删除');
      expect(await dialog.evaluate((el, name) => el.textContent?.includes(name), LONG_PROFILE_NAME)).toBe(true);
      await expect(dialog.getByText(notice)).toHaveCount(0);
      expect.soft(await page.evaluate(name => Number(JSON.stringify(history.state).includes(name)), LONG_PROFILE_NAME)).toBe(0);
      expect.soft(await page.evaluate(() => Object.keys(history.state.sheet).sort())).toEqual(['kind', 'profileId']);
    };
    await check();
    await page.goBack();
    await expect(dialog).toBeHidden();
    expect(await page.evaluate(name => Number(JSON.stringify(history.state).includes(name)), LONG_PROFILE_NAME)).toBe(0);
    await page.goForward();
    await check();
    await dialog.getByRole('button', { name: '取消' }).click();
    await expect(dialog).toBeHidden();
    expect(await page.evaluate(() => document.body.dataset.removed)).toBeUndefined();
    expect(await page.evaluate(() => Reflect.get(window, 'deleteHistoryHits'))).toBe(0);
    expect(logHits).toBe(0);
  });
}
