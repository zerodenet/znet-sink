import { test, expect, type Page } from '@playwright/test';
import { installLaunchFixture } from './launch-fixture';

const cover = (page: Page) => page.locator('[data-mobile-launch]');
const home = (page: Page) => page.getByRole('heading', { name: 'ZNet Sink 首页' });
const calls = (page: Page, command: string) => page.evaluate(
  (cmd) => window.launchFixture.calls.filter((name) => name === cmd).length, command,
);

test('paints the dark mobile ground before the app bundle can mount', async ({ page }) => {
  await installLaunchFixture(page, { theme: 'dark', onboarding: false });
  let release!: () => void;
  const holdBootstrap = new Promise<void>((resolve) => { release = resolve; });
  await page.route('**/.svelte-kit/generated/client/app.js', async (route) => {
    await holdBootstrap;
    await route.continue();
  });
  try {
    await page.goto('/', { waitUntil: 'commit' });
    await expect(page.locator('html')).toHaveCSS('background-color', 'rgb(10, 10, 12)');
    await expect(home(page)).toHaveCount(0);
  } finally {
    release();
  }
  await expect(home(page)).toBeAttached();
});

test('fast startup waits for the final ink stroke and gives the complete greeting time to read', async ({ page }) => {
  await installLaunchFixture(page, { holdConfig: true, onboarding: false });
  await page.goto('/', { waitUntil: 'commit' });
  await expect(cover(page)).toBeAttached();
  const result = await page.evaluate(async () => {
    const overlay = document.querySelector<HTMLElement>('[data-mobile-launch]')!;
    const finalStroke = overlay.querySelector('path:last-child')!;
    let finishedAt: number | null = null;
    finalStroke.addEventListener('animationend', () => { finishedAt = performance.now(); }, { once: true });
    const handoff = new Promise<{ hold: number | null; dash: string }>((resolve) => {
      const observer = new MutationObserver(() => {
        if (overlay.style.pointerEvents !== 'none') return;
        observer.disconnect();
        resolve({ hold: finishedAt === null ? null : performance.now() - finishedAt, dash: getComputedStyle(finalStroke).strokeDashoffset });
      });
      observer.observe(overlay, { attributes: true, attributeFilter: ['style'] });
    });
    window.launchFixture.releaseConfig();
    return handoff;
  });
  expect(parseFloat(result.dash)).toBe(0);
  expect(result.hold).not.toBeNull();
  expect(result.hold!).toBeGreaterThanOrEqual(260);
  await expect(cover(page)).toHaveCount(0);
  await expect(home(page)).toBeAttached();
  expect(await calls(page, 'gui_connect')).toBe(0);
});

test('a completed shell can still play the cold-open greeting once', async ({ page }) => {
  await installLaunchFixture(page, { onboarding: false });
  await page.goto('/', { waitUntil: 'commit' });
  await expect(cover(page).getByRole('img', { name: 'Hello, world!' })).toBeVisible();
  await expect(cover(page)).toHaveCount(0);
  await expect(home(page)).toBeAttached();
});

test('clears the lettering before revealing the home controls', async ({ page }) => {
  await installLaunchFixture(page, { holdConfig: true, onboarding: false });
  await page.goto('/', { waitUntil: 'commit' });
  await expect(cover(page)).toBeAttached();
  const samples = await page.evaluate(async () => {
    const layer = document.querySelector('[data-mobile-launch]')!;
    const brand = layer.querySelector('.m-launch-brand')!;
    window.launchFixture.releaseConfig();
    const visibleBrand: number[] = [];
    while (layer.isConnected) {
      await new Promise(requestAnimationFrame);
      if (layer.isConnected && Number(getComputedStyle(layer).opacity) < .98) {
        visibleBrand.push(Number(getComputedStyle(brand).opacity));
      }
    }
    return visibleBrand;
  });
  expect(samples.length).toBeGreaterThan(0);
  expect(samples.every((opacity) => opacity === 0)).toBe(true);
  await expect(home(page)).toBeAttached();
});

