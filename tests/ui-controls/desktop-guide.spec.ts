import { expect, test } from '@playwright/test';

test('desktop guide follows real configuration and power controls without advancing on a failed connection', async ({ page }, info) => {
  test.setTimeout(60_000);
  await page.goto('/?panel=desktop-guide&theme=dark');
  const guide = page.getByRole('complementary', {name:'新手操作引导'});
  await expect(guide).toContainText('1/3');
  const add = page.getByRole('button', {name:'添加',exact:true});
  await expect(add).toHaveAttribute('data-desktop-guide-highlight','');
  await add.click();
  await page.getByRole('button', {name:'添加配置',exact:true}).click();
  await expect(guide).toBeHidden();
  await page.getByRole('button', {name:'URL 订阅'}).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByText('名称', {exact:true}).locator('input').fill('测试订阅');
  await dialog.getByText('订阅地址', {exact:true}).locator('input').fill('https://example.test/sub');
  await dialog.getByRole('button', {name:'保存并更新'}).click();
  const activate = page.getByRole('button', {name:'启用配置',exact:true});
  await expect(activate).toHaveAttribute('data-desktop-guide-highlight','');
  await activate.click();
  await expect(guide).toContainText('2/3');
  await guide.getByRole('button', {name:'前往内核设置'}).click();
  const version = page.getByRole('button', {name:'版本管理',exact:true});
  await expect(version).toHaveAttribute('data-desktop-guide-highlight','');
  await version.click();
  const install = page.getByRole('button', {name:'安装', exact:true});
  await install.click();
  await expect(page.getByRole('dialog').getByRole('status')).toContainText('正在校验并安装');
  await page.screenshot({path:info.outputPath('lite-install-dark.png'),animations:'disabled'});
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('fixture-install-finish', {detail:'failure'})));
  await expect(page.getByRole('alert')).toContainText('已恢复原版本');
  await install.click();
  await page.evaluate(() => window.dispatchEvent(new CustomEvent('fixture-install-finish', {detail:'success'})));
  await expect(page.getByText('安装成功', {exact:true})).toBeVisible();
  await page.getByRole('dialog').getByRole('button', {name:'关闭',exact:true}).filter({hasText:'关闭'}).click();
  await guide.getByRole('button', {name:'返回概览检查'}).click();
  await expect(guide).toContainText('3/3');
  const power = page.getByRole('button', {name:'开启代理',exact:true});
  await expect(power).toHaveAttribute('data-desktop-guide-highlight','');
  await expect(page.getByLabel('连接尝试')).toHaveText('0');
  await power.click();
  await expect(power).toBeEnabled();
  await expect(guide.getByRole('heading')).toHaveText('开启代理');
  await expect(page.getByRole('alert')).toContainText('TUN 未能开启');
  await power.click();
  await expect(guide.getByRole('heading')).toHaveText('系统代理与 TUN 已开启');
  await guide.getByRole('button', {name:'完成'}).click();
  await expect(guide).toBeHidden();
  await expect(page.getByRole('button', {name:'关闭代理',exact:true})).toBeVisible();
});

test('closing the guide preserves the layout and never issues the power action', async ({ page }, info) => {
  await page.setViewportSize({width:1200,height:800});
  await page.goto('/?panel=desktop-guide');
  const guide = page.getByRole('complementary', {name:'新手操作引导'});
  await expect(guide).toContainText('添加配置');
  await page.screenshot({path:info.outputPath('lite-first-light.png'),animations:'disabled'});
  await guide.getByRole('button', {name:'关闭新手引导'}).click();
  await expect(guide).toBeHidden();
  await expect(page.getByRole('button', {name:'添加',exact:true})).toBeFocused();
  await expect(page.getByLabel('连接尝试')).toHaveText('0');
  await page.reload();
  await expect(guide).toBeHidden();
  await page.getByRole('tab', {name:'设置'}).click();
  await page.getByRole('button', {name:'重新显示',exact:true}).focus();
  await page.keyboard.press('Enter');
  await expect(guide).toContainText('添加配置');
  await expect(guide.getByRole('button', {name:'关闭新手引导'})).toBeFocused();
});

test('local file stays a draft until saved and enabled', async ({page}) => {
  await page.goto('/?panel=desktop-guide&fixture=profile-editor');
  const guide = page.getByRole('complementary', {name:'新手操作引导'});
  await page.getByRole('button', {name:'添加',exact:true}).click();
  await page.getByRole('button', {name:'添加配置',exact:true}).click();
  await page.getByRole('button', {name:'本地文件或 JSON'}).click();
  const dialog = page.getByRole('dialog');
  const readRows = () => page.evaluate(() => (window as any).readCatalogRows());
  const unsafe = '{"route":{"final":{"type":"direct"}},"runtime":{"udp_upstream_idle_timeout_seconds":18446744073709551615}}';
  await dialog.getByLabel('配置 JSON 原文').fill(unsafe);
  await expect(dialog.getByLabel('配置 JSON 原文')).toHaveValue(/18446744073709551615/);
  await expect(guide).toBeHidden();
  await dialog.getByLabel('配置名称', {exact:true}).fill('测试文件');
  expect(await readRows()).toEqual([]);
  await dialog.getByRole('button', {name:'保存配置'}).click();
  await expect(dialog.getByRole('alert')).toContainText('超出安全整数范围');
  await expect(dialog.getByLabel('配置 JSON 原文')).toHaveValue(unsafe);
  await expect(guide).toBeHidden();
  expect(await readRows()).toEqual([]);

  const content = { route: { final: { type: 'direct' } }, runtime: { udp_upstream_idle_timeout_seconds: 60 } };
  await dialog.getByLabel('配置 JSON 原文').fill(JSON.stringify(content));
  await dialog.getByRole('button', {name:'保存配置'}).click();
  await expect(dialog).toBeHidden();
  expect(await readRows()).toMatchObject([{ name: '测试文件', content }]);
  await expect(guide.getByRole('heading')).toHaveText('启用一份配置');
  await page.getByRole('button', {name:'启用配置',exact:true}).click();
  await expect(guide.getByRole('heading')).toHaveText('准备内核');
  await expect(page.getByLabel('连接尝试')).toHaveText('0');
});


test('a populated Lite catalog does not replay first use without a WebView marker', async ({page}) => {
  await page.goto('/?panel=desktop-guide&existing-profile=1');
  await expect(page.getByRole('button', {name:'开启代理'})).toBeVisible();
  await expect(page.getByRole('complementary', {name:'新手操作引导'})).toHaveCount(0);
  await expect(page.getByLabel('连接尝试')).toHaveText('0');
});
