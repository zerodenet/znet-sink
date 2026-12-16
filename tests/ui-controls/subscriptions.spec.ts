import { expect, test, type Page } from '@playwright/test';
import { mobileDetail } from './subscription-mobile';

const main = (page: Page) => page.getByRole('article', { name: '配置 日常网络配置' });
const dialog = (page: Page) => page.getByRole('dialog');
const inspect = (page: Page) => main(page).getByRole('button', { name: '更多配置操作' }).click();
const refresh = (page: Page) => page.getByRole('button', { name: '刷新配置列表' });
const sync = (page: Page) => main(page).getByRole('button', { name: '更新订阅' });
const once = [{ command: 'proxy_config_sync_subscription', args: { id: 'main', requestId: undefined, operationId: expect.stringMatching(/^[0-9a-f]{32}$/),
  guard: { expectedActiveId: 'main', expectedSelectionGeneration: 0, expectedRevision: 1,
    expectedUrl: 'https://example.test/sub', recoverEmpty: false } } }];
const snapshot = (page: Page) => page.evaluate(() => {
  const { rows, calls, reads, replies } = window.subscriptionProbe;
  return { rows, calls, reads, replies };
});
async function open(page: Page, scenario: string) {
  await page.goto('/?panel=subscriptions&receipt=' + scenario);
  await expect(main(page)).toContainText('使用中');
  return snapshot(page);
}

async function locked(page: Page) {
  await expect(main(page)).toContainText('应用结果尚未确认');
  await expect(sync(page)).toBeDisabled();
  await expect(main(page).getByRole('button', { name: '编辑配置' })).toBeDisabled();
  await expect(page.getByRole('button', { name: '更新全部订阅' })).toBeDisabled();
  await inspect(page);
  await expect(dialog(page)).toContainText('应用结果尚未确认');
  for (const name of ['立即更新', '编辑订阅属性', '取消订阅（保留配置）', '删除配置', '查看 / 编辑 JSON']) {
    await expect(dialog(page).getByRole('button', { name, exact: true })).toBeDisabled();
  }
  await expect(dialog(page).getByRole('button', { name: '完成本地保存' })).toHaveCount(0);
  await expect(page.locator('body')).not.toContainText('private-canary');
}

async function reread(page: Page) {
  const before = await snapshot(page);
  await refresh(page).click();
  await expect.poll(() => snapshot(page)).toEqual({ ...before, reads: before.reads + 1, replies: before.replies + 1 });
}

test('unknown inspection fixes source and preserves uncertainty without synchronize, cache reset or unsafe revision rounding', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 480 });
  const initial = await open(page, 'unsafe');
  await locked(page);
  await expect(dialog(page)).toContainText('修订无法确认');
  await expect(dialog(page)).not.toContainText('1844674407370955');
  await page.keyboard.press('Escape');
  await reread(page);
  await locked(page);
  expect((await snapshot(page)).rows).toEqual(initial.rows);
  expect((await snapshot(page)).calls).toEqual([]);

  // The mobile check is a read of current state, never an acknowledgement or retry.
  const log = await mobileDetail(page, { enabled: false, nodeCount: 11 }, 480);
  expect((await log.jsonValue()).revision).toBe(2);
  await expect(page.getByText('11 个节点', { exact: true })).toBeVisible();
  const update = page.getByRole('button', { name: '立即更新' });
  await update.click();
  const check = page.getByRole('button', { name: '刷新核对' });
  await expect(check).toBeInViewport({ ratio: 1 });
  expect((await check.boundingBox())!.height).toBeGreaterThanOrEqual(44);
  await expect(page.locator('body')).toContainText('订阅结果未确认');
  const before = await log.jsonValue();
  expect(before.revision).toBe(3);
  expect(before.writes).toEqual([['proxy_config_sync_subscription', 'prof-1']]);
  await check.click();
  await expect(page.getByText('17 个节点', { exact: true })).toBeVisible();
  await expect.poll(() => log.jsonValue()).toEqual({ ...before, reads: before.reads + 1 });
  await expect(update).toBeDisabled();
  await expect(page.getByRole('button', { name: '删除配置' })).toBeDisabled();
  await expect(page.locator('body')).toContainText('应用结果尚未确认');
  await expect(page.getByText('订阅更新成功')).toHaveCount(0);
  await expect(page.locator('body')).not.toContainText('private-canary');
  expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
});