test('a hung optional read does not keep the entry covered', async ({ page }) => {
  await installLaunchFixture(page, { holdOptionalData: true, onboarding: false });
  await page.goto('/', { waitUntil: 'commit' });
  await expect(cover(page).getByRole('status')).toHaveText('正在加载配置…');
  await expect(cover(page)).toHaveCount(0, { timeout: 2200 });
  await expect(home(page)).toBeAttached();
  await page.getByRole('button', { name: '设置', exact: true }).click();
  await page.evaluate(() => window.launchFixture.releaseOptionalData());
  expect(await page.evaluate(() => window.launchFixture.mounts)).toBe(1);
  expect(await calls(page, 'gui_connect')).toBe(0);
});

test('surfaces the real boot error and retries without replaying', async ({ page }) => {
  await installLaunchFixture(page, { holdConfig: true, onboarding: false });
  await page.goto('/', { waitUntil: 'commit' });
  await expect(cover(page)).toBeAttached();
  await page.evaluate(() => window.launchFixture.rejectConfig());
  await expect(cover(page)).toHaveCount(0);
  await expect(page.getByRole('alert')).toContainText('configuration unavailable');
  await page.getByRole('button', { name: '重试' }).click();
  await expect(home(page)).toBeAttached();
  await expect(page.getByRole('alert')).toHaveCount(0);
  expect(await page.evaluate(() => window.launchFixture.mounts)).toBe(1);
});

test('keeps bootstrap failure visible and serializes retries without restarting the shell', async ({ page }) => {
  const errors: Error[] = [];
  page.on('pageerror', error => errors.push(error));
  await installLaunchFixture(page, { holdConfig: true, onboarding: false });
  await page.goto('/', { waitUntil: 'commit' });
  await expect(cover(page)).toBeAttached();
  const shell = await page.locator('[data-responsive-preview][data-platform]').elementHandle();
  await page.evaluate(() => window.launchFixture.rejectConfig());
  const alert = page.getByRole('alert');
  const retry = page.getByRole('button', { name: '重试' });
  await expect(alert).toContainText('configuration unavailable');
  await page.waitForTimeout(4000); // Outlive the transient error toast.
  await expect(alert).toBeVisible();
  await expect(home(page)).toBeHidden();
  expect(await calls(page, 'mobile_bootstrap_snapshot')).toBe(1);
  const before = await page.evaluate(() => window.launchFixture.calls);
  await page.evaluate(() => {
    const original = window.fixtureBootstrap;
    window.fixtureBootstrap = async () => {
      await new Promise<void>(resolve => window.addEventListener('release-malformed', () => resolve(), { once: true }));
      window.fixtureBootstrap = original;
      return { appConfig: null, message: 'fixture-private-marker' };
    };
  });
  await retry.evaluate((button: HTMLButtonElement) => { button.click(); button.click(); });
  await expect(retry).toBeDisabled();
  await expect(alert).toContainText('configuration unavailable');
  expect(await calls(page, 'mobile_bootstrap_snapshot')).toBe(2);
  await page.evaluate(() => window.dispatchEvent(new Event('release-malformed')));
  await expect(alert).toContainText('读取启动状态失败');
  await expect(page.locator('body')).not.toContainText('fixture-private-marker');
  await expect(retry).toBeEnabled();
  expect(await page.evaluate(() => window.launchFixture.calls)).toEqual([...before, 'mobile_bootstrap_snapshot']);
  await retry.click();
  await expect(home(page)).toBeVisible();
  await expect(alert).toHaveCount(0);
  expect(await shell.evaluate(node => node.isConnected)).toBe(true);
  expect(await calls(page, 'mobile_bootstrap_snapshot')).toBe(3);
  expect(await calls(page, 'gui_connect')).toBe(0);
  expect(await page.evaluate(() => window.launchFixture.mounts)).toBe(1);
  expect(errors).toHaveLength(0);
});

