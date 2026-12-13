import { expect, test } from '@playwright/test';
test('native file read places ordinary content in the draft without a desktop path', async ({page}) => {
  await page.setViewportSize({width:320,height:740});
  await page.goto('/?panel=native-documents&document=read');
  await page.getByRole('button',{name:'新建',exact:true}).click();
  await page.getByRole('button',{name:'选择配置文件导入',exact:true}).click();
  await expect(page.getByPlaceholder('粘贴代理配置 JSON...')).toHaveValue('{"outbounds":[],"route":{"final":"direct"}}');
  await expect(page.getByText('已读取文件内容，保存后生效',{exact:true})).toBeVisible();
  await expect(page.getByRole('button',{name:'保存配置',exact:true})).toBeDisabled();
  await expect(page.getByRole('dialog')).toBeVisible();
});

test('format validation cannot restore an earlier draft', async ({ page }) => {
  await page.goto('/?panel=native-documents&document=validate');
  await page.getByRole('button', { name: '新建', exact: true }).click();
  const content = page.getByPlaceholder('粘贴代理配置 JSON...');
  const format = page.getByRole('button', { name: '校验并格式化' });
  await content.fill('{"before":true}');
  await format.click();
  await expect(format).toBeDisabled();
  await content.fill('{"after":true}');
  await page.evaluate(() => window.dispatchEvent(new Event('finish-validation')));
  await expect(format).toBeEnabled();
  await expect(content).toHaveValue('{"after":true}');
  await expect(page.getByText('校验通过并已格式化。')).toHaveCount(0);
});

for (const action of ['reopen', 'replace', 'undo']) {
  test(`late file after ${action} cannot replace the current draft`, async ({ page }) => {
    await page.goto('/?panel=native-documents&document=controlled');
    const create = page.getByRole('button', { name: '新建', exact: true });
    const pick = page.getByRole('button', { name: '选择配置文件导入' });
    const content = page.getByPlaceholder('粘贴代理配置 JSON...');
    await create.click();
    await pick.click();
    if (action === 'reopen') {
      await page.getByRole('button', { name: '关闭', exact: true }).last().click();
      await create.click();
    } else if (action === 'replace') {
      await page.evaluate(() => history.replaceState(null, '', location.href.replace('controlled', 'read')));
      await pick.click();
      await expect(content).toHaveValue('{"outbounds":[],"route":{"final":"direct"}}');
    } else {
      await content.fill('{}');
      await content.fill('');
    }
    await page.evaluate(() => window.dispatchEvent(new Event('finish-pick')));
    await expect(content).toHaveValue(action === 'replace' ? '{"outbounds":[],"route":{"final":"direct"}}' : '');
    if (action === 'undo') await expect(page.getByRole('alert')).toContainText('草稿已变化');
    else await expect(page.getByRole('alert')).toHaveCount(0);
  });
}
for (const mode of ['cancelled','denied']) {
  test(`native ${mode} preserves the current editor and does not save`, async({page}) => {
    await page.goto(`/?panel=native-documents&document=${mode}`);
    await page.getByRole('button',{name:'新建',exact:true}).click();
    await page.getByRole('button',{name:'选择配置文件导入',exact:true}).click();
    await expect(page.getByPlaceholder('粘贴代理配置 JSON...')).toHaveValue('');
    await expect(page.getByRole('button',{name:'保存配置',exact:true})).toBeDisabled();
    await expect(page.getByRole('dialog')).toBeVisible();
    if (mode === 'denied') {
      await expect(page.getByText('读取系统文件失败',{exact:true})).toBeVisible();
    }
  });
}
test('late native document does not overwrite a changed draft',async({page}) => {
  await page.goto('/?panel=native-documents&document=delayed');
  await page.getByRole('button',{name:'新建',exact:true}).click();
  await page.getByRole('button',{name:'选择配置文件导入',exact:true}).click();
  const content=page.getByPlaceholder('粘贴代理配置 JSON...');
  await content.fill('{"draft":"keep"}');
  await expect(page.getByText('草稿已变化，文件结果未写入；请保留修改后重新选择文件。',{exact:true})).toBeVisible();
  await expect(content).toHaveValue('{"draft":"keep"}');
  await expect(page.getByRole('dialog')).toBeVisible();
});