test('closing read-only inspection permits return while late reply cannot recreate the panel or clear source state', async ({ page }) => {
  await open(page, 'late');
  await refresh(page).click();
  await expect.poll(async () => (await snapshot(page)).reads).toBe(2);
  await inspect(page);
  await expect(dialog(page)).toContainText('修订 #1');
  await page.keyboard.press('Escape');
  await sync(page).click();
  await expect(main(page)).toContainText('应用结果尚未确认');
  const before = await snapshot(page);
  expect(before.replies).toBe(before.reads - 1);
  await page.evaluate(() => window.subscriptionProbe.release());
  await expect.poll(() => snapshot(page)).toEqual({ ...before, replies: before.reads, calls: once });
  await expect(dialog(page)).toHaveCount(0);
  await locked(page);
  await expect(dialog(page)).toContainText('修订 #3');
  await page.keyboard.press('Escape');
  await expect(main(page)).toContainText('应用结果尚未确认');
});

test('profile quota distinguishes missing, partial and unsafe usage from explicit zero', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 800 });
  await page.goto('/?panel=subscriptions&mode=quota-facts');
  for (const name of ['额度已提供但用量未知', '只有上传已采样', '数值无法确认', '合计越界', '明确的零用量']) {
    const zero = name === '明确的零用量';
    const card = page.getByRole('article', { name: `配置 ${name}` });
    await expect(card).toContainText(zero ? '已用流量 0 B / 100 B' : '总额度 100 B');
    if (zero) await expect(card.getByRole('progressbar')).toHaveAttribute('value', '0');
    else {
      await expect(card.locator('progress')).toHaveCount(0);
      await expect(card).not.toContainText('%');
    }
    await card.getByRole('button', { name: '更多配置操作' }).click();
    const source = page.getByRole('region', { name: `订阅属性 ${name}` });
    if (zero) {
      await expect(source).toContainText('已用 0 B / 总量 100 B');
      await expect(source.getByText('0.0%', { exact: true })).toBeVisible();
      await expect(source.getByRole('progressbar')).toHaveAttribute('value', '0');
    } else {
      await expect(source).toContainText('已用 未知 / 总量 100 B');
      await expect(source.locator('progress')).toHaveCount(0);
      await expect(source).not.toContainText('%');
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await page.keyboard.press('Escape');
    await expect(source).toHaveCount(0);
  }
});

test('profile subscription errors warn against resubmission without exposing provider text', async ({ page }) => {
  await page.goto('/?panel=subscriptions&mode=quota-facts');
  const card = page.getByRole('article', { name: '配置 数值无法确认' });
  const warning = '订阅结果未确认；请先核对已保存材料与运行状态，不要重复提交。';
  await expect(card.getByRole('alert')).toHaveText(warning);
  await expect(page.locator('body')).not.toContainText('private-canary');
  await card.getByRole('button', { name: '更多配置操作' }).click();
  const source = page.getByRole('region', { name: '订阅属性 数值无法确认' });
  await expect(source.getByRole('alert')).toHaveText(warning);
  await expect(page.locator('body')).not.toContainText('private-canary');
});

test('profile pending subscription refresh reads host state without repeating the write', async ({ page }) => {
  await page.goto('/?panel=subscriptions&mode=pending-sync');
  const card = page.getByRole('article', { name: '配置 日常网络配置' });
  const update = card.getByRole('button', { name: '更新订阅', exact: true });
  const bulk = page.getByRole('button', { name: '更新全部订阅' });
  const refresh = page.getByRole('button', { name: '刷新配置列表' });
  await expect(bulk).toBeEnabled();
  const log = await page.evaluateHandle(() => {
    const calls: string[][] = [];
    window.addEventListener('fixture-card-command', event => calls.push((event as CustomEvent<string[]>).detail));
    window.addEventListener('fixture-subscription-list', () => calls.push(['list']));
    return calls;
  });
  await update.click();
  await expect(page.getByRole('alert')).toHaveText('运行回执已返回，但订阅保存结果未能确认；不会自动重试');
  await expect(card).toContainText('应用结果尚未确认');
  await expect(refresh).toBeEnabled();
  await expect(update).toBeDisabled();
  await expect(bulk).toBeDisabled();
  expect(await log.jsonValue()).toEqual([['sync', 'main'], ['list']]);
  await refresh.click();
  await expect(card).toContainText('应用结果尚未确认');
  await expect(update).toBeDisabled();
  await expect(bulk).toBeDisabled();
  await card.getByRole('button', { name: '更多配置操作' }).click();
  const source = page.getByRole('region', { name: '订阅属性 日常网络配置' });
  await expect(source).toContainText('上一次订阅应用结果尚未确认，暂不能更新。可刷新配置列表查看最新状态。');
  await expect(source.getByRole('button', { name: '立即更新' })).toBeDisabled();
  expect(await log.jsonValue()).toEqual([['sync', 'main'], ['list'], ['list']]);
});

