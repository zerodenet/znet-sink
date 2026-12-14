import {test, expect} from '@playwright/test';
test.use({viewport:{width:320,height:800}});
const url='/?panel=workspace';
const unsafe = '{"runtime":{"udp_upstream_idle_timeout_seconds":18446744073709551615}}';
const draftText = '{"route":{"final":{"type":"direct"}}}';

async function observeEditor(page: import('@playwright/test').Page) {
  await page.evaluate(() => {
    const events: unknown[] = [];
    Object.assign(window, { events });
    for (const name of ['fixture-card-command', 'fixture-read', 'fixture-update-fields']) {
      window.addEventListener(name, event => events.push((event as CustomEvent).detail));
    }
  });
  return () => page.evaluate(() => (window as any).events);
}
const update = [['update', 'main'], ['content', 'expectedRevision', 'id']];

test('offline editor refuses lossy format or save and keeps stored state distinct from effective state', async ({ page }) => {
  await page.goto(url);
  const editor = page.getByLabel('当前配置 JSON');
  await expect(editor).toHaveValue(/"proxy"/);
  const events = await observeEditor(page);
  const save = page.getByRole('button', { name: '保存并应用' });
  await editor.fill(unsafe + '\n');
  for (const name of ['格式化', '校验', '保存并应用']) {
    await page.getByRole('button', { name, exact: true }).click();
    await expect(page.getByRole('alert')).toContainText('超出安全整数范围');
    await expect(editor).toHaveValue(unsafe + '\n');
  }
  expect(await events()).toEqual([]);
  const safe = '{"route":{"final":{"type":"direct"}},"runtime":{"udp_upstream_idle_timeout_seconds":9007199254740991}}';
  await editor.fill(safe);
  await page.getByRole('button', { name: '格式化', exact: true }).click();
  const formatted = JSON.stringify(JSON.parse(safe), null, 2);
  await expect(editor).toHaveValue(formatted);
  await expect(page.getByText('未保存', { exact: true })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  expect((await save.boundingBox())!.height).toBeGreaterThanOrEqual(44);
  await save.click();
  await expect(page.getByText('配置已保存，尚未应用到内核', { exact: true })).toBeVisible();
  await expect(page.getByText('已保存并应用到内核')).toHaveCount(0);
  await page.getByRole('button', { name: '刷新配置', exact: true }).click();
  await expect(editor).toHaveValue(formatted);
  await expect(page.getByText('日常网络配置 · rev 2')).toBeVisible();
  expect(await events()).toEqual([...update, ['main', 2]]);
});

test('unsafe integer from a value-based host cannot be formatted or sent back', async ({ page }) => {
  await page.goto(url + '&unsafe-content');
  await expect(page.getByText(/超出安全整数范围/)).toBeVisible();
  await expect(page.getByLabel('当前配置 JSON')).toHaveCount(0);
  for (const name of ['格式化', '校验', '保存并应用']) {
    await expect(page.getByRole('button', { name, exact: true })).toBeDisabled();
  }
});

test('external same-millisecond source update retains dirty input until explicit refresh', async ({ page }) => {
  await page.goto(url + '&live-source');
  const editor = page.getByLabel('当前配置 JSON');
  await expect(editor).toHaveValue(/"proxy"/);
  const events = await observeEditor(page);
  const draft = draftText + '\n ';
  await editor.fill(draft);
  await page.getByRole('button', { name: '外部同毫秒更新' }).click();
  const save = page.getByRole('button', { name: '保存并应用' });
  await expect(page.getByRole('alert')).toContainText('原草稿保留');
  await expect(save).toBeDisabled();
  await expect(editor).toHaveValue(draft);
  const refresh = page.getByRole('button', { name: '刷新配置', exact: true });
  await refresh.click();
  await page.getByRole('button', { name: '继续编辑' }).click();
  await expect(editor).toHaveValue(draft);
  await expect(save).toBeDisabled();
  expect(await events()).toEqual([]);
  await refresh.click();
  await page.getByRole('button', { name: '放弃修改并刷新' }).click();
  await expect(page.getByRole('alertdialog')).toHaveCount(0);
  await expect(page.getByText('日常网络配置 · rev 2')).toBeVisible();
  await expect(editor).toHaveValue(/"reject"/);
  await expect(save).toBeEnabled();
  expect(await events()).toEqual([['main', 2]]);
});

test('managed source metadata stays read-only through refresh and route remount without disclosing content', async ({ page }) => {
  await page.goto(url + '&live-source');
  await expect(page.getByLabel('当前配置 JSON')).toHaveValue(/"proxy"/);
  const events = await observeEditor(page);
  await page.getByRole('button', { name: '切换为无正文来源' }).click();
  for (const step of ['switch', 'refresh', 'remount']) {
    if (step === 'refresh') await page.getByRole('button', { name: '刷新配置', exact: true }).click();
    if (step === 'remount') {
      await page.getByRole('button', { name: '切换节点' }).click();
      await page.getByRole('button', { name: '回到工作区' }).click();
    }
    await expect(page.getByText('日常网络配置 · rev 2')).toBeVisible();
    await expect(page.getByText(/插件密封托管配置，不允许直接查看或编辑原始 JSON/)).toBeVisible();
    await expect(page.locator('textarea')).toHaveCount(0);
    for (const name of ['格式化', '校验', '保存并应用']) {
      await expect(page.getByRole('button', { name, exact: true })).toBeDisabled();
    }
    expect(await page.locator('body').innerHTML()).not.toMatch(/sealed-body-canary|18446744073709551615/);
  }
  expect(await events()).toEqual([['main', 2], ['main', 2], ['main', 2]]);
});

test('unknown apply permits a stored revision check but never claims confirmation or repeats the submission', async ({ page }) => {
  await page.goto(url);
  const editor = page.getByLabel('当前配置 JSON');
  await expect(editor).toHaveValue(/"proxy"/);
  const events = await observeEditor(page);
  await editor.fill(draftText);
  await page.getByRole('button', { name: '模拟回执丢失' }).click();
  const save = page.getByRole('button', { name: '保存并应用' });
  await save.click();
  const alert = page.getByRole('alert');
  await expect(alert).toContainText('配置运行状态尚未确认');
  await expect(editor).toHaveValue(draftText);
  await expect(save).toBeDisabled();
  await page.getByRole('button', { name: '刷新配置', exact: true }).click();
  await page.getByRole('button', { name: '放弃修改并刷新' }).click();
  await expect(page.getByText('日常网络配置 · rev 2')).toBeVisible();
  await expect(editor).toHaveValue(JSON.stringify(JSON.parse(draftText), null, 2));
  await expect(alert).toContainText('配置运行状态尚未确认');
  await expect(save).toBeDisabled();
  await save.evaluate(button => (button as HTMLButtonElement).click());
  await editor.fill(draftText + '\n');
  await save.click();
  await expect(alert).toContainText('配置运行状态尚未确认，不会重复提交相同的配置');
  await expect(page.getByText('已保存并应用到内核')).toHaveCount(0);
  expect(await events()).toEqual([...update, ['main', 2]]);
});

test('one route-bound dirty guard retains input on return and discards only after explicit tab or return confirmation',async({page})=>{
 await page.goto(url);
 const editor=page.getByRole('textbox',{name:'当前配置 JSON'});
 await expect(editor).toHaveValue(/"route"/);
 const writes:string[][]=[];
 await page.exposeFunction('recordCardCommand',(command:string[])=>writes.push(command));
 await page.evaluate(()=>window.addEventListener('fixture-card-command',event=>
   (window as any).recordCardCommand((event as CustomEvent).detail)));
 const draft='{"runtime":{"udp_upstream_idle_timeout_seconds":18446744073709551615}}\n ';
 await editor.fill(draft);
 await page.getByRole('button',{name:'返回上级',exact:true}).click();
 const dialog=page.getByRole('dialog');
 await expect(dialog).toHaveCount(1);
 await expect(dialog.getByRole('heading',{name:'放弃未保存的设置？'})).toBeVisible();
 await dialog.getByRole('button',{name:'继续编辑',exact:true}).click();
 await expect(page.getByLabel('导航位置')).toHaveText('more:workspace');
 await expect(editor).toHaveValue(draft);
 await page.getByRole('button',{name:'切换节点',exact:true}).click();
 await expect(dialog).toHaveCount(1);
 await dialog.getByRole('button',{name:'放弃修改',exact:true}).click();
 await expect(page.getByLabel('导航位置')).toHaveText('nodes:root');
 await page.getByRole('button',{name:'回到工作区',exact:true}).click();
 await expect(editor).not.toHaveValue(draft);
 // A new return route keeps the same guard semantics after the pane remounts.
 await editor.fill(draft);
 await page.getByRole('button',{name:'返回上级',exact:true}).click();
 await dialog.getByRole('button',{name:'放弃修改',exact:true}).click();
 await expect(page.getByLabel('导航位置')).toHaveText('more:root');
 expect(writes).toEqual([]);
 expect(await page.evaluate(()=>(window as any).workspaceFixture.calls.filter((c:any)=>['save','apply'].includes(c.kind)))).toHaveLength(0);
});

test('current editor keeps a dirty draft across a change notification and revision rejection', async ({ page }) => {
  await page.goto(url + '&external-update');
  const editor = page.getByLabel('当前配置 JSON');
  await expect(editor).toHaveValue(/"route"/);
  const draft = '{"route":{"final":{"type":"direct"}}}';
  await editor.fill(draft);
  await page.getByRole('button', { name: '外部同毫秒更新' }).click();
  await expect(editor).toHaveValue(draft);
  const save = page.getByRole('button', { name: '保存并应用' });
  await expect(save).toBeDisabled();
  await page.getByRole('button', { name: '刷新配置', exact: true }).click();
  await page.getByRole('button', { name: '放弃修改并刷新' }).click();
  await expect(save).toBeEnabled();
  await editor.fill(draft);
  await save.click();
  await expect(page.getByRole('alert')).toContainText('配置版本冲突');
  await expect(editor).toHaveValue(draft);
  await page.getByRole('button', { name: '刷新配置', exact: true }).click();
  await page.getByRole('button', { name: '继续编辑' }).click();
  await expect(editor).toHaveValue(draft);
});

test('current editor blocks busy leave and does not replay an unconfirmed update', async ({ page }) => {
  const commands: string[][] = [];
  await page.exposeFunction('recordCommand', (command: string[]) => commands.push(command));
  await page.goto(url);
  const editor = page.getByLabel('当前配置 JSON');
  await expect(editor).toHaveValue(/"route"/);
  await page.evaluate(() => {
    (window as any).workspaceFixture.holdSave = true;
    window.addEventListener('fixture-card-command', event => (window as any).recordCommand((event as CustomEvent).detail));
  });
  const draft = '{"route":{"final":{"type":"direct"}}}';
  await editor.fill(draft);
  await page.getByRole('button', { name: '模拟回执丢失' }).click();
  const save = page.getByRole('button', { name: '保存并应用' });
  await save.click();
  await expect(save).toBeDisabled();
  const dialog = page.getByRole('dialog');
  for (const name of ['返回上级', '切换节点']) {
    await page.getByRole('button', { name }).click();
    await expect(dialog.getByRole('heading')).toHaveText('设置正在提交');
    await expect(dialog.getByRole('button', { name: '放弃修改' })).toHaveCount(0);
    if (name === '返回上级') await dialog.getByRole('button', { name: '继续编辑' }).click();
  }
  await page.evaluate(() => (window as any).workspaceFixture.releaseSave());
  await expect(dialog).toHaveCount(0);
  await expect(page.getByLabel('导航位置')).toHaveText('more:workspace');
  await expect(page.getByRole('alert')).toContainText('配置运行状态尚未确认');
  await expect(editor).toHaveValue(draft);
  await save.evaluate(button => (button as HTMLButtonElement).click());
  expect(commands).toEqual([['update', 'main']]);
  await expect(save).toBeDisabled();
  await page.getByRole('button', { name: '刷新配置', exact: true }).click();
  await page.getByRole('button', { name: '放弃修改并刷新' }).click();
  await expect(page.getByText(/日常网络配置 · rev 2/)).toBeVisible();
  await expect(page.getByText('已保存并应用到内核')).toHaveCount(0);
  expect(commands).toEqual([['update', 'main']]);
});

test('busy save blocks return and tab leave until an authoritative success, without queued navigation', async ({ page }) => {
  await page.goto(url + '&confirmed-edit');
  const editor = page.getByLabel('当前配置 JSON');
  await expect(editor).toHaveValue(/"proxy"/);
  const events = await observeEditor(page);
  const draft = draftText + '\n ';
  await editor.fill(draft);
  await page.evaluate(() => { (window as any).workspaceFixture.holdSave = true; });
  const save = page.getByRole('button', { name: '保存并应用' });
  await save.click();
  await expect(save).toBeDisabled();
  await expect(editor).toBeDisabled();
  await expect(page.getByText('日常网络配置 · rev 1')).toBeVisible();
  await expect(page.getByText('已保存并应用到内核')).toHaveCount(0);
  const dialog = page.getByRole('dialog');
  for (const name of ['返回上级', '切换节点']) {
    await page.getByRole('button', { name, exact: true }).click();
    await expect(dialog).toHaveCount(1);
    await expect(dialog.getByRole('heading')).toHaveText('设置正在提交');
    await expect(dialog.getByRole('button', { name: '放弃修改' })).toHaveCount(0);
    await expect(page.getByLabel('导航位置')).toHaveText('more:workspace');
    await expect(editor).toHaveValue(draft);
    if (name === '返回上级') await dialog.getByRole('button', { name: '继续编辑' }).click();
  }
  await page.evaluate(() => (window as any).workspaceFixture.releaseSave());
  await expect(dialog).toHaveCount(0);
  await expect(page.getByText('已保存并应用到内核', { exact: true })).toBeVisible();
  await expect(page.getByText('配置已保存，尚未应用到内核')).toHaveCount(0);
  await expect(page.getByText('日常网络配置 · rev 2')).toBeVisible();
  await expect(page.getByLabel('导航位置')).toHaveText('more:workspace');
  await page.getByRole('button', { name: '切换节点' }).click();
  await expect(page.getByLabel('导航位置')).toHaveText('nodes:root');
  expect(await events()).toEqual(update);
});

test('same-timestamp backing change rejects stale writes and reloads only after consent', async ({ page }) => {
  await page.goto(url + '&live-source');
  const editor = page.getByLabel('当前配置 JSON');
  await expect(editor).toHaveValue(/"proxy"/);
  const commands: string[][] = [];
  await page.exposeFunction('recordCommand', (command: string[]) => commands.push(command));
  await page.evaluate(() => window.addEventListener('fixture-card-command', event =>
    (window as any).recordCommand((event as CustomEvent).detail)));
  const draft = '{"route":{"final":{"type":"direct"}}}\n ';
  await editor.fill(draft);
  // The write races the notification: CAS must still protect the changed row.
  await page.evaluate(() => (window as any).workspaceFixture.onSourceChange(false));
  await expect(editor).toHaveValue(draft);
  await expect(page.getByText('日常网络配置 · rev 1')).toBeVisible();
  const save = page.getByRole('button', { name: '保存并应用' });
  await save.click();
  await expect(page.getByRole('alert')).toContainText('配置版本冲突');
  await expect(editor).toHaveValue(draft);
  const refresh = page.getByRole('button', { name: '刷新配置', exact: true });
  const confirm = page.getByRole('alertdialog', { name: '刷新来源确认' });
  await refresh.click();
  await expect(editor).toHaveValue(draft);
  await confirm.getByRole('button', { name: '继续编辑' }).click();
  await expect(confirm).toHaveCount(0);
  await expect(editor).toHaveValue(draft);
  await refresh.click();
  await confirm.getByRole('button', { name: '放弃修改并刷新' }).click();
  await expect(confirm).toHaveCount(0);
  await expect(page.getByText('日常网络配置 · rev 2')).toBeVisible();
  await expect(editor).toHaveValue(JSON.stringify({ route: { final: { type: 'reject' } } }, null, 2));
  await expect(save).toBeEnabled();
  expect(commands).toEqual([['update', 'main']]);
});

test('sealed source switch clears the editor and blocks raw content actions', async ({ page }) => {
  await page.goto(url + '&live-source');
  await expect(page.getByLabel('当前配置 JSON')).toHaveValue(/"route"/);
  await page.getByRole('button', { name: '切换为无正文来源' }).click();
  await expect(page.getByText('当前活动配置为插件密封托管配置，不允许直接查看或编辑原始 JSON。')).toBeVisible();
  await expect(page.getByText('日常网络配置 · rev 2')).toBeVisible();
  await expect(page.locator('textarea')).toHaveCount(0);
  for (const name of ['格式化', '校验', '保存并应用']) {
    await expect(page.getByRole('button', { name, exact: true })).toBeDisabled();
  }
  await expect(page.locator('body')).not.toContainText(/18446744073709551615|sealed-body-canary/);
});

test('busy successful edit rejects concurrent actions and never queues navigation', async ({ page }) => {
  await page.goto(url);
  const editor = page.getByLabel('当前配置 JSON');
  await expect(editor).toHaveValue(/"route"/);
  const commands: string[][] = [];
  await page.exposeFunction('recordCommand', (command: string[]) => commands.push(command));
  await page.evaluate(() => {
    (window as any).workspaceFixture.holdSave = true;
    window.addEventListener('fixture-card-command', event => (window as any).recordCommand((event as CustomEvent).detail));
  });
  const draft = '{"route":{"final":{"type":"direct"}}}\n ';
  await editor.fill(draft);
  const save = page.getByRole('button', { name: '保存并应用' });
  await save.click();
  await expect(editor).toBeDisabled();
  await expect(save).toBeDisabled();
  await save.evaluate(button => (button as HTMLButtonElement).click());
  await expect(page.getByRole('button', { name: '刷新配置', exact: true })).toBeDisabled();
  const dialog = page.getByRole('dialog');
  const position = page.getByLabel('导航位置');
  for (const name of ['返回上级', '切换节点']) {
    await page.getByRole('button', { name }).click();
    await expect(dialog).toHaveCount(1);
    await expect(dialog.getByRole('heading')).toHaveText('设置正在提交');
    await expect(dialog.getByRole('button', { name: '放弃修改' })).toHaveCount(0);
    await expect(position).toHaveText('more:workspace');
    await expect(editor).toHaveValue(draft);
    if (name === '返回上级') await dialog.getByRole('button', { name: '继续编辑' }).click();
  }
  await page.evaluate(() => (window as any).workspaceFixture.releaseSave());
  await expect(dialog).toHaveCount(0);
  await expect(page.getByText('配置已保存，尚未应用到内核', { exact: true })).toBeVisible();
  await expect(position).toHaveText('more:workspace');
  await page.getByRole('button', { name: '切换节点' }).click();
  await expect(position).toHaveText('nodes:root');
  await page.getByRole('button', { name: '回到工作区' }).click();
  await expect(page.getByText('日常网络配置 · rev 2')).toBeVisible();
  await expect(editor).toHaveValue(JSON.stringify(JSON.parse(draft), null, 2));
  expect(commands).toEqual([['update', 'main']]);
});