test('keeps the first-use guide and focused control on warm resume and theme change', async ({ page }) => {
  await installLaunchFixture(page, { theme: 'system', holdConfig: true });
  await page.goto('/', { waitUntil: 'commit' });
  await expect(cover(page)).toBeAttached();
  const next = page.getByRole('button', { name: '下一步' });
  await next.focus();
  await expect(cover(page)).toHaveCount(0);
  await expect(next).toBeFocused();
  await next.click();
  const secondStep = page.getByRole('status', { name: /新手引导第 2 步/ });
  await expect(secondStep).toBeVisible();
  await page.evaluate(() => {
    window.launchFixture.releaseConfig();
    document.dispatchEvent(new Event('visibilitychange'));
    window.dispatchEvent(new Event('focus'));
  });
  await page.emulateMedia({ colorScheme: 'dark' });
  await expect(page.locator('html')).toHaveAttribute('data-mobile-theme', 'dark');
  await expect(secondStep).toBeVisible();
  expect(await page.evaluate(() => window.launchFixture.mounts)).toBe(1);
});

test('backgrounding mid-launch does not resume the animation or restart setup', async ({ page }) => {
  await installLaunchFixture(page, { holdConfig: true, onboarding: false });
  await page.goto('/', { waitUntil: 'commit' });
  await expect(cover(page)).toBeAttached();
  // Settings/profile views can legitimately re-read app config on tab entry;
  // the interaction-surface request is the route's startup read.
  const before = await calls(page, 'gui_interaction_surface_snapshot');
  await page.evaluate(() => {
    Object.defineProperty(document, 'hidden', { configurable: true, value: true });
    document.dispatchEvent(new Event('visibilitychange'));
    Reflect.deleteProperty(document, 'hidden');
    document.dispatchEvent(new Event('visibilitychange'));
  });
  await expect(cover(page)).toHaveCount(0);
  await page.getByRole('button', { name: '节点', exact: true }).click();
  await page.getByRole('button', { name: '首页', exact: true }).click();
  await page.evaluate(() => window.launchFixture.releaseConfig());
  await expect(home(page)).toBeAttached();
  expect(await calls(page, 'gui_interaction_surface_snapshot')).toBe(before);
  expect(await page.evaluate(() => window.launchFixture.mounts)).toBe(1);
});

const themes = {
  light: '242, 242, 247', dark: '10, 10, 12', orange: '243, 239, 234',
  pink: '251, 241, 244', lavender: '241, 238, 249', mint: '227, 243, 236', peach: '246, 238, 247',
};
for (const [theme, rgb] of Object.entries(themes)) {
  test(`320px reduced-motion launch follows the ${theme} theme`, async ({ page }) => {
    await page.setViewportSize({ width: 320, height: 568 });
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await installLaunchFixture(page, { theme, holdConfig: true, onboarding: false });
    await page.goto('/', { waitUntil: 'commit' });
    const launch = cover(page);
    await expect(launch).toHaveCSS('background-color', `rgb(${rgb})`);
    await expect(page.locator('body')).toHaveCSS('background-color', `rgb(${rgb})`);
    const logo = launch.getByRole('img', { name: 'ZNet Sink' });
    await expect(logo).toHaveAttribute('src', '/app-icon-bg.png');
    await expect(logo).toHaveCSS('width', '80px');
    await expect(logo).toHaveCSS('height', '80px');
    await expect(logo).toBeInViewport({ ratio: 1 });
    await logo.evaluate((image: HTMLImageElement) => image.decode());
    const greeting = launch.getByRole('img', { name: 'Hello, world!' });
    await expect(greeting).toBeInViewport({ ratio: 1 });
    await expect(greeting.locator('path').last()).toHaveCSS('animation-name', 'none');
    await expect(launch.getByRole('status')).toHaveClass('sr-only');
    await page.evaluate(() => window.launchFixture.releaseConfig());
    await expect(launch).toHaveCount(0);
  });
}

test('does not add the launch layer to desktop responsive previews', async ({ page }) => {
  await installLaunchFixture(page, { native: false, holdConfig: true, onboarding: false });
  await page.goto('/', { waitUntil: 'commit' });
  await expect(home(page)).toBeAttached();
  expect(await page.evaluate(() => window.launchFixture.mounts)).toBe(0);
  await page.evaluate(() => window.launchFixture.releaseConfig());
});
