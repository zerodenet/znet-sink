import { expect, test } from '@playwright/test';

for (const [width, height, theme] of [[1200, 800, 'light'], [900, 650, 'dark']] as const) {
  test(`desktop connection sample at ${width}px in ${theme}`, async ({ page }, testInfo) => {
    await page.setViewportSize({ width, height });
    await page.goto(`/?panel=connections-shell&theme=${theme}`);
    const table = page.getByRole('table', { name: '实时连接' });
    await expect(table.getByRole('row')).toHaveCount(9);
    const row = table.getByRole('row').filter({ hasText: 'resolver.example.test' });
    await expect(row.getByRole('cell').nth(3)).toHaveText('—');
    await expect(row.getByRole('cell').nth(4)).toContainText('/s');
    expect(await table.evaluate(el => el.getBoundingClientRect().right)).toBeLessThanOrEqual(width);
    await page.screenshot({path: testInfo.outputPath(`connections-${width}-${theme}.png`), animations: 'disabled'});
    const details = row.getByRole('button', {name: '查看连接 resolver.example.test:443'});
    await details.focus();
    await page.keyboard.press('Enter');
    await expect(page.getByRole('dialog')).toContainText('累计上传');
    await expect(page.getByRole('dialog')).toContainText('实时速率');
  });
}