async function openManagedSource(page: Page) {
  await page.goto('/?panel=subscriptions&mode=managed-usage');
  const card = page.getByRole('article', { name: '配置 狗梯 / Developer Licenses' });
  await expect(card.getByRole('progressbar')).toHaveAttribute('value', '37.5');
  await card.getByRole('button', { name: '更多配置操作' }).click();
  return page.getByRole('region', { name: '订阅属性 狗梯 / Developer Licenses' });
}

test('managed subscription card shows aggregate quota, ratio, expiry and ownership', async ({
  page,
}) => {
  const source = await openManagedSource(page);

  await expect(
    source.getByText('狗梯 / Developer Licenses', { exact: true }),
  ).toBeVisible();
  await expect(
    page.getByText('由 Connect 托管', { exact: true }),
  ).toBeVisible();
  await expect(source.getByText('来源：狗梯（密封只读）', { exact: true })).toBeVisible();
  await expect(page.getByText(/已用 375 B \/ 总量 1000 B/)).toBeVisible();
  await expect(page.getByText('37.5%', { exact: true })).toBeVisible();
  await expect(source.getByText(/到期：/)).toBeVisible();
  await expect(page.getByText(/剩 \d+ 天/)).toBeVisible();
  await expect(source.getByRole('button', { name: '前往来源插件' })).toBeEnabled();
  await expect(source.getByRole('button', { name: '立即更新' })).toHaveCount(0);
});

test('mounted subscription page refreshes the sync time on background completion', async ({
  page,
}) => {
  const source = await openManagedSource(page);
  const syncTime = source.getByLabel('来源同步时间');
  await expect(syncTime).toBeVisible();
  const before = await syncTime.textContent();
  await page.evaluate(() => {
    window.dispatchEvent(
      new CustomEvent('fixture-subscription-synced', { detail: 1790568600000 }),
    );
    window.dispatchEvent(
      new CustomEvent('proxy-configs:updated', { detail: 'managed-connect' }),
    );
  });
  await expect(syncTime).not.toHaveText(before!);
  await expect(syncTime).toContainText(await page.evaluate(() => new Date(1790568600000).toLocaleString('zh-CN')));
  await expect(page.getByText(/已用 375 B \/ 总量 1000 B/)).toBeVisible();
});

