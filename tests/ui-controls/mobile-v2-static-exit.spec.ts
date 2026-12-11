import { expect, test, type Page } from '@playwright/test';
import { openMobileMenusFixture, seedStaticExitDraft, STATIC_EXIT_SEED, STATIC_EXIT_STORAGE_KEY } from './mobile-v2-menus-fixture';

const row = (page: Page, name: string, expanded?: boolean) =>
  page.getByRole('button', { name: new RegExp(`^${name}`), expanded });
const openPanels = (page: Page) => page.getByRole('region', { name: /^(示例落地|静态代理)/ });
const storedDraft = (page: Page) => page.evaluate((key) => JSON.parse(localStorage.getItem(key) ?? 'null'), STATIC_EXIT_STORAGE_KEY);

test('empty draft only offers Add; the first proxy opens in the shared mode card', async ({ page }) => {
  await openMobileMenusFixture(page, { route: 'static-exit-proxy' });
  const add = page.getByRole('button', { name: '添加代理' });
  const save = page.getByRole('button', { name: '保存', exact: true });
  const mode = page.getByRole('button', { name: '出口模式', exact: true });
  await expect(add).toBeVisible();
  await expect(save).toHaveCount(0);
  await expect(mode).toHaveCount(0);
  await expect(openPanels(page)).toHaveCount(0);
  expect(await storedDraft(page)).toBeNull();

  await add.click();
  const first = row(page, '静态代理 A');
  await expect(first).toBeFocused();
  await expect(first).toHaveAccessibleName(/当前/);
  await expect(first).toHaveAttribute('aria-expanded', 'true');
  const sharedCard = mode.locator('xpath=ancestor::*[@data-slot="card"][1]');
  await expect(sharedCard.getByRole('button', { name: '添加代理' })).toBeVisible();
  await expect(sharedCard.getByRole('button', { name: /^静态代理 A/ })).toBeVisible();
  await expect(save).toBeVisible();
  await expect(page.getByRole('button', { name: /^删除/ })).toHaveCount(0);
  const protocol = page.getByRole('button', { name: '静态代理协议', exact: true });
  await expect(protocol).toHaveText('SOCKS5');
  await expect(page.getByRole('textbox', { name: '端口' })).toHaveValue('1080');
  await protocol.press('Enter');
  const options = page.getByRole('listbox').getByRole('option');
  await expect(options).toHaveText(['HTTP', 'HTTPS', 'SOCKS5', 'SSH']);
  await options.getByText('SSH', { exact: true }).click();
  await expect(page.getByRole('textbox', { name: '端口' })).toHaveValue('22');

  await page.getByRole('button', { name: '收起', exact: true }).click();
  await expect(first).toHaveAttribute('aria-expanded', 'false');
  await expect(first).toBeFocused();
  expect(await storedDraft(page)).toBeNull();
});

test('chained relay and scope stay grouped; picking a rule previews its outlet without saving', async ({ page }) => {
  await seedStaticExitDraft(page);
  await openMobileMenusFixture(page, {
    route: 'static-exit-proxy',
    ruleSets: [
      { id: 'rule-1', name: '测试直连规则', commonBinding: { action: 'direct' } },
      { id: 'rule-2', name: '测试拒绝规则', commonBinding: { action: 'reject' } },
      { id: 'rule-3', name: '未绑定规则集' },
    ],
  });
  const mode = page.getByRole('button', { name: '出口模式', exact: true });
  const card = mode.locator('xpath=ancestor::*[@data-slot="card"][1]');
  const relay = card.getByRole('button', { name: '前置中转', exact: true });
  const scope = card.getByRole('button', { name: '生效范围', exact: true });
  await expect(relay).toBeVisible();
  await expect(scope).toBeVisible();
  await mode.press('Enter');
  await page.getByRole('option', { name: '代理模式', exact: true }).click();
  await expect(relay).toHaveCount(0);

  await row(page, '示例落地 A', false).click();
  await page.getByRole('textbox', { name: '服务器地址' }).fill('draft.example.net');
  const rulesLink = card.getByRole('button', { name: /^选择规则出口/ });
  await rulesLink.click();
  await expect(page.getByRole('heading', { name: '选择规则出口' })).toBeVisible();
  await expect(page.getByRole('button', { name: /^测试拒绝规则/ })).toBeDisabled();
  await expect(page.getByRole('button', { name: /^未绑定规则集/ })).toContainText('未确认');
  await page.getByRole('button', { name: /^测试直连规则/ }).click();
  await expect(rulesLink).toHaveAccessibleName(/预览：直连/);
  await expect(rulesLink).toBeFocused();
  await expect(scope).toHaveText('仅 AI 服务');
  await expect(mode).toHaveText('代理模式');
  await expect(page.getByRole('textbox', { name: '服务器地址' })).toHaveValue('draft.example.net');
  expect(await storedDraft(page)).toEqual(STATIC_EXIT_SEED);
});

