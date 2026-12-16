import { expect, test } from '@playwright/test';
const overwriteNotice = '已开启订阅自动更新，下次拉取到新内容时会直接替换该配置正文。';
const readRows = (page: import('@playwright/test').Page) =>
  page.evaluate(() => (window as any).readCatalogRows()) as Promise<import('../../src/lib/types/domain').ProxyConfig[]>;

async function watchWrites(page: import('@playwright/test').Page) {
  await page.evaluate(() => {
    const writes: unknown[] = [];
    Object.assign(window, { writes });
    for (const name of ['fixture-card-command', 'fixture-update-fields', 'fixture-removal-input']) {
      window.addEventListener(name, event => writes.push((event as CustomEvent).detail));
    }
  });
  return () => page.evaluate(() => (window as any).writes);
}

test('unified catalog local editor protects unsafe host integers during rename without activation', async ({ page }) => {
  await page.goto('/?panel=profiles&mode=unified&unsafe-content');
  const edit = page.getByRole('article', { name: '配置 日常网络配置' }).getByRole('button', { name: '编辑配置' });
  await edit.click();
  const writes = await watchWrites(page);
  const before = await readRows(page);
  const warning = page.getByText(/超出安全整数范围/);
  await expect(warning).toBeVisible();
  await expect(page.getByLabel('配置 JSON 原文')).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(edit).toBeFocused();
  await edit.click();
  await expect(warning).toBeVisible();
  const save = page.getByRole('button', { name: '保存配置', exact: true });
  await expect(save).toBeDisabled();
  await page.getByLabel('配置名称', { exact: true }).fill('无损编辑配置');
  await save.click();
  await expect(page.getByRole('article', { name: '配置 无损编辑配置' })).toContainText('使用中');
  expect(await writes()).toEqual([['update', 'main'], ['expectedRevision', 'id', 'name']]);
  expect(await readRows(page)).toEqual(before.map(row => row.id === 'main'
    ? { ...row, name: '无损编辑配置', revision: row.revision + 1 } : row));
});

for (const mode of ['unified-lite', 'unified-pro']) {
  test(mode + ': subscription edits isolate both configurations and their content', async ({ page }) => {
    await page.goto('/?panel=profiles&mode=' + mode);
    await expect(page.getByRole('group', { name: '配置管理' })).toBeVisible();
    const work = page.getByRole('article', { name: '配置 工作配置', exact: true });
    const pending = page.getByRole('article', { name: '配置 待同步来源', exact: true });
    await expect(work).toHaveCount(1);
    await expect(pending).toContainText('待更新');
    const before = await readRows(page);
    const writes = await watchWrites(page);
    await work.getByRole('button', { name: '更多配置操作' }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByRole('region', { name: '订阅属性 工作配置' })).toContainText('每 1 小时更新');
    await dialog.getByRole('button', { name: '编辑订阅属性' }).click();
    await dialog.getByLabel('User-Agent', { exact: true }).fill('Changed-UA');
    await dialog.getByRole('button', { name: '保存属性', exact: true }).click();
    await expect(dialog).toHaveCount(0);
    await page.getByRole('radio', { name: '订阅', exact: true }).click();
    await expect(page.getByRole('article')).toHaveCount(2);
    await page.getByRole('textbox', { name: '搜索配置' }).fill('待同步');
    await expect(page.getByRole('article')).toHaveCount(1);
    await expect(pending.getByRole('button', { name: '更新配置' })).toBeEnabled();
    await pending.getByRole('button', { name: '更多配置操作' }).click();
    await expect(dialog.getByRole('region', { name: '订阅属性 待同步来源' })).toBeVisible();
    await expect(dialog.getByRole('region', { name: '订阅属性 工作配置' })).toHaveCount(0);
    expect(await writes()).toEqual([['update', 'work'], ['expectedRevision', 'id', 'name', 'subscription']]);
    expect(await readRows(page)).toEqual(before.map(row => row.id === 'work'
      ? { ...row, revision: row.revision + 1, subscription: { ...row.subscription, userAgent: 'Changed-UA' } } : row));
  });
}
test('editing a source preserves its target and preferences, without association controls',async({page})=>{
  await page.goto('/?panel=profiles&mode=unified');
  await page.getByRole('article',{name:'配置 工作配置',exact:true}).getByRole('button',{name:'更多配置操作'}).click();
  const writes: string[][] = [];
  await page.exposeFunction('recordCardCommand', (command: string[]) => writes.push(command));
  await page.evaluate(() => window.addEventListener('fixture-card-command', event =>
    (window as any).recordCardCommand((event as CustomEvent).detail)));
  const dialog=page.getByRole('dialog');
  await dialog.getByRole('button',{name:'编辑订阅属性'}).click();
  await expect(dialog.getByLabel('名称',{exact:true})).toHaveValue('工作配置');
  await expect(dialog.getByLabel('User-Agent',{exact:true})).toHaveValue('Custom-UA');
  await expect(dialog.getByRole('spinbutton', {name:'更新间隔',exact:true})).toHaveValue('1');
  await expect(dialog.getByRole('button', {name:'更新间隔单位',exact:true})).toContainText('小时');
  await expect(dialog.getByText('关联配置',{exact:true})).toHaveCount(0);
  await dialog.getByLabel('名称',{exact:true}).fill('新来源名称');
  await dialog.getByRole('button',{name:'保存属性',exact:true}).click();
  const renamed = page.getByRole('article',{name:'配置 新来源名称',exact:true});
  await expect(renamed).toHaveCount(1);
  expect(writes).toEqual([['update','work']]);
  await renamed.getByRole('button',{name:'更多配置操作'}).click();
  await expect(dialog.getByRole('region',{name:'订阅属性 新来源名称'})).toContainText('每 1 小时更新');
  await dialog.getByRole('button',{name:'编辑订阅属性'}).click();
  await expect(dialog.getByLabel('User-Agent',{exact:true})).toHaveValue('Custom-UA');
  await expect(dialog.getByLabel('订阅地址')).toHaveValue('https://example.test/work');
});
test('detaching the active subscription keeps its body, selection and the second subscription', async ({ page }) => {
  await page.goto('/?panel=profiles&mode=unified');
  const work = page.getByRole('article', { name: '配置 工作配置' });
  await work.getByRole('button', { name: '启用配置' }).click();
  await expect(work).toContainText('使用中');
  const writes = await watchWrites(page);
  const before = await readRows(page);
  await work.getByRole('button', { name: '更多配置操作' }).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('checkbox')).toHaveCount(0);
  const now = Date.UTC(2026, 1, 1);
  await page.clock.setFixedTime(now);
  await dialog.getByRole('button', { name: '取消订阅（保留配置）' }).click();
  await expect(dialog).toHaveCount(0);
  await expect(work).toContainText('使用中');
  await expect(work).toContainText('本地配置');
  await work.getByRole('button', { name: '更多配置操作' }).click();
  await expect(dialog.getByRole('region', { name: /^订阅属性 / })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await page.getByRole('radio', { name: '订阅', exact: true }).click();
  await expect(page.getByRole('article')).toHaveCount(1);
  await expect(page.getByRole('article', { name: '配置 待同步来源' })).toBeVisible();
  expect(await writes()).toEqual([['detach', 'work']]);
  expect(await readRows(page)).toEqual(before.map(row => row.id === 'work'
    ? { ...row, subscription: null, revision: row.revision + 1, updatedAtUnixMs: now } : row));
});

