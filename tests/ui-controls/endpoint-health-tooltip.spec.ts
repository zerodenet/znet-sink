import { test, expect, type Page } from '@playwright/test';

async function waitEndpointPanelReady(page: Page) {
  const card = page.getByRole('article', { name: '端点 wg-a', exact: true });
  await expect(card).toBeVisible();
  await expect(page.getByLabel('端点目录状态')).toContainText('已同步');
  await expect(page.getByRole('button', { name: '刷新端点', exact: true })).toBeEnabled();
  return card;
}

async function setFacts(page: Page, facts: Record<string, unknown>) {
  const refresh = page.getByRole('button', { name: '刷新端点', exact: true });
  await expect(refresh).toBeEnabled();
  await page.evaluate((detail) => {
    (window as unknown as { __catalogDone?: Promise<void> }).__catalogDone = new Promise<void>((resolve) => {
      window.addEventListener('fixture-endpoint-catalog-complete', () => resolve(), { once: true });
    });
    window.dispatchEvent(new CustomEvent('fixture-endpoint-facts', { detail }));
  }, facts);
  await refresh.click();
  await page.evaluate(() => (window as unknown as { __catalogDone?: Promise<void> }).__catalogDone);
  await expect(page.getByLabel('端点目录状态')).not.toContainText('正在同步');
}

for (const theme of ['light', 'dark']) {
  test(`endpoint errors are readable on hover and keyboard focus in ${theme}`, async ({page}) => {
    await page.setViewportSize(theme === 'light' ? {width:1200,height:800} : {width:600,height:650});
    await page.goto(`/?panel=endpoints-shell&tab=endpoints&theme=${theme}`);
    const row = await waitEndpointPanelReady(page);
    await setFacts(page, {error:true});
    const trigger = row.getByRole('button', {name:'wg-a 端点告警',exact:true});
    await trigger.hover();
    const tooltip = page.getByRole('tooltip');
    await expect(tooltip).toBeVisible();
    await expect(tooltip).toContainText('端点握手暂时失败。'.repeat(20));
    const box = await tooltip.boundingBox();
    const viewport = page.viewportSize()!;
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.y).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(viewport.width);
    expect(box!.y + box!.height).toBeLessThanOrEqual(viewport.height);
    // Moving onto the long message must not dismiss it or clip it in the card.
    await tooltip.hover();
    await expect(tooltip).toBeVisible();
    await page.screenshot({path:test.info().outputPath(`endpoint-warning-${theme}.png`),fullPage:true});
    await page.keyboard.press('Escape');
    await expect(tooltip).toHaveCount(0);
    await trigger.focus();
    await expect(tooltip).toBeVisible();
    await expect(trigger).toHaveAttribute('aria-describedby', await tooltip.getAttribute('id') ?? '');
    await page.keyboard.press('Escape');
    await expect(tooltip).toHaveCount(0);
    await setFacts(page, {error:false,health:'healthy'});
    await expect(trigger).toHaveCount(0);
    await expect(tooltip).toHaveCount(0);
  });
}

test('degraded and recovering endpoints expose their distinct warning messages', async ({page}) => {
  await page.goto('/?panel=endpoints-shell&tab=endpoints');
  const card = await waitEndpointPanelReady(page);
  await setFacts(page, {health:'degraded'});
  await expect(card).toContainText('运行中 · 降级');
  const trigger = card.getByRole('button', {name:'wg-a 端点告警',exact:true});
  await trigger.hover();
  await expect(page.getByRole('tooltip')).toContainText('健康降级');
  await expect(page.getByRole('tooltip')).toContainText('未提供具体原因');
  await page.keyboard.press('Escape');
  await setFacts(page, {recovery:{phase:'retrying',network_generation:7,retry_after_ms:3000,error:'连接中断'}});
  await trigger.hover();
  await expect(page.getByRole('tooltip')).toContainText('网络恢复重试');
  await expect(page.getByRole('tooltip')).toContainText('连接中断');
  await page.keyboard.press('Escape');
  // Healthy running endpoint must not keep flashing a stale historical last_error
  await setFacts(page, {error:true,health:'healthy',recovery:null});
  await expect(card).toContainText('运行中');
  await expect(trigger).toHaveCount(0);
  // Historical rolled-back control operation must not flash red error on a running card,
  // while remaining inspectable in Observation details.
  await setFacts(page, {error:'endpoint operation failed; previous resources restored',health:'unknown',recovery:null});
  await expect(card).toContainText('运行中');
  await expect(trigger).toHaveCount(0);
});
