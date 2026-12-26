import { expect, test } from '@playwright/test';

test('a reused traffic ball stops painting while hidden and resumes with fresh rates', async ({ page }) => {
  await page.setViewportSize({ width: 54, height: 54 });
  const start = new Date('2026-01-01T00:00:00Z');
  await page.clock.install({ time: start });
  await page.clock.pauseAt(new Date(start.getTime() + 1000));
  await page.goto('/traffic-ball.html');
  await expect(page.locator('.traffic-ball')).toBeVisible();
  const sample = (downloadBytesPerSec: number) => page.evaluate(rate => {
    window.dispatchEvent(new CustomEvent('traffic:rate-sampled', {
      detail: { stable: true, uploadBytesPerSec: 0, downloadBytesPerSec: rate },
    }));
  }, downloadBytesPerSec);
  const emit = (name: string) => page.evaluate(event => window.dispatchEvent(new Event(event)), name);
  const paints = () => page.locator('canvas').evaluate(canvas => Number(canvas.dataset.paints));
  await page.evaluate(() => {
    const canvas = document.querySelector('canvas')!;
    const ctx = canvas.getContext('2d')!;
    const clear = ctx.clearRect.bind(ctx);
    canvas.dataset.paints = '0';
    ctx.clearRect = (...args) => {
      canvas.dataset.paints = String(Number(canvas.dataset.paints) + 1);
      clear(...args);
    };
  });
  await sample(0);
  await page.clock.runFor(1000);
  const idle = await paints();
  expect(idle).toBeGreaterThan(0);
  expect(idle).toBeLessThanOrEqual(17);
  for (let cycle = 0; cycle < 3; cycle++) {
    await emit('traffic-ball:hidden');
    const before = await paints();
    for (let i = 0; i < 10; i++) {
      await sample(1000 * i);
      await page.clock.fastForward(1000);
    }
    expect(await paints()).toBe(before);
    await emit('traffic-ball:shown');
    await sample(42000);
    await page.clock.runFor(1000);
    await expect(page.locator('.traffic-rates')).toContainText('42');
    const active = await paints() - before;
    expect(active).toBeGreaterThan(idle);
    expect(active).toBeLessThanOrEqual(32);
  }

  // Occlusion/minimize can occur independently of the native hide event.
  const visibility = (hidden: boolean) => page.evaluate(value => {
    Object.defineProperty(document, 'hidden', { configurable: true, value });
    document.dispatchEvent(new Event('visibilitychange'));
  }, hidden);
  await visibility(true);
  const occluded = await paints();
  await sample(73000);
  await page.clock.runFor(1000);
  expect(await paints()).toBe(occluded);
  await visibility(false);
  await page.clock.runFor(100);
  await expect(page.locator('.traffic-rates')).toContainText('73');
  expect(await paints()).toBeGreaterThan(occluded);

  await page.clock.fastForward(4000);
  await page.clock.runFor(100);
  await expect(page.locator('.traffic-offline')).toBeVisible();
  const offline = await paints();
  await page.clock.runFor(2000);
  expect(await paints()).toBe(offline);
});