for (const action of ['replace', 'stop'] as const) {
  test('configuration card confirms active subscription deletion with ' + action, async ({ page }, testInfo) => {
    const replace = action === 'replace';
    await page.setViewportSize(replace ? { width: 900, height: 650 } : { width: 1200, height: 800 });
    await page.goto('/?panel=profiles&mode=unified&theme=' + (replace ? 'dark' : 'light'));
    const card = page.getByRole('article', { name: '配置 工作配置', exact: true });
    await card.getByRole('button', { name: '启用配置' }).click();
    await expect(card).toContainText('使用中');
    const writes = await watchWrites(page);
    const before = await readRows(page);
    expect(before.find(row => row.id === 'work')?.subscription).toBeTruthy();
    const dialog = page.getByRole('dialog', { name: '删除配置「工作配置」' });
    const open = async () => {
      await card.getByRole('button', { name: '更多配置操作' }).click();
      await expect(page.getByRole('region', { name: '订阅属性 工作配置' })).toBeVisible();
      await page.getByRole('dialog').getByRole('button', { name: '删除配置' }).click();
      await expect(dialog).toContainText('可选择删除后切换到其他可用配置，或不切换直接停止使用');
    };
    const select = dialog.getByLabel('替代配置', { exact: true });
    const stop = '停止使用（清空当前活动配置）';
    const confirm = dialog.getByRole('button', { name: '确认删除' });
    await open();
    await expect(dialog).toContainText('删除配置将同时删除其订阅属性');
    await expect(confirm).toBeDisabled();
    await select.click();
    await page.getByRole('option', { name: '日常网络配置' }).click();
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    expect(await readRows(page)).toEqual(before);
    await expect(card).toContainText('使用中');
    await open();
    await expect(confirm).toBeDisabled();
    await expect(select).toContainText('请选择替代配置或' + stop);
    await select.click();
    await expect(page.getByRole('option')).toHaveText([stop, '日常网络配置']);
    const choice = replace ? '日常网络配置' : stop;
    await page.getByRole('option', { name: choice }).click();
    await expect(select).toHaveText(choice);
    await expect(confirm).toBeEnabled();
    expect(await writes()).toEqual([]);
    await dialog.screenshot({ path: testInfo.outputPath('subscription-removal-' + action + '.png') });
    await confirm.click();
    await expect(dialog).toHaveCount(0);
    await expect(card).toHaveCount(0);
    expect(await writes()).toEqual([['remove', 'work'], {
      id: 'work', expectedRevision: 1, expectedActive: true, expectedSelectionGeneration: 0, replacementId: replace ? 'main' : null,
      ...(replace && { expectedReplacementRevision: 1 }),
    }]);
    expect(await readRows(page)).toEqual(before.filter(row => row.id !== 'work'));
    if (replace) await expect(page.getByRole('article', { name: '配置 日常网络配置' })).toContainText('使用中');
    else await expect(page.getByText('使用中', { exact: true })).toHaveCount(0);
  });
}

