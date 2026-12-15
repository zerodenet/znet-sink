import { expect, test, type Page } from '@playwright/test';
import { openMobileMenusFixture } from './mobile-v2-menus-fixture';

type Harness = Window & {
  __mobileUiPolishFixture: { openPage(name: string, params: { profileId: string }): void };
};

const open = (page: Page, name: string) => page.evaluate(name =>
  (window as unknown as Harness).__mobileUiPolishFixture.openPage(name, { profileId: 'detail' }), name);
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });

test('DNS menu updates the draft and returning to auto clears the edit', async ({ page }) => {
  await openMobileMenusFixture(page, { detailSubscriptionId: 'detail' });
  await open(page, 'profile-detail');
  await page.getByRole('button', { name: /^高级选项/ }).click();
  const dns = button(page, 'DNS 来源');
  const save = button(page, '保存');
  await expect(save).toBeDisabled();
  for (const label of ['客户端', '配置自带', '自动']) {
    await dns.click();
    await page.getByRole('option', { name: label, exact: true }).click();
    await expect(dns).toHaveText(label);
    await expect(save).toBeEnabled({ enabled: label !== '自动' });
    await dns.click();
    await expect(page.getByRole('option', { selected: true })).toHaveText(label);
    await page.keyboard.press('Escape');
  }
});

for (const theme of ['light', 'dark'] as const) {
  test(`DNS menu cancels without editing on a narrow ${theme} subscription`, async ({ page }, testInfo) => {
    await openMobileMenusFixture(page, { detailSubscriptionId: 'detail', theme, width: 320 });
    await open(page, 'profile-detail');
    await page.getByRole('button', { name: /^高级选项/ }).click();
    const dns = button(page, 'DNS 来源');
    await dns.scrollIntoViewIfNeeded();
    expect(await dns.evaluate(el => el.clientWidth >= el.scrollWidth && el.getBoundingClientRect().height >= 44)).toBe(true);
    await dns.press('Enter');
    const menu = page.getByRole('listbox');
    await expect(menu).toHaveAttribute('data-variant', 'mobile');
    await expect(menu.getByRole('option')).toHaveText(['自动', '客户端', '配置自带']);
    await expect(menu.getByRole('option', { selected: true })).toHaveText('自动');
    await expect(menu).toBeInViewport({ ratio: 1 });
    expect(await menu.getByRole('option').evaluateAll(items => items.every(el => el.clientHeight >= 44))).toBe(true);
    await testInfo.attach(`dns-${theme}`, { body: await page.screenshot(), contentType: 'image/png' });
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
    await expect(dns).toBeFocused();
    await dns.press('Enter');
    await expect(menu.getByRole('option', { selected: true })).toHaveText('自动');
    await page.evaluate(() => window.dispatchEvent(new Event('mobile:back', { cancelable: true })));
    await expect(menu).toHaveCount(0);
    await expect(dns).toBeFocused();
    await expect(dns).toHaveText('自动');
    await expect(button(page, '保存')).toBeDisabled();
  });
}
