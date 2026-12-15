import { test, expect, type Locator, type Page } from '@playwright/test';
import { LONG_PROFILE_NAME, openMobileMenusFixture, seedStaticExitDraft, type MobileMenuTheme } from './mobile-v2-menus-fixture';

// Mobile v2 menus share one floating grammar: --m-elev surface, --m-line hairline, soft accent
// selected row with an accent check, no desktop scroll arrows. Width stays per menu.

const rgb = (el: Locator, prop: 'backgroundColor' | 'color' | 'borderTopColor') =>
  el.evaluate((node, p) => getComputedStyle(node)[p], prop);

const cssVar = (page: Page, name: string) =>
  page.evaluate((n) => {
    const probe = document.createElement('div');
    probe.style.color = `var(${n})`;
    document.body.append(probe);
    const value = getComputedStyle(probe).color;
    probe.remove();
    return value;
  }, name);

async function expectMobileMenuGrammar(page: Page, menu: Locator) {
  await expect(menu).toHaveAttribute('data-variant', 'mobile');
  expect(await rgb(menu, 'backgroundColor')).toBe(await cssVar(page, '--m-elev'));
  const dark = await page.evaluate(() => document.documentElement.dataset.mobileTheme === 'dark');
  expect(await rgb(menu, 'borderTopColor')).toBe(await cssVar(page, dark ? '--m-edge' : '--m-line'));
  await expect(menu.locator('[data-slot^="select-scroll-"]')).toHaveCount(0);
  const selected = menu.getByRole('option', { selected: true });
  if ((await selected.count()) > 0) {
    expect(await rgb(selected, 'backgroundColor')).toBe(await cssVar(page, '--m-blue-soft'));
    expect(await rgb(selected, 'color')).toBe(await cssVar(page, '--m-text'));
    expect(await rgb(selected.locator('.cn-select-item-indicator-icon'), 'color')).toBe(await cssVar(page, '--m-blue-text'));
  }
}

// macOS WebKit does not focus a button on mouse click, so there is nothing to restore after a
// click-opened menu. Android WebView is Chromium; the keyboard path is checked in both engines.
async function expectClickFocusRestored(trigger: Locator, browserName: string) {
  if (browserName !== 'webkit') await expect(trigger).toBeFocused();
}

const combos: Array<{ theme: MobileMenuTheme; width: number; desktopDark: boolean }> = [
  { theme: 'light', width: 390, desktopDark: true },
  { theme: 'dark', width: 360, desktopDark: false },
  { theme: 'orange', width: 360, desktopDark: true },
  { theme: 'pink', width: 390, desktopDark: false },
  { theme: 'lavender', width: 360, desktopDark: true },
  { theme: 'mint', width: 390, desktopDark: true },
  { theme: 'peach', width: 360, desktopDark: false },
];