test('accordion keeps per-proxy drafts and reveals a password only for its open row', async ({ page }) => {
  await seedStaticExitDraft(page);
  await openMobileMenusFixture(page);
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.getByRole('button', { name: /^静态出口代理/ }).click();

  const a = row(page, '示例落地 A');
  const b = row(page, '示例落地 B');
  const bCurrent = row(page, '示例落地 B HTTP 当前');
  const secret = page.getByLabel('密码', { exact: true });
  const unsaved = 'session-only-demo';
  await expect(a).toHaveAttribute('aria-expanded', 'false');
  await expect(bCurrent).toHaveAttribute('aria-expanded', 'false');
  await expect(openPanels(page)).toHaveCount(0);

  await a.focus();
  await a.press('Enter');
  await expect(a).toBeFocused();
  await expect(a).toHaveAttribute('aria-expanded', 'true');
  const chevron = a.locator('svg').last();
  await expect(chevron).toHaveCSS('transition-property', 'none');
  await expect(chevron).toHaveCSS('rotate', '180deg');
  await expect(bCurrent).toBeVisible();
  const panel = openPanels(page);
  await expect(panel).toHaveAttribute('id', (await a.getAttribute('aria-controls'))!);
  await expect(panel).toHaveAccessibleName('示例落地 A SOCKS5');
  await page.getByLabel('服务器地址', { exact: true }).fill('edited.example.net');
  await secret.fill(unsaved);
  await page.getByRole('button', { name: '显示密码' }).click();
  await expect(secret).toHaveAttribute('type', 'text');

  await b.click();
  await expect(openPanels(page)).toHaveCount(1);
  await expect(bCurrent).toHaveAttribute('aria-expanded', 'true');
  await expect(secret).toHaveAttribute('type', 'password');
  await expect(secret).toHaveValue('');
  await a.click();
  await expect(secret).toHaveAttribute('type', 'password');
  await expect(secret).toHaveValue(unsaved);
  await expect(page.getByLabel('服务器地址')).toHaveValue('edited.example.net');

  await secret.press('Escape');
  await expect(a).toBeFocused();
  await expect(row(page, '示例落地 A', false)).toBeVisible();
  await expect(secret).toHaveCount(0);
  await expect(page.getByRole('heading', { name: '静态出口代理' })).toBeVisible();
  expect(await storedDraft(page)).toEqual(STATIC_EXIT_SEED);

  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await expect(chevron).toHaveCSS('transition-duration', '0.15s');
  await a.press('Enter');
  await b.press('Enter');
  await b.press('Enter');
  await expect(openPanels(page)).toHaveCount(0);
  await expect(bCurrent).toBeFocused();
});

test('save opens and focuses the invalid row without selecting it; valid drafts read back collapsed', async ({ page }) => {
  await seedStaticExitDraft(page);
  await openMobileMenusFixture(page, { route: 'static-exit-proxy', theme: 'dark', width: 320, height: 640 });
  const a = row(page, '示例落地 A');
  const b = row(page, '示例落地 B');
  const port = page.getByRole('textbox', { name: '端口' });
  const save = page.getByRole('button', { name: '保存', exact: true });
  await a.click();
  const host = page.getByRole('textbox', { name: '服务器地址' });
  await host.fill('long-static-exit-hostname.example.net');
  const labelBox = (await page.getByText('服务器地址', { exact: true }).boundingBox())!;
  const hostBox = (await host.boundingBox())!;
  expect(labelBox.y + labelBox.height).toBeLessThanOrEqual(hostBox.y);
  expect(hostBox.width).toBeGreaterThan(220);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(320);

  await port.fill('65536');
  await b.click();
  await save.click();
  await expect(port).toBeFocused();
  await expect(port).toHaveAttribute('aria-invalid', 'true');
  await expect(port).toHaveAccessibleDescription(/示例落地 A 的端口.*65535/);
  await expect(page.getByRole('alert').filter({ hasText: '端口' })).toBeInViewport({ ratio: 1 });
  await expect(a).toHaveAttribute('aria-expanded', 'true');
  await expect(b).toHaveAccessibleName(/当前/);
  await expect(b).toHaveAttribute('aria-expanded', 'false');
  expect(await storedDraft(page)).toEqual(STATIC_EXIT_SEED);

  await port.fill('9443');
  await page.getByLabel('密码', { exact: true }).fill('local-demo-only');
  await expect(port).toHaveAttribute('aria-invalid', 'false');
  await page.getByRole('button', { name: '设为当前' }).click();
  await expect(a).toHaveAccessibleName(/当前/);
  await save.click();
  await expect(page.getByText('草稿已保存（不含密码）')).toBeVisible();
  const stored = await storedDraft(page);
  expect(stored.selectedProxyId).toBe('proxy-1');
  expect(stored.proxies[0]).toMatchObject({ host: 'long-static-exit-hostname.example.net', port: '9443' });
  expect(stored.proxies[0]).not.toHaveProperty('password');
  expect(stored).not.toHaveProperty('expandedProxyId');

  await openMobileMenusFixture(page, { route: 'static-exit-proxy' });
  await expect(a).toHaveAttribute('aria-expanded', 'false');
  await expect(a).toHaveAccessibleName(/当前/);
  await a.click();
  await expect(port).toHaveValue('9443');
  await expect(host).toHaveValue('long-static-exit-hostname.example.net');
  await expect(page.getByLabel('密码', { exact: true })).toHaveValue('');
});

