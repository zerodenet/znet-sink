import { test, expect } from '@playwright/test';

test.beforeEach(async ({ page }) => {
  page.on('pageerror', (error) => console.error('UI fixture runtime error:', error));
  // The fixture has no reason to contact anything outside its static UI server.
  await page.route('**/*', (route) => {
    if (new URL(route.request().url()).hostname === '127.0.0.1') return route.continue();
    throw new Error(`Unexpected external UI-fixture request: ${route.request().url()}`);
  });
  await page.addInitScript(() => localStorage.setItem('znet-rules-view-mode', 'card'));
  await page.goto('/');
  await expect(page.locator('main')).toHaveCSS('display', 'flex');
});

test.afterEach(async ({ page }, testInfo) => {
  if (testInfo.status !== testInfo.expectedStatus) {
    console.error('UI failure geometry:', JSON.stringify(await page.locator(
      '[data-slot="select-content"], [data-select-viewport], [data-bits-floating-content-wrapper], [data-slot="dialog-content"], [aria-label="长菜单"]',
    ).evaluateAll((nodes) => nodes.map((node) => {
      const style = getComputedStyle(node);
      return {
        slot: node.getAttribute('data-slot') ?? node.getAttribute('data-select-viewport'),
        rect: node.getBoundingClientRect().toJSON(),
        maxHeight: style.maxHeight,
        available: style.getPropertyValue('--bits-floating-available-height'),
        position: style.position,
        transform: style.transform,
        translate: style.translate,
        inlineStyle: node.getAttribute('style'),
        scrollHeight: node.scrollHeight,
        scrollTop: node.scrollTop,
      };
    }))));
    console.error('UI failure accessibility snapshot:', await page.locator('body').ariaSnapshot());
  }
});

test('long menus fit a short window and keyboard selection works', async ({ page }) => {
  await page.setViewportSize({ width: 650, height: 480 });
  await page.getByRole('button', { name: '更多选项' }).click();
  await expect(page.getByRole('dialog')).toHaveCSS('position', 'fixed');
  const trigger = page.getByRole('button', { name: '长菜单' });
  await trigger.click();
  const menu = page.getByRole('listbox');
  await expect(menu).toBeVisible();
  await expect(menu).not.toHaveCSS('max-height', 'none');
  await expect(menu).toHaveCSS('z-index', '1100');
  await expect.poll(async () => {
    const bounds = await menu.boundingBox();
    return {
      bounds,
      topInside: bounds !== null && bounds.y >= 0,
      bottomInside: bounds !== null && bounds.y + bounds.height <= 480,
      leftInside: bounds !== null && bounds.x >= 0,
      rightInside: bounds !== null && bounds.x + bounds.width <= 650,
    };
  }).toMatchObject({ topInside: true, bottomInside: true, leftInside: true, rightInside: true });
  await page.keyboard.press('End');
  await page.keyboard.press('Enter');
  await expect(trigger).toHaveText('选项 79');
  await expect(page.getByRole('dialog')).toBeVisible();
});

test('choice controls retain native keyboard semantics and disabled inputs', async ({ page }) => {
  const check = page.getByRole('checkbox', { name: '保留来源' });
  await check.focus();
  await page.keyboard.press('Space');
  await expect(check).toBeChecked();
  const radio = page.getByRole('radio', { name: '保留配置' });
  await radio.focus();
  await page.keyboard.press('ArrowRight');
  await expect(page.getByRole('radio', { name: '删除配置' })).toBeChecked();
  await expect(page.getByRole('button', { name: '禁用操作' })).toBeDisabled();
  await expect(page.getByRole('textbox', { name: '禁用输入' })).toBeDisabled();
});