test.describe('Mobile v2 menus', () => {
  for (const combo of combos) {
    test(`row selects share the mobile menu grammar (${combo.theme}, ${combo.width}px)`, async ({ page, browserName }) => {
      await openMobileMenusFixture(page, { ...combo, route: 'dns' });
      await page.getByRole('radio', { name: '真实 IP' }).click();
      const trigger = page.getByRole('button', { name: '默认 DNS', exact: true });
      await trigger.click();
      const menu = page.getByRole('listbox');
      await expectMobileMenuGrammar(page, menu);

      // Short menu: sized to content and aligned with the right-hand value trigger, not the screen.
      const menuBox = (await menu.boundingBox())!;
      const triggerBox = (await trigger.boundingBox())!;
      expect(menuBox.width).toBeLessThan(combo.width - 64);
      expect(Math.abs(menuBox.x + menuBox.width - (triggerBox.x + triggerBox.width))).toBeLessThanOrEqual(1);

      await page.keyboard.press('Escape');
      await expect(menu).toBeHidden();
      await expectClickFocusRestored(trigger, browserName);
    });
  }

  test('Android back with an open menu closes only the menu, then pops the page', async ({ page, browserName }) => {
    await openMobileMenusFixture(page, { theme: 'light', width: 360, route: 'app-bypass' });
    const trigger = page.getByRole('button', { name: '筛选应用', exact: true });
    await trigger.click();
    const menu = page.getByRole('listbox');
    await expect(menu).toBeVisible();
    await page.evaluate(() => window.dispatchEvent(new Event('mobile:back', { cancelable: true })));
    await expect(menu).toBeHidden();
    await expect(page.locator('[data-active-route="app-bypass"]')).toBeVisible();
    await expectClickFocusRestored(trigger, browserName);
    await page.evaluate(() => window.dispatchEvent(new Event('mobile:back', { cancelable: true })));
    await expect(page.locator('[data-active-route="root"]')).toBeVisible();
  });

  test('static exits offer four protocols and switching preserves the custom port', async ({ page }) => {
    await seedStaticExitDraft(page);
    await openMobileMenusFixture(page, { theme: 'mint', width: 360, height: 640, route: 'static-exit-proxy' });
    await page.getByRole('button', { name: /^示例落地 A/, expanded: false }).click();
    const trigger = page.getByRole('button', { name: '静态代理协议', exact: true });
    await trigger.press('Enter');
    const menu = page.getByRole('listbox');
    await expectMobileMenuGrammar(page, menu);
    const options = menu.getByRole('option');
    await expect(options).toHaveText(['HTTP', 'HTTPS', 'SOCKS5', 'SSH']);
    await expect(menu.getByRole('option', { selected: true })).toHaveText('SOCKS5');
    for (const option of await options.all()) await expect(option).toBeInViewport({ ratio: 0.99 });
    await menu.getByRole('option', { name: 'HTTPS', exact: true }).click();
    await expect(menu).toBeHidden();
    await expect(trigger).toBeFocused();
    await expect(trigger).toHaveText('HTTPS');
    const port = page.getByRole('textbox', { name: '端口' });
    await expect(port).toHaveValue('443');
    await trigger.press('Enter');
    await menu.getByRole('option', { name: 'HTTP', exact: true }).click();
    await expect(port).toHaveValue('8080');
    await port.fill('443'); // Common for HTTPS, but custom for HTTP.
    await trigger.press('Enter');
    await menu.getByRole('option', { name: 'SSH', exact: true }).click();
    await expect(trigger).toHaveText('SSH');
    await expect(port).toHaveValue('443');
  });

  test('update channel menu follows the mobile theme when the desktop class disagrees', async ({ page, browserName }) => {
    await openMobileMenusFixture(page, { theme: 'dark', desktopDark: false, width: 360, route: 'client-update' });
    const trigger = page.getByRole('button', { name: '更新渠道', exact: true });
    await trigger.click();
    const menu = page.getByRole('listbox');
    await expectMobileMenuGrammar(page, menu);
    await page.keyboard.press('Escape');
    await expect(menu).toBeHidden();
    await expectClickFocusRestored(trigger, browserName);
    await expect(page.locator('[data-active-route="client-update"]')).toBeVisible();
  });

  test('replacement field menu matches the field width, wraps long names and keeps disabled rows', async ({ page }) => {
    await page.addInitScript(() => {
      const removals: unknown[] = [];
      (window as any).removals = removals;
      window.addEventListener('fixture-remove', event => removals.push((event as CustomEvent).detail));
    });
    await openMobileMenusFixture(page, {
      theme: 'peach',
      width: 360,
      sheet: { kind: 'profile-delete', profileId: 'prof-1', profileName: '日常订阅' },
    });
    await page.getByText('切换为其他配置并删除').click();
    const trigger = page.getByRole('button', { name: '选择替代配置', exact: true });
    await trigger.click();
    const menu = page.getByRole('listbox');
    await expectMobileMenuGrammar(page, menu);
    const triggerBox = (await trigger.boundingBox())!;
    const menuBox = (await menu.boundingBox())!;
    expect(Math.abs(menuBox.x - triggerBox.x)).toBeLessThanOrEqual(1);
    expect(Math.abs(menuBox.width - triggerBox.width)).toBeLessThanOrEqual(1);
    const long = menu.getByRole('option', { name: LONG_PROFILE_NAME });
    const longBox = (await long.boundingBox())!;
    expect(longBox.height).toBeGreaterThan(44); // wraps instead of truncating or widening the menu
    expect(longBox.y + longBox.height).toBeLessThanOrEqual(menuBox.y + menuBox.height);
    expect(menuBox.y + menuBox.height).toBeLessThanOrEqual(800);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth)).toBe(0);
    await expect(menu.getByRole('option', { name: /日常订阅|未同步订阅|停用订阅|无正文托管/ })).toHaveCount(0);
    const blocked = menu.getByRole('option', { name: '待核对订阅（应用结果尚未确认）', exact: true });
    await expect(blocked).toHaveAttribute('data-disabled', '');
    const blockedBox = (await blocked.boundingBox())!;
    await page.mouse.click(blockedBox.x + blockedBox.width / 2, blockedBox.y + blockedBox.height / 2);
    await expect(menu).toBeVisible();
    await expect(trigger).toContainText('请选择替代配置');
    const confirm = page.getByRole('button', { name: '切换并删除', exact: true });
    await expect(confirm).toBeDisabled();
    await long.click();
    await expect(menu).toBeHidden();
    await expect(trigger).toContainText('机场订阅');
    await expect(trigger).toContainText(LONG_PROFILE_NAME);
    await expect(confirm).toBeEnabled();
    await page.evaluate(() => window.dispatchEvent(new Event('fixture-replacement-unavailable')));
    await confirm.click();
    await expect(page.getByRole('button', { name: '重新预检' })).toBeVisible();
    expect(await page.evaluate(() => (window as any).removals)).toEqual([]);
    await page.getByRole('button', { name: '重新预检' }).click();
    await page.getByText('切换为其他配置并删除').click();
    await trigger.click();
    await expect(long).toHaveCount(0);
    await menu.getByRole('option', { name: '备用本地配置' }).click();
    await confirm.click();
    await expect(confirm).toBeHidden();
    expect(await page.evaluate(() => (window as any).removals)).toEqual([
      { id: 'prof-1', replacementId: 'prof-3', expectedRevision: 2, expectedReplacementRevision: 2, expectedActive: true, expectedSelectionGeneration: 0 },
    ]);
  });

  test('replacement confirmation expires after an active selection ABA', async ({ page }) => {
    await openMobileMenusFixture(page, {
      sheet: { kind: 'profile-delete', profileId: 'prof-1', profileName: '日常订阅' },
    });
    await page.getByText('切换为其他配置并删除').click();
    await page.getByRole('button', { name: '选择替代配置', exact: true }).click();
    await page.getByRole('option', { name: '备用本地配置' }).click();
    await page.evaluate(() => {
      const host = (window as unknown as { __TAURI_INTERNALS__: {
        invoke(cmd: string, args?: object): Promise<unknown>;
      } }).__TAURI_INTERNALS__;
      const invoke = host.invoke;
      host.invoke = async (cmd, args) => {
        if (cmd === 'proxy_config_remove') document.body.dataset.unexpectedRemoval = 'true';
        const result = await invoke(cmd, args);
        return cmd === 'app_config_get' ? { ...result as object, selectionGeneration: 2 } : result;
      };
    });
    await page.getByRole('button', { name: '切换并删除', exact: true }).click();
    await expect(page.getByRole('button', { name: '重新预检' })).toBeVisible();
    expect(await page.evaluate(() => document.body.dataset.unexpectedRemoval)).toBeUndefined();
  });

  test('replacement with same ID but a newer revision requires another preview', async ({ page }) => {
    await openMobileMenusFixture(page, {
      sheet: { kind: 'profile-delete', profileId: 'prof-1', profileName: '日常订阅' },
    });
    await page.getByText('切换为其他配置并删除').click();
    await page.getByRole('button', { name: '选择替代配置', exact: true }).click();
    await page.getByRole('option', { name: '备用本地配置' }).click();
    await page.evaluate(() => {
      window.addEventListener('fixture-remove', () => document.body.dataset.unexpectedRemoval = 'true');
      window.dispatchEvent(new Event('fixture-replacement-edited'));
    });
    await page.getByRole('button', { name: '切换并删除', exact: true }).click();
    await expect(page.getByRole('button', { name: '重新预检' })).toBeVisible();
    expect(await page.evaluate(() => document.body.dataset.unexpectedRemoval)).toBeUndefined();
  });

  test('traffic period menu uses the shared surface and returns focus on close', async ({ page, browserName }) => {
    await openMobileMenusFixture(page, { theme: 'lavender', desktopDark: true, width: 360, route: 'traffic-stats' });
    const trigger = page.getByRole('button', { name: '统计周期', exact: true });
    await trigger.click();
    const menu = page.locator('[data-traffic-period-menu]');
    await expect(menu).toBeVisible();
    expect(await rgb(menu, 'backgroundColor')).toBe(await cssVar(page, '--m-elev'));
    expect(await rgb(menu, 'borderTopColor')).toBe(await cssVar(page, '--m-line'));
    const selected = menu.getByRole('option', { selected: true });
    expect(await rgb(selected, 'backgroundColor')).toBe(await cssVar(page, '--m-blue-soft'));
    expect(await rgb(selected, 'color')).toBe(await cssVar(page, '--m-text'));
    await trigger.press('Escape');
    await expect(menu).toBeHidden();
    await trigger.click();
    await menu.getByRole('option').nth(1).focus();
    await page.evaluate(() => window.dispatchEvent(new Event('mobile:back', { cancelable: true })));
    await expect(menu).toBeHidden();
    await expect(trigger).toBeFocused();
    await expect(page.locator('[data-active-route="traffic-stats"]')).toBeVisible();
    await trigger.click();
    await menu.getByRole('option').nth(1).click();
    await expect(menu).toBeHidden();
    await expectClickFocusRestored(trigger, browserName);
  });

  test('keyboard-opened menu returns focus to its trigger', async ({ page }) => {
    await seedStaticExitDraft(page);
    await openMobileMenusFixture(page, { theme: 'pink', width: 390, route: 'static-exit-proxy' });
    const trigger = page.getByRole('button', { name: '出口模式', exact: true });
    await trigger.focus();
    await trigger.press('Enter');
    const menu = page.getByRole('listbox');
    await expectMobileMenuGrammar(page, menu);
    await page.keyboard.press('Escape');
    await expect(menu).toBeHidden();
    await expect(trigger).toBeFocused();
    await expect(page.locator('[data-active-route="static-exit-proxy"]')).toBeVisible();
  });

  test('desktop select keeps the default popover grammar', async ({ page }) => {
    await page.goto('/?panel=profiles&mode=unified');
    const active = page.getByRole('article', { name: '配置 日常网络配置' });
    await active.getByRole('button', { name: '更多配置操作' }).click();
    await page.getByRole('dialog').getByRole('button', { name: '删除配置' }).click();
    await expect(page.getByRole('dialog', { name: '删除配置「日常网络配置」' })).toBeVisible();
    await page.getByRole('button', { name: '替代配置', exact: true }).click();
    const menu = page.getByRole('listbox');
    await expect(menu).toHaveAttribute('data-variant', 'default');
    await expect(menu).toHaveClass(/bg-popover/);
    await expect(menu).not.toHaveClass(/bg-m-elev/);
  });
});