for (const operation of ['edit', 'delete']) {
  test('stale subscription ' + operation + ' rejects changed rows without crossing into content or selection', async ({ page }) => {
    await page.goto('/?panel=profiles&mode=unified&external-update');
    const work = page.getByRole('article', { name: '配置 工作配置' });
    await work.getByRole('button', { name: '更多配置操作' }).click();
    const before = await readRows(page);
    const writes = await watchWrites(page);
    const dialog = page.getByRole('dialog');
    if (operation === 'edit') {
      await dialog.getByRole('button', { name: '编辑订阅属性' }).click();
      const ua = dialog.getByLabel('User-Agent', { exact: true });
      await ua.fill('Stale-UA');
      await dialog.getByRole('button', { name: '保存属性' }).click();
      await expect(dialog.getByRole('alert')).toContainText('配置版本冲突');
      await expect(ua).toHaveValue('Stale-UA');
      expect(await writes()).toEqual([['update', 'work'], ['expectedRevision', 'id', 'name', 'subscription']]);
    } else {
      await dialog.getByRole('button', { name: '删除配置' }).click();
      await dialog.getByRole('button', { name: '确认删除' }).click();
      await expect(dialog.getByRole('alert')).toContainText('配置已变化，请重新确认删除范围');
      expect(await writes()).toEqual([['remove', 'work'], {
        id: 'work', expectedRevision: 1, expectedActive: false, expectedSelectionGeneration: 0, replacementId: null,
      }]);
    }
    await dialog.getByRole('button', { name: '取消', exact: true }).click();
    await expect(work).toBeVisible();
    await expect(page.getByRole('article', { name: '配置 日常网络配置' })).toContainText('使用中');
    expect(await readRows(page)).toEqual(before.map(row => row.id === 'work'
      ? { ...row, revision: row.revision + 1 } : row));
  });
}

test('pending subscription can be deleted from its card without removing another configuration', async ({ page }, testInfo) => {
  await page.goto('/?panel=profiles&mode=unified');
  const card = page.getByRole('article', {name: '配置 待同步来源', exact: true});
  const commands: string[][] = [];
  await page.exposeFunction('recordCardCommand', (command: string[]) => commands.push(command));
  await page.evaluate(() => window.addEventListener('fixture-card-command', event =>
    (window as any).recordCardCommand((event as CustomEvent).detail)));
  const openRemoval = async () => {
    await card.getByRole('button', { name: '更多配置操作' }).click();
    await page.getByRole('dialog').getByRole('button', { name: '删除配置' }).click();
  };
  await expect(card).toContainText('待更新');
  await openRemoval();
  const dialog = page.getByRole('dialog', { name: '删除配置「待同步来源」' });
  await expect(dialog).toContainText('含其订阅属性');
  await dialog.screenshot({animations: 'disabled', path: testInfo.outputPath('pending-subscription-deletion.png')});
  await dialog.getByRole('button', {name: '取消', exact: true}).click();
  await expect(card).toBeVisible();
  expect(commands).toEqual([]);
  await openRemoval();
  await dialog.getByRole('button', {name: '确认删除', exact: true}).click();
  await expect(card).toHaveCount(0);
  await expect(page.getByRole('article', {name: '配置 工作配置', exact: true})).toBeVisible();
  await expect(page.getByRole('article', {name: '配置 日常网络配置'})).toContainText('使用中');
  expect(commands).toEqual([['remove', 'pending']]);
});

test('failed initial update leaves one saved source and cannot create duplicates by resubmission',async({page})=>{
  const commands: [string, string, number?][] = [];
  await page.exposeFunction('recordCardCommand', (command: (typeof commands)[number]) => commands.push(command));
  await page.addInitScript(() => window.addEventListener('fixture-card-command', event =>
    (window as any).recordCardCommand((event as CustomEvent).detail)));
  await page.goto('/?panel=profiles&mode=unified&initial-update-failure');
  await page.getByRole('button',{name:'添加配置',exact:true}).click();
  await page.getByRole('button',{name:'URL 订阅',exact:true}).click();
  const dialog=page.getByRole('dialog');
  await expect(dialog.getByRole('spinbutton', {name:'更新间隔',exact:true})).toHaveValue('24');
  await expect(dialog.getByRole('button', {name:'更新间隔单位',exact:true})).toContainText('小时');
  await dialog.getByLabel('名称',{exact:true}).fill('新增来源');
  await dialog.getByLabel('订阅地址',{exact:true}).fill('https://new.test/sub');
  await dialog.getByRole('button',{name:'保存并更新'}).click();
  await expect(dialog.getByRole('alert')).toContainText('订阅配置已创建，首次下载失败');
  await expect(dialog.getByRole('button',{name:'保存并更新',exact:true})).toHaveCount(0);
  const added = page.getByRole('article',{name:'配置 新增来源',exact:true});
  await expect(added).toHaveCount(1);
  await expect(added).toContainText('待更新');
  expect(commands).toHaveLength(1);
  const id = commands[0][1];
  // Retry writes the interval again, so a final read alone misses a first save of 3600.
  expect(commands).toEqual([['add', id, 86400]]);
  await dialog.getByRole('button',{name:'保存并重试更新'}).click();
  await expect(dialog).toHaveCount(0);
  await expect(added).toHaveCount(1);
  await expect(added.getByRole('button',{name:'启用配置'})).toBeEnabled();
  expect(commands).toEqual([['add',id,86400],['update',id],['sync',id]]);
  await added.getByRole('button',{name:'更多配置操作'}).click();
  await dialog.getByRole('button',{name:'编辑订阅属性'}).click();
  await expect(dialog.getByRole('spinbutton',{name:'更新间隔'})).toHaveValue('24');
  await expect(dialog.getByRole('button',{name:'更新间隔单位'})).toContainText('小时');
});