test('legacy proxy round-trips and only changes protocol on explicit selection, keeping its port', async ({ page }) => {
  const first = { ...STATIC_EXIT_SEED.proxies[0], protocol: 'wireguard', port: '51820' };
  await seedStaticExitDraft(page, { ...STATIC_EXIT_SEED, proxies: [first, STATIC_EXIT_SEED.proxies[1]] });
  await openMobileMenusFixture(page, { route: 'static-exit-proxy' });
  const legacy = row(page, '示例落地 A WireGuard');
  await legacy.click();
  const trigger = page.getByRole('button', { name: '静态代理协议', exact: true });
  const port = page.getByRole('textbox', { name: '端口' });
  const save = page.getByRole('button', { name: '保存', exact: true });
  await expect(trigger).toHaveText('WireGuard');
  await expect(port).toHaveValue('51820');
  await trigger.press('Enter');
  await expect(page.getByRole('listbox').getByRole('option')).toHaveText(['HTTP', 'HTTPS', 'SOCKS5', 'SSH']);
  await page.keyboard.press('Escape');
  await expect(trigger).toHaveText('WireGuard');
  await save.click();
  expect((await storedDraft(page)).proxies[0]).toMatchObject(first);
  await openMobileMenusFixture(page, { route: 'static-exit-proxy' });
  await expect(legacy).toBeVisible();
  await legacy.click();
  await expect(port).toHaveValue('51820');
  await trigger.press('Enter');
  await page.getByRole('option', { name: 'HTTPS', exact: true }).click();
  await expect(trigger).toHaveText('HTTPS');
  await expect(port).toHaveValue('51820');
  await save.click();
  expect((await storedDraft(page)).proxies[0]).toMatchObject({ ...first, protocol: 'https' });
});

test('add opens without selecting; delete keeps current or falls back to its neighbor', async ({ page }) => {
  await seedStaticExitDraft(page);
  await openMobileMenusFixture(page, { route: 'static-exit-proxy' });
  const add = page.getByRole('button', { name: '添加代理' });
  const b = row(page, '示例落地 B');
  const c = row(page, '静态代理 C');
  await b.click();
  await expect(add).toBeInViewport({ ratio: 1 });
  await add.click();
  await expect(c).toHaveAttribute('aria-expanded', 'true');
  await expect(c).toBeFocused();
  await expect(b).toHaveAccessibleName(/当前/);
  await expect(b).toHaveAttribute('aria-expanded', 'false');
  await page.getByRole('button', { name: '删除 静态代理 C' }).click();
  await expect(c).toHaveCount(0);
  await expect(b).toBeFocused();
  await expect(b).toHaveAccessibleName(/当前/);

  await b.press('Enter');
  const protocol = page.getByRole('button', { name: '静态代理协议' });
  await protocol.press('Enter');
  await expect(page.getByRole('listbox')).toBeVisible();
  await page.keyboard.press('Escape');
  await expect(page.getByRole('listbox')).toBeHidden();
  await expect(b).toHaveAttribute('aria-expanded', 'true');
  await expect(protocol).toBeFocused();
  await page.getByRole('button', { name: '删除 示例落地 B' }).click();
  const a = row(page, '示例落地 A');
  await expect(a).toBeFocused();
  await expect(a).toHaveAccessibleName(/当前/);
  await a.press('Space');
  await expect(page.getByRole('button', { name: /^删除/ })).toHaveCount(0);
  await expect(openPanels(page)).toHaveCount(1);
});