test('320px subscription quota stays unknown for missing and unsafe usage, while real zero stays zero', async ({ page }) => {
  for (const [kind, fields] of [
    ['missing', {}], ['partial', { uploadBytes: 10 }],
    ['unsafe', { usedBytes: Number.MAX_SAFE_INTEGER + 1, uploadBytes: 2, downloadBytes: 3, lastError: '结果未知 private-canary' }],
    ['overflow', { uploadBytes: Number.MAX_SAFE_INTEGER, downloadBytes: 1 }],
    ['zero', { usedBytes: 0 }],
  ] as const) {
    const log = await mobileDetail(page, { totalBytes: 100, enabled: false, ...fields });
    expect((await log.jsonValue()).revision).toBe(2);
    const card = page.locator('[data-slot="card"]').filter({ hasText: '订阅流量' });
    await expect(card).toContainText(kind === 'zero' ? '0 B / 100 B' : '用量未知 / 100 B');
    if (kind === 'zero') {
      await expect(card).toContainText('0.0%');
      await expect(card.getByRole('progressbar')).toHaveAttribute('aria-valuenow', '0');
    } else {
      await expect(card).not.toContainText('%');
      await expect(card.getByRole('progressbar')).toHaveCount(0);
    }
    if (kind === 'partial') {
      await expect(card).toContainText('上传 10 B');
      await expect(card).toContainText('下载 —');
    }
    if (kind === 'unsafe' || kind === 'overflow') await expect(card).toContainText('来源数值无法确认');
    await expect(card).toContainText('额度采样时间未提供');
    await expect(page.getByText('未更新', { exact: true })).toBeVisible();
    await expect(page.locator('body')).not.toContainText('private-canary');
    await expect(page.getByText('自动更新已停用')).toBeVisible();
    const update = page.getByRole('button', { name: '立即更新' });
    if (kind === 'unsafe') await expect(update).toBeDisabled();
    else await expect(update).toBeEnabled();
    expect((await log.jsonValue()).writes).toEqual([]);
    expect(await card.evaluate(el => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().right <= innerWidth)).toBe(true);
    expect(await page.evaluate(() => innerWidth === 320 && document.documentElement.scrollWidth <= innerWidth)).toBe(true);
  }
});

test('a missing mobile subscription detail never falls back to the current profile', async ({ page }) => {
  const log = await mobileDetail(page, { nodeCount: 17 });
  await page.evaluate(() => {
    const shell = (window as unknown as {
      __mobileUiPolishFixture: { openPage(page: string, params: { profileId: string }): void };
    }).__mobileUiPolishFixture;
    shell.openPage('profile-detail', { profileId: 'gone' });
  });
  await expect(page.getByText('未找到该配置，可能已被移除。')).toBeVisible();
  await expect(page.getByRole('button', { name: '立即更新' })).toHaveCount(0);
  expect((await log.jsonValue()).writes).toEqual([]);
});

test('explicit manual synchronization remains available when automatic participation is paused', async ({
  page,
}) => {
  await page.addInitScript(() => {
    (window as unknown as { manualSyncIds: string[] }).manualSyncIds = [];
    window.addEventListener('fixture-card-command', event => {
      const [command, id] = (event as CustomEvent<string[]>).detail;
      if (command === 'sync') (window as unknown as { manualSyncIds: string[] }).manualSyncIds.push(id);
    });
  });
  await page.goto('/?panel=subscriptions&mode=quota-facts');
  const paused = page.getByRole('article', { name: '配置 自动暂停仍可手动' });
  await paused.getByRole('button', { name: '更多配置操作' }).click();
  await expect(page.getByRole('dialog')).toContainText('自动更新已停用');
  await expect(page.getByRole('dialog').getByRole('button', { name: '立即更新', exact: true })).toBeEnabled();
  await page.keyboard.press('Escape');
  await paused.getByRole('button', { name: '更新订阅', exact: true }).click();
  await expect
    .poll(() =>
      page.evaluate(
        () => (window as unknown as { manualSyncIds: string[] }).manualSyncIds,
      ),
    )
    .toEqual(['paused']);
  await expect(
    paused.getByRole('button', { name: '更新订阅', exact: true }),
  ).toBeEnabled();
});

test('conditional metadata changes only on explicit revision-bound source save, never sync or clear other pending results', async ({ page }) => {
  const before = await open(page, 'validators');
  await expect(main(page)).toContainText('条件同步记录不可用');
  await inspect(page);
  const edit = dialog(page).getByRole('button', { name: '编辑订阅属性' });
  await edit.click();
  const ua = dialog(page).getByLabel('User-Agent', { exact: true });
  await ua.fill('Changed-UA');
  await page.keyboard.press('Escape');
  await expect(dialog(page)).toHaveCount(0);
  expect(await snapshot(page)).toEqual(before);
  await inspect(page);
  await edit.click();
  await expect(ua).toHaveValue('');
  await ua.fill('Changed-UA');
  await dialog(page).getByRole('button', { name: '保存属性' }).click();
  await expect(dialog(page)).toHaveCount(0);
  await reread(page);
  const after = await snapshot(page);
  const [original] = before.rows;
  expect(after.calls).toEqual([{ command: 'proxy_config_update', args: { input: {
    id: 'main', name: original.name, expectedRevision: 1, subscription: {
      url: original.subscription!.url, enabled: false, format: 'auto', updateIntervalSecs: 3600,
      userAgent: 'Changed-UA', useProxy: undefined,
    },
  } } }]);
  expect(after.rows).toEqual([{ ...original, revision: 2, subscription: { ...original.subscription,
    userAgent: 'Changed-UA', etag: null, lastModified: null, contentSha256: null } }, before.rows[1]]);
  await expect(page.getByRole('article', { name: '配置 工作配置' })).toContainText('应用结果尚未确认');
  await expect(main(page)).toContainText('条件同步记录不可用');
  await expect(page.locator('body')).not.toContainText('private-canary');
  await inspect(page);
  await edit.click();
  await expect(ua).toHaveValue('Changed-UA');
});