for (const scenario of ['changed revision', 'existing source']) {
  test('initial retry refuses ' + scenario + ' before sync', async ({ page }) => {
    const commands: string[] = [];
    await page.exposeFunction('collectRetry', (command: string) => commands.push(command));
    await page.addInitScript(() => window.addEventListener('fixture-card-command', event =>
      (window as any).collectRetry((event as CustomEvent).detail[0])));
    await page.goto('/?panel=profiles&mode=unified&initial-update-failure' +
      (scenario === 'changed revision' ? '&external-update' : ''));
    await page.getByRole('button', { name: '添加配置', exact: true }).click();
    await page.getByRole('button', { name: 'URL 订阅', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('名称', { exact: true }).fill('新增来源');
    const url = dialog.getByLabel('订阅地址', { exact: true });
    await url.fill('https://new.test/sub');
    await dialog.getByRole('button', { name: '保存并更新' }).click();
    await expect(dialog.getByRole('alert')).toContainText('首次下载失败');
    if (scenario === 'existing source') await url.fill('https://example.test/work');
    await dialog.getByRole('button', { name: '保存并重试更新' }).click();
    await expect(dialog.getByRole('alert')).toContainText('核对');
    expect(commands).toEqual(scenario === 'existing source' ? ['add'] : ['add', 'update']);
  });
}

test('unconfirmed selection cannot be retried through a refresh, bulk update or active deletion', async ({ page }) => {
  await page.goto('/?panel=profiles&mode=unified&lost-selection');
  const writes = await watchWrites(page);
  const activate = page.getByRole('article', { name: '配置 工作配置' }).getByRole('button', { name: '启用配置' });
  await activate.click();
  await expect(page.getByRole('alert')).toContainText('未确认');
  await page.getByRole('button', { name: '刷新配置列表' }).click();
  await expect(activate).toBeDisabled();
  await expect(page.getByRole('button', { name: '更新全部订阅' })).toBeDisabled();
  await page.getByRole('article', { name: '配置 日常网络配置' }).getByRole('button', { name: '更多配置操作' }).click();
  await expect(page.getByRole('button', { name: '删除配置', exact: true })).toBeDisabled();
  await expect(page.locator('body')).not.toContainText('private-canary');
  expect(await writes()).toEqual([['activate', 'work']]);
});

test('sanitized unknown history blocks both update paths without a pending marker', async ({ page }) => {
  await page.goto('/?panel=subscriptions&receipt=history');
  const card = page.getByRole('article', { name: '配置 日常网络配置' });
  await expect(card).toBeVisible();
  await page.evaluate(() => Object.assign(window.subscriptionProbe.rows[0].subscription!, {
    lastError: '上次订阅更新未完成', lastErrorReason: 'unknown',
  }));
  await page.getByRole('button', { name: '刷新配置列表' }).click();
  await expect(card.getByRole('button', { name: '更新订阅' })).toBeDisabled();
  await expect(page.getByRole('button', { name: '更新全部订阅' })).toBeDisabled();
  await card.getByRole('button', { name: '更多配置操作' }).click();
  await expect(page.getByRole('dialog').getByRole('alert')).toContainText('订阅结果未确认');
  expect(await page.evaluate(() => window.subscriptionProbe.calls.length)).toBe(0);
});

test('final write reason survives a generic host message; nested diagnostics stay private', async ({ page }) => {
  await page.goto('/?panel=subscriptions&receipt=final-write');
  const card = page.getByRole('article', { name: '配置 日常网络配置' });
  await expect(card).toBeVisible();
  await page.evaluate(() => {
    const bridge = (window as any).__TAURI_INTERNALS__;
    const invoke = bridge.invoke;
    bridge.invoke = (command: string, args: unknown) => {
      if (command === 'proxy_config_sync_subscription') throw {
        code: 'config_apply_uncertain', message: '配置结果尚未确认，请核对',
        details: { reason: 'subscription_finalize_failed', diagnostic: 'private-canary' },
      };
      return invoke(command, args);
    };
  });
  await card.getByRole('button', { name: '更新订阅' }).click();
  await expect(page.getByRole('alert')).toContainText('订阅保存结果未能确认');
  await expect(page.locator('body')).not.toContainText('private-canary');
  await expect(page.getByRole('button', { name: '更新全部订阅' })).toBeDisabled();
});

test('confirmed subscriptions allow detail and bulk updates', async ({page}) => {
  const commands: string[][] = [];
  await page.exposeFunction('recordCardCommand', (command: string[]) => commands.push(command));
  await page.goto('/?panel=profiles&mode=unified');
  await page.evaluate(() => window.addEventListener('fixture-card-command', event =>
    (window as any).recordCardCommand((event as CustomEvent).detail)));
  const work = page.getByRole('article', {name:'配置 工作配置', exact:true});
  await work.getByRole('button', {name:'更多配置操作'}).click();
  await page.getByRole('dialog').getByRole('button', {name:'立即更新'}).click();
  await expect.poll(() => commands).toEqual([['sync','work']]);
  await page.keyboard.press('Escape');
  await page.getByRole('button', {name:'更新全部订阅'}).click();
  await expect.poll(() => commands).toEqual([['sync','work'],['sync-all','all']]);
});

for (const [width, height, theme] of [[1200, 800, 'light'], [900, 650, 'dark']] as const) {
  test(`mixed configuration actions at ${width}px in ${theme} mode`, async ({page}) => {
    const commands: string[][] = [];
    await page.exposeFunction('recordCardCommand', (command: string[]) => commands.push(command));
    await page.addInitScript(() => window.addEventListener('fixture-card-command', event =>
      (window as any).recordCardCommand((event as CustomEvent).detail)));
    await page.setViewportSize({width, height});
    await page.goto(`/?panel=profiles&mode=unified-mixed&theme=${theme}`);
    const card = (name: string) => page.getByRole('article', {name:'配置 ' + name, exact:true});
    const list = page.locator('.config-list');
    await expect(list.getByRole('article')).toHaveCount(5);
    await expect(list).not.toContainText('https://');
    await expect(card('日常网络配置').getByText('使用中',{exact:true})).toBeVisible();
    await expect(card('托管配置').getByRole('button',{name:'前往来源插件'})).toBeEnabled();
    await expect(card('托管配置').getByRole('button',{name:'更新配置'})).toHaveCount(0);
    await expect(card('日常网络配置').getByRole('button',{name:'启用配置'})).toHaveCount(0);
    const pending = card('待同步来源');
    await pending.getByRole('button',{name:'更新配置'}).click();
    await expect(pending.getByRole('button',{name:'启用配置'})).toHaveAttribute('data-desktop-guide-target','activate');
    expect(commands).toEqual([['sync','pending']]);
    const refresh = pending.getByRole('button',{name:'更新订阅'});
    await refresh.focus();
    await expect(refresh).toBeFocused();
    await refresh.press('Enter');
    await expect.poll(() => commands).toEqual([['sync','pending'],['sync','pending']]);
    await expect(pending.getByRole('button',{name:'启用配置'})).toBeEnabled();
    await card('工作配置').getByRole('button',{name:'启用配置'}).click();
    await expect(card('工作配置').getByText('使用中',{exact:true})).toBeVisible();
    const unknown = card('未知结果配置');
    await expect(unknown.getByRole('button',{name:'更新配置'})).toBeDisabled();
    await expect(unknown.getByRole('button',{name:'更新订阅'})).toBeDisabled();
    await expect(unknown.getByText('应用结果尚未确认')).toBeVisible();
    await expect(page.getByRole('button',{name:'更新全部订阅'})).toBeDisabled();
    await expect(refresh).toBeEnabled();
    await unknown.getByRole('button',{name:'更多配置操作'}).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog.getByRole('button',{name:'立即更新'})).toBeDisabled();
    await expect(dialog.getByText(/应用结果尚未确认.*刷新配置列表/)).toBeVisible();
    await page.keyboard.press('Escape');
    await page.getByRole('button',{name:'刷新配置列表'}).click();
    await expect(unknown.getByRole('button',{name:'更新订阅'})).toBeDisabled();
    expect(commands).toEqual([['sync','pending'],['sync','pending'],['activate','work']]);
  });
}

for (const [width,height,theme] of [[1200,800,'light'],[900,650,'light'],[900,650,'dark']] as const) {
  test(`configuration workspace at ${width}px in ${theme}`, async ({page}, testInfo) => {
    await page.setViewportSize({width,height});
    await page.goto(`/?panel=profiles-shell&mode=unified-preview&theme=${theme}`);
    const rows = page.getByRole('article');
    await expect(rows).toHaveCount(6);
    await expect(page.getByRole('group',{name:'配置管理'})).toBeVisible();
    await expect(page.locator('.config-list')).not.toContainText('https://');
    await page.evaluate(async () => { await document.fonts.ready; await Promise.all(Array.from(document.images, image => image.decode())); });
    const remote = page.getByRole('article',{name:'配置 办公专线'});
    await expect(remote).toContainText('18.5 GiB / 80 GiB');
    await expect(remote.getByRole('progressbar')).toHaveAttribute('value','23.125');
    await expect(page.getByRole('article',{name:'配置 工作配置'}).locator('.quota')).toHaveCount(0);
    await expect(page.getByRole('article',{name:'配置 旅行备用'}).locator('.quota')).toHaveCount(0);
    const path = testInfo.outputPath(`profiles-${width}-${theme}.png`);
    await page.screenshot({path});
    await testInfo.attach('配置列表',{path,contentType:'image/png'});
    const edit = remote.getByRole('button',{name:'编辑配置'});
    await edit.focus();
    await edit.press('Enter');
    const body = page.getByLabel('配置 JSON 原文');
    await expect(body).toHaveValue(/"route"/);
    await expect(page.locator('.profile-editor-footer')).toContainText(overwriteNotice);
    const before = await readRows(page);
    const writes = await watchWrites(page);
    const unsafe = '{"runtime":{"udp_upstream_idle_timeout_seconds":18446744073709551615}}';
    await body.fill(unsafe);
    for (const name of ['校验并格式化', '保存配置']) {
      await page.getByRole('button', { name, exact: true }).click();
      await expect(page.getByRole('dialog').getByRole('alert')).toContainText('超出安全整数范围');
      await expect(body).toHaveValue(unsafe);
    }
    expect(await writes()).toEqual([]);
    expect(await readRows(page)).toEqual(before);
    const content = { route: { final: { type: 'direct' } } };
    await body.fill(JSON.stringify(content));
    if (width === 1200) {
      await expect(page.getByRole('dialog')).toHaveCSS('opacity', '1');
      await page.screenshot({animations:'disabled',path:testInfo.outputPath('subscription-edit-warning.png')});
    }
    await page.getByRole('button',{name:'保存配置',exact:true}).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(page.getByRole('article', { name: '配置 日常网络配置' })).toContainText('使用中');
    expect(await writes()).toEqual([['update', 'office'], ['content', 'expectedRevision', 'id', 'name']]);
    expect(await readRows(page)).toEqual(before.map(row => row.id === 'office'
      ? { ...row, revision: row.revision + 1, content } : row));
    await expect(edit).toBeFocused();
  });
}

test('explicit zero usage and an expired source remain distinguishable', async ({page}) => {
  await page.goto('/?panel=profiles-shell&mode=unified-preview&zero');
  const remote = page.getByRole('article',{name:'配置 办公专线'});
  await expect(remote).toContainText('0 B / 80 GiB');
  await expect(remote.getByRole('progressbar')).toHaveAttribute('value','0');
  await expect(remote).toContainText('已到期');
});

test('manual update sources keep source settings and omit the automatic overwrite notice', async ({page}) => {
  await page.goto('/?panel=profiles-shell&mode=unified-preview&manual-update');
  const remote = page.getByRole('article',{name:'配置 办公专线'});
  await remote.getByRole('button',{name:'编辑配置'}).click();
  await expect(page.getByRole('button',{name:'保存配置',exact:true})).toBeEnabled();
  await expect(page.getByText('已开启自动更新',{exact:false})).toHaveCount(0);
  await expect(page.getByText(overwriteNotice)).toHaveCount(0);
  await expect(page.locator('.profile-editor-footer .overwrite-note')).toHaveCount(0);
  await page.locator('.profile-editor-footer').getByRole('button',{name:'关闭'}).click();
  await remote.getByRole('button',{name:'更多配置操作'}).click();
  await page.getByRole('dialog').getByRole('button',{name:'编辑订阅属性'}).click();
  await expect(page.getByLabel('订阅地址')).toHaveValue('https://example.test/sub');
});

test('renaming the active configuration does not resubmit its JSON or activate it', async ({ page }) => {
  const fields: string[][] = [];
  const commands: string[][] = [];
  await page.exposeFunction('recordFields', (keys: string[]) => fields.push(keys));
  await page.exposeFunction('recordCommand', (command: string[]) => commands.push(command));
  await page.addInitScript(() => {
    window.addEventListener('fixture-update-fields', event => (window as any).recordFields((event as CustomEvent).detail));
    window.addEventListener('fixture-card-command', event => (window as any).recordCommand((event as CustomEvent).detail));
  });
  await page.goto('/?panel=profiles&mode=unified');
  const active = page.getByRole('article', { name: '配置 日常网络配置' });
  await expect(active).toContainText('使用中');
  await active.getByRole('button', { name: '编辑配置' }).click();
  await expect(page.getByLabel('配置 JSON 原文')).toHaveValue(/"route"/);
  await page.getByLabel('配置名称', { exact: true }).fill('新配置名称');
  await page.getByRole('button', { name: '保存配置', exact: true }).click();
  await expect(page.getByRole('article', { name: '配置 新配置名称' })).toContainText('使用中');
  expect(commands).toEqual([['update', 'main']]);
  expect(fields).toEqual([['expectedRevision', 'id', 'name']]);
});

test('catalog keeps the draft and blocks replay after an unconfirmed active edit', async ({ page }) => {
  const commands: string[][] = [];
  await page.exposeFunction('recordCommand', (command: string[]) => commands.push(command));
  await page.goto('/?panel=profiles&mode=unified&unknown-edit');
  await page.evaluate(() => window.addEventListener('fixture-card-command', event =>
    (window as any).recordCommand((event as CustomEvent).detail)));
  await page.getByRole('article', { name: '配置 日常网络配置' }).getByRole('button', { name: '编辑配置' }).click();
  const body = page.getByLabel('配置 JSON 原文');
  const draft = '{"route":{"final":{"type":"direct"}}}';
  await body.fill(draft);
  const save = page.getByRole('button', { name: '保存配置', exact: true });
  await save.click();
  await expect(page.getByRole('alert')).toContainText('配置运行状态尚未确认');
  await expect(body).toHaveValue(draft);
  await save.evaluate(button => (button as HTMLButtonElement).click());
  expect(commands).toEqual([['update', 'main']]);
  await expect(save).toBeDisabled();
});

for (const conflict of [false, true]) {
  test(`editing an inactive profile keeps the active ID (revision conflict: ${conflict})`, async ({ page }) => {
    const commands: string[][] = [];
    await page.exposeFunction('recordCardCommand', (command: string[]) => commands.push(command));
    await page.addInitScript(() => window.addEventListener('fixture-card-command', event =>
      (window as any).recordCardCommand((event as CustomEvent).detail)));
    await page.goto('/?panel=profiles&mode=unified' + (conflict ? '&external-update' : ''));
    const work = page.getByRole('article', { name: '配置 工作配置' });
    const edit = work.getByRole('button', { name: '编辑配置' });
    await edit.click();
    const body = page.getByLabel('配置 JSON 原文');
    const draft = '{"route":{"final":{"type":"direct"}}}';
    await body.fill(draft);
    await page.getByRole('button', { name: '保存配置', exact: true }).click();
    if (conflict) {
      await expect(page.getByRole('alert')).toContainText('配置版本冲突');
      await expect(body).toHaveValue(draft);
    } else {
      await expect(page.getByRole('dialog')).toHaveCount(0);
      await expect(page.getByRole('article', { name: '配置 日常网络配置' })).toContainText('使用中');
      await edit.click();
      await expect(body).toHaveValue(JSON.stringify(JSON.parse(draft), null, 2));
    }
    expect(commands).toEqual([['update', 'work']]);
  });
}

for (const mode of ['unified-lite', 'unified-pro']) {
  test(`${mode}: one subscription per card, searchable by configuration name`, async ({ page }) => {
    await page.goto(`/?panel=profiles&mode=${mode}`);
    const work = page.getByRole('article', { name: '配置 工作配置', exact: true });
    await expect(work).toHaveCount(1);
    await work.getByRole('button', { name: '更多配置操作' }).click();
    const source = page.getByRole('dialog').getByRole('region', { name: /^订阅属性 / });
    await expect(source).toHaveCount(1);
    await expect(source).toContainText('每 1 小时更新');
    await page.keyboard.press('Escape');
    const pending = page.getByRole('article', { name: '配置 待同步来源' });
    await expect(pending).toContainText('待更新');
    await expect(pending.getByRole('button', { name: '更新配置' })).toBeEnabled();
    await page.getByRole('radio', { name: '订阅', exact: true }).click();
    await expect(page.getByRole('article')).toHaveCount(2);
    await page.getByRole('textbox', { name: '搜索配置' }).fill('工作');
    await expect(page.getByRole('article')).toHaveCount(1);
    await expect(work).toBeVisible();
  });
}

test('detach invokes only the subscription command and preserves the stored configuration', async ({ page }) => {
  await page.goto('/?panel=profiles&mode=unified-detach');
  const card = (name: string) => page.getByRole('article', { name: '配置 ' + name, exact: true });
  const details = (name: string) => card(name).getByRole('button', { name: '更多配置操作' }).click();
  const dialog = page.getByRole('dialog');
  const detach = dialog.getByRole('button', { name: '取消订阅（保留配置）' });
  await details('托管配置');
  await expect(dialog.getByRole('region', { name: '订阅属性 托管配置' })).toContainText('密封只读');
  await expect(detach).toHaveCount(0);
  await page.keyboard.press('Escape');
  await details('工作配置');
  await expect(dialog.getByRole('region', { name: '订阅属性 工作配置' })).toBeVisible();
  const readRows = () => page.evaluate(() => (window as any).readCatalogRows()) as Promise<import('../../src/lib/types/domain').ProxyConfig[]>;
  const before = await readRows();
  expect(before.find(row => row.id === 'work')?.subscription).toBeTruthy();
  await page.evaluate(() => {
    const calls: unknown[] = [];
    Object.assign(window, { calls });
    for (const name of ['fixture-ipc', 'fixture-card-command']) {
      window.addEventListener(name, event => calls.push((event as CustomEvent).detail));
    }
  });
  const detachTime = Date.UTC(2025, 0, 1, 12, 0, 0, 123);
  await page.clock.setFixedTime(detachTime);
  await detach.click();
  await expect(dialog).toHaveCount(0);
  expect(await readRows()).toEqual(before.map(row => row.id === 'work'
    ? { ...row, subscription: null, updatedAtUnixMs: detachTime, revision: row.revision + 1 }
    : row));
  await page.getByRole('button', { name: '刷新配置列表' }).click();
  const work = card('工作配置');
  await expect(work).toContainText('本地配置');
  await expect(work.getByRole('button', { name: '更新订阅' })).toHaveCount(0);
  await expect(card('日常网络配置')).toContainText('使用中');
  await details('工作配置');
  await expect(dialog).toBeVisible();
  await expect(dialog.getByRole('region', { name: /^订阅属性 / })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await work.getByRole('button', { name: '编辑配置' }).click();
  await expect(page.getByLabel('配置 JSON 原文')).toHaveValue(JSON.stringify({ route: { final: { type: 'direct' } } }, null, 2));
  expect(await page.evaluate(() => (window as any).calls)).toEqual([
    ['proxy_config_detach_subscription', { id: 'work' }], ['detach', 'work'],
  ]);
});

for (const replacementId of ['main', null]) {
  test(`active removal records explicit replacement input: ${replacementId}`, async ({ page }, testInfo) => {
    await page.setViewportSize(replacementId ? { width: 900, height: 650 } : { width: 1200, height: 800 });
    await page.goto(`/?panel=profiles&mode=unified&theme=${replacementId ? 'dark' : 'light'}`);
    const work = page.getByRole('article', { name: '配置 工作配置' });
    await work.getByRole('button', { name: '启用配置' }).click();
    await expect(work).toContainText('使用中');
    const calls: unknown[] = [];
    await page.exposeFunction('recordRemoval', (input: unknown) => calls.push(input));
    await page.evaluate(() => {
      for (const name of ['fixture-card-command', 'fixture-removal-input']) {
        window.addEventListener(name, event => (window as any).recordRemoval((event as CustomEvent).detail));
      }
    });
    const open = async () => {
      await work.getByRole('button', { name: '更多配置操作' }).click();
      await page.getByRole('dialog').getByRole('button', { name: '删除配置' }).click();
    };
    const dialog = page.getByRole('dialog', { name: '删除配置「工作配置」' });
    await open();
    await expect(dialog).toContainText('可选择删除后切换到其他可用配置，或不切换直接停止使用');
    await dialog.getByRole('button', { name: '取消', exact: true }).click();
    await expect(dialog).toHaveCount(0);
    await expect(work).toContainText('使用中');
    await open();
    const select = dialog.getByLabel('替代配置', { exact: true });
    await expect(select).toContainText('停止使用（清空当前活动配置）');
    await select.click();
    await expect(page.getByRole('option')).toHaveText(['停止使用（清空当前活动配置）', '日常网络配置']);
    await page.getByRole('option', { name: replacementId ? '日常网络配置' : '停止使用（清空当前活动配置）' }).click();
    expect(calls).toEqual([]);
    await dialog.screenshot({ path: testInfo.outputPath('active-removal.png') });
    await dialog.getByRole('button', { name: '确认删除' }).click();
    await expect(dialog).toHaveCount(0);
    await expect(work).toHaveCount(0);
    await expect(page.getByRole('article', { name: '配置 日常网络配置' })).toBeVisible();
    if (replacementId) await expect(page.getByRole('article', { name: '配置 日常网络配置' })).toContainText('使用中');
    else await expect(page.getByText('使用中', { exact: true })).toHaveCount(0);
    expect(calls).toEqual([['remove', 'work'], { id: 'work', expectedRevision: 1, expectedActive: true, expectedSelectionGeneration: 0, replacementId,
      ...(replacementId && { expectedReplacementRevision: 1 }) }]);
  });
}

for (const [width, height, theme] of [[1200, 800, 'light'], [900, 650, 'light'], [900, 650, 'dark']] as const) {
  test(`automatic overwrite notice and keyboard edit at ${width}px in ${theme}`, async ({ page }, testInfo) => {
    const commands: string[][] = [];
    await page.exposeFunction('recordCommand', (command: string[]) => commands.push(command));
    await page.addInitScript(() => window.addEventListener('fixture-card-command', event =>
      (window as any).recordCommand((event as CustomEvent).detail)));
    await page.setViewportSize({ width, height });
    await page.goto(`/?panel=profiles-shell&mode=unified-preview&theme=${theme}`);
    const edit = page.getByRole('article', { name: '配置 办公专线' }).getByRole('button', { name: '编辑配置' });
    await edit.focus();
    await edit.press('Enter');
    const body = page.getByLabel('配置 JSON 原文');
    await expect(body).toHaveValue(/"route"/);
    await expect(page.locator('.profile-editor-footer').getByText(overwriteNotice, { exact: true })).toBeVisible();
    const draft = '{"route":{"final":{"type":"direct"}}}';
    await body.fill(draft);
    if (width === 1200) {
      await expect(page.getByRole('dialog')).toHaveCSS('opacity', '1');
      await page.screenshot({ animations: 'disabled', path: testInfo.outputPath('subscription-edit-warning.png') });
    }
    await page.getByRole('button', { name: '保存配置', exact: true }).click();
    await expect(page.getByRole('dialog')).toHaveCount(0);
    await expect(edit).toBeFocused();
    await expect(page.getByRole('article', { name: '配置 日常网络配置' })).toContainText('使用中');
    await edit.press('Enter');
    await expect(body).toHaveValue(JSON.stringify(JSON.parse(draft), null, 2));
    await page.keyboard.press('Escape');
    await expect(edit).toBeFocused();
    expect(commands).toEqual([['update', 'office']]);
  });
}