test('a returned candidate with unknown apply is not an authoritative receipt for local publication', async ({ page }) => {
  const before = await open(page, 'unknown');
  await sync(page).click();
  await locked(page);
  await expect(dialog(page)).toContainText('修订 #3');
  const after = await snapshot(page);
  await expect(dialog(page).getByRole('alert')).toContainText('订阅结果未确认');
  expect(after.calls).toEqual(once);
  const [original, other] = before.rows;
  expect(after.rows).toEqual([{ ...original, revision: 3, subscription: {
    ...original.subscription, pendingApply: { candidateRevision: 2, startedAtUnixMs: 100 },
  } }, other]);
  await page.keyboard.press('Escape');
  await reread(page);
  await locked(page);
});

test('pending subscription write prevents repeated submit and closing until the original reply, then stays locked on unknown', async ({ page }) => {
  const before = await open(page, 'busy');
  await inspect(page);
  const update = dialog(page).getByRole('button', { name: '立即更新' });
  await update.click();
  await expect.poll(async () => (await snapshot(page)).calls).toEqual(once);
  await expect(update).toBeDisabled();
  await expect(page.getByRole('button', { name: '刷新配置列表', includeHidden: true })).toBeDisabled();
  await expect(dialog(page).getByRole('button', { name: '关闭' })).toHaveCount(0);
  await page.keyboard.press('Escape');
  await expect(dialog(page)).toBeVisible();
  expect(await snapshot(page)).toEqual({ ...before, calls: once });
  await page.evaluate(() => window.subscriptionProbe.release());
  await expect(dialog(page)).toContainText('应用结果尚未确认');
  await expect(update).toBeDisabled();
  await page.keyboard.press('Escape');
  await locked(page);
  expect((await snapshot(page)).calls).toEqual(once);
});

test('failed local publication preserves evidence and does not automatically replay or clear uncertainty', async ({ page }) => {
  for (const scenario of ['failed', 'unmarked']) {
    const before = await open(page, scenario);
    await sync(page).click();
    await expect(main(page)).toContainText('应用结果尚未确认');
    const after = await snapshot(page);
    expect(after.calls).toEqual(once);
    if (scenario === 'failed') {
      expect(after.rows[0].subscription?.pendingApply).toEqual({ candidateRevision: 2, startedAtUnixMs: 100 });
      await expect(page.getByRole('alert')).toContainText('订阅保存结果未能确认');
    } else expect(after.rows).toEqual(before.rows);
    await reread(page);
    await locked(page);
    await page.keyboard.press('Escape');
    await expect(main(page)).toContainText('应用结果尚未确认');
    expect((await snapshot(page)).calls).toEqual(once);
  }
});

test('prepared receipt-less or stale records remain inspection-only despite a recorded candidate', async ({ page }) => {
  for (const scenario of ['prepared', 'stale']) {
    const before = await open(page, scenario);
    await reread(page);
    await expect(page.getByRole('article', { name: '配置 工作配置' }).getByRole('button', { name: '编辑配置' })).toBeEnabled();
    await locked(page);
    await expect(dialog(page)).toContainText(scenario === 'prepared' ? '修订 #3' : '修订 #4');
    expect((await snapshot(page)).calls).toEqual([]);
    expect((await snapshot(page)).rows).toEqual(before.rows);
    expect(before.rows[0].subscription?.pendingApply).toEqual({ candidateRevision: 2, startedAtUnixMs: 100 });
  }
});
