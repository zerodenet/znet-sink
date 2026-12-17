import { expect, test, type Page } from '@playwright/test';
import { openMobileMenusFixture } from './mobile-v2-menus-fixture';

const source = 'https://example.test/sub';
type Scenario = 'pending' | 'unknown' | 'reject' | 'slow' | 'retry' | 'placeholder' | 'saved' | 'ok' | 'memory' | 'sync' | 'activate' | 'power' | 'delayed' | 'conflict' | 'update';
type Harness = Window & {
  __TAURI_INTERNALS__: { invoke(command: string, args?: Record<string, unknown>): Promise<unknown> };
  __mobileUiPolishFixture: { openPage(name: string, params?: Record<string, string>): void; openSheet(sheet: object): void };
  __mobileToastHarness: { getToast(): unknown };
  writes: string[];
  release(): void;
};

async function setup(page: Page, scenario: Scenario, race = '') {
  await openMobileMenusFixture(page, { detailSubscriptionId: 'detail' });
  await page.evaluate(({ scenario, source, race }) => {
    const w = window as unknown as Harness;
    const host = w.__TAURI_INTERNALS__;
    const invoke = host.invoke;
    w.writes = [];
    const gate = new Promise<void>(resolve => { w.release = resolve; });
    const config = { id: 'sample', revision: 3, name: '测试', subscription: { url: source, enabled: true }, content: { outbounds: [] } };
    let active = 'prof-1';
    let stored: Record<string, unknown> = config;
    let detail: Record<string, unknown> | undefined;
    host.invoke = async (cmd, args) => {
      if (cmd === 'platform_clipboard_read') return { status: 'ok', text: source };
      if (cmd === 'app_config_get' && scenario === 'pending') {
        return { ...await invoke(cmd, args) as object, pendingProxyConfigActivation: { id: 'pending' } };
      }
      if (cmd === 'app_config_get') return { ...await invoke(cmd, args) as object, activeProxyConfigId: active,
        selectionGeneration: race === 'aba' && w.writes.length >= 2 ? 11 : active === 'prof-1' ? 9 : 10 };
      if (cmd === 'proxy_config_get' && args?.id === config.id) return stored;
      if (cmd === 'proxy_config_get' && args?.id === 'detail' && detail) return detail;
      if (cmd === 'proxy_config_list' && active === config.id) return [stored, ...await invoke(cmd, args) as object[]];
      if (scenario === 'power' && cmd === 'gui_connect') {
        w.writes.push(cmd);
        throw { code: 'failed' };
      }
      if (scenario === 'power' && w.writes.length && cmd === 'gui_mobile_platform_snapshot') {
        return { ...await invoke(cmd, args) as object, kernelState: 'ready' };
      }
      if (scenario === 'power' && w.writes.length && cmd === 'gui_connection_status') {
        return { ...await invoke(cmd, args) as object, connected: true, stage: 'connected' };
      }
      if (/^gui_(connect|disconnect)$/.test(cmd)) w.writes.push(cmd);
      if (!/^proxy_config_(add_subscription|set_active|sync_subscription|update|import|create|remove)$/.test(cmd)) return invoke(cmd, args);
      w.writes.push(cmd);
      if (scenario === 'placeholder' && ['proxy_config_sync_subscription', 'proxy_config_set_active'].includes(cmd)) {
        const guard = args?.guard as Record<string, unknown>;
        if (guard?.expectedUrl !== source || guard.expectedRevision !== stored.revision || guard.expectedActiveId !== 'prof-1' ||
            guard.expectedSelectionGeneration !== 9 || guard.recoverEmpty || args?.id !== config.id) throw { code: 'conflict' };
      }
      if (scenario === 'unknown' && race === 'timeout') throw { code: 'timeout' };
      if (scenario === 'unknown') throw { code: 'config_apply_uncertain' };
      if (scenario === 'conflict') throw { code: 'conflict', message: '配置版本冲突' };
      if (scenario === 'update') {
        if (w.writes.length === 1) {
          detail = { ...config, id: args?.id, subscription: { ...config.subscription, lastError: 'failed', lastErrorReason: 'subscription_http' } };
          throw { code: 'failed', details: { reason: 'subscription_http' } };
        }
        detail = { ...config, id: args?.id, revision: 4 };
        return { config: detail, contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: null };
      }
      if (scenario === 'delayed') await gate;
      if (['memory', 'sync', 'activate'].includes(scenario)) {
        throw { code: 'invalid_argument', details: { savedConfigId: config.id, savedConfigStage: scenario } };
      }
      if (scenario === 'slow' || (scenario === 'retry' && w.writes.length === 2)) await gate;
      if (scenario === 'reject' || scenario === 'slow' || (scenario === 'retry' && w.writes.length === 1)) {
        throw { code: 'invalid_argument', message: '校验失败' };
      }
      if (cmd === 'proxy_config_set_active') {
        if (stored.subscription == null) {
          const guard = args?.guard as Record<string, unknown>;
          if (args?.id !== stored.id || guard?.expectedActiveId !== 'prof-1' || guard.expectedSelectionGeneration !== 9 ||
              guard.expectedRevision !== stored.revision) throw { code: 'conflict' };
        }
        if (race === 'lost') throw new Error('no receipt');
        active = String(args?.id);
        return { status: 'not-submitted', trigger: 'switch-config', profileId: active, coreInstanceId: null, configRevision: null };
      }
      if (cmd === 'proxy_config_import') {
        if ((args?.input as { activate: boolean }).activate !== false) throw { code: 'invalid_argument' };
        stored = { ...config, subscription: null };
        return [stored, null];
      }
      if (cmd === 'proxy_config_update') {
        const input = args?.input as typeof config & { expectedRevision: number };
        if (scenario === 'placeholder' && (input.id !== config.id || input.expectedRevision !== 3)) throw new Error('revision');
        if (scenario === 'ok') {
          if (input.id !== 'detail' || input.expectedRevision !== 2) throw new Error('revision');
          return [{ ...config, id: input.id, name: input.name.trim(), revision: 3 }, null];
        }
        stored = { ...config, ...input, revision: 4, content: null };
        if (race === 'source') {
          const receipt = stored;
          stored = { ...stored, subscription: { url: source + '?changed' }, revision: 5 };
          return [receipt, null];
        }
        if (race === 'leave') await gate;
        return [stored, null];
      }
      if (scenario === 'placeholder' && cmd === 'proxy_config_add_subscription') {
        stored = { ...config, content: null, subscription: { ...config.subscription, lastError: 'failed', lastErrorReason: 'subscription_download' } };
        if (race === 'no-proof') stored.subscription = config.subscription;
        if (race === 'candidate') stored.subscription = { ...config.subscription, lastError: 'failed', lastErrorReason: 'subscription_candidate' };
        return { config: stored, contentUpdated: false, ruleSetsUpdated: 0, applyOutcome: null };
      }
      if (cmd === 'proxy_config_sync_subscription') stored = { ...config, revision: 5 };
      if (race === 'stale-sync') stored.revision = 4;
      return { config: stored, contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: scenario === 'saved' ? { status: 'failed' } : null };
    };
  }, { source, scenario, race });
}

const open = (page: Page, name: string) => page.evaluate(name =>
  (window as unknown as Harness).__mobileUiPolishFixture.openPage(name, { profileId: 'detail' }), name);
const writes = (page: Page) => page.evaluate(() => (window as unknown as Harness).writes);
const release = (page: Page) => page.evaluate(() => (window as unknown as Harness).release());
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });
async function submit(page: Page, sheet = false) {
  if (sheet) await page.evaluate(() => (window as unknown as Harness).__mobileUiPolishFixture.openSheet({ kind: 'profile-add' }));
  else await open(page, 'import-link');
  await page.getByPlaceholder(/^https:/).first().fill(source);
  await button(page, '导入订阅').click();
}

for (const scenario of ['sync', 'unknown'] as const) {
  test('add sheet keeps the draft and blocks replay after ' + scenario, async ({ page }) => {
    await setup(page, scenario);
    await submit(page, true);
    const sheet = page.locator('[data-profile-add-sheet]');
    const dialog = page.getByRole('dialog', { name: scenario === 'unknown' ? '订阅导入结果未确认' : '导入订阅失败' });
    const message = scenario === 'sync' ? '订阅已保存，更新失败，请核对已有配置。' : '订阅结果尚未确认，请核对已保存配置和运行状态。';
    await expect(page.getByText(message, { exact: true })).toHaveCount(1);
    await expect(dialog).toContainText(message);
    await expect(dialog).toBeFocused();
    await expect(sheet.locator('[role=alert]')).toHaveCount(0);
    await expect(button(page, '重试')).toHaveCount(0);
    expect(await page.evaluate(() => (window as unknown as Harness).__mobileToastHarness.getToast())).toBeNull();
    await button(page, '稍后').click();
    const submitButton = button(page, '导入订阅');
    await expect(submitButton).toBeFocused();
    await expect(sheet.locator('#profile-add-remote-source')).toHaveValue(source);
    await expect(sheet.locator('#profile-add-remote-name')).not.toHaveValue('');
    await expect(sheet.getByText(/已识别：/)).toBeVisible();
    await submitButton.click();
    await expect(dialog).toContainText(/核对/);
    await page.evaluate(() => window.dispatchEvent(new Event('mobile:back', { cancelable: true })));
    await expect(dialog).toHaveCount(0);
    await expect(submitButton).toBeFocused();
    expect(await writes(page)).toEqual(['proxy_config_add_subscription']);
  });
}

test('command timeout without a receipt is not a confirmed import failure', async ({ page }) => {
  await setup(page, 'unknown', 'timeout');
  await submit(page, true);
  const dialog = page.getByRole('dialog', { name: '订阅导入结果未确认' });
  await expect(dialog).toContainText('保存结果未确认，请先核对配置列表。');
  await expect(button(page, '重试')).toHaveCount(0);
  await button(page, '稍后').click();
  await button(page, '导入订阅').click();
  await expect(dialog).toContainText('不要重复提交');
  expect(await writes(page)).toEqual(['proxy_config_add_subscription']);
});

for (const scenario of ['unknown', 'saved', 'memory', 'sync', 'activate'] as const) {
  test('no power or create replay after ' + scenario, async ({ page }) => {
    await setup(page, scenario);
    await submit(page);
    await expect(page.getByText(scenario === 'unknown' ? '订阅导入结果未确认' : '导入订阅失败')).toBeVisible();
    await expect(button(page, '重试')).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(page.getByPlaceholder(/^https:/)).toHaveValue(source);
    await button(page, '导入订阅').click();
    await expect(page.getByText(/核对/).first()).toBeVisible();
    expect(await writes(page)).toEqual(['proxy_config_add_subscription']);
  });
}

for (const mode of ['link', 'clipboard']) {
  test('pending blocks ' + mode + ' visibly', async ({ page }) => {
    await setup(page, 'pending');
    if (mode === 'link') await submit(page);
    else {
      await open(page, 'import-clipboard');
      await button(page, '重新读取剪贴板').click();
      await button(page, '导入配置').click();
    }
    await expect(page.getByText(/上一次配置切换尚未确认/)).toHaveCount(1);
    expect(await writes(page)).toEqual([]);
  });
}

test('empty files stay editable and a valid file returns past the hub', async ({ page }) => {
  await setup(page, 'ok');
  await open(page, 'import');
  await open(page, 'import-file');
  for (const [i, body] of ['', '  ', 'proxies: []'].entries()) {
    const name = i + '.yaml';
    await page.locator('input[type=file]').setInputFiles({ name, mimeType: 'text/yaml', buffer: Buffer.from(body) });
    await expect(page.getByText(name).first()).toBeVisible();
    await button(page, '确认导入').click();
    if (i < 2) {
      await expect(page.getByText('配置内容不能为空')).toBeVisible();
      expect(await writes(page)).toEqual([]);
    }
  }
  await expect(button(page, '确认导入')).toHaveCount(0);
  await expect(page.getByText('从文件导入')).toHaveCount(0);
  expect(await writes(page)).toEqual(['proxy_config_import', 'proxy_config_set_active']);
});

test('detail save failure has one inline owner and retains draft', async ({ page }) => {
  await setup(page, 'reject');
  await open(page, 'profile-detail');
  const name = page.getByPlaceholder('请输入配置名称');
  await name.fill('草稿');
  await page.getByRole('button', { name: /^高级选项/ }).click();
  const dns = button(page, 'DNS 来源');
  await dns.click();
  await page.getByRole('option', { name: '客户端', exact: true }).click();
  await button(page, '保存').click();
  await expect(page.getByRole('alert')).toHaveCount(1);
  await expect(name).toHaveValue('草稿');
  await dns.click();
  await expect(page.getByRole('option', { selected: true })).toHaveText('客户端');
  await page.keyboard.press('Escape');
  await expect(page.getByRole('alert')).toHaveCount(1);
  expect(await page.evaluate(() => (window as unknown as Harness).__mobileToastHarness.getToast())).toBeNull();
});

for (const key of ['Escape', 'mobile:back', 'outside click', 'outside click across rejection']) {
  test('submitting sheet consumes ' + key, async ({ page }) => {
    await setup(page, 'slow');
    await submit(page, true);
    await expect.poll(() => writes(page)).toHaveLength(1);
    const acrossRejection = key === 'outside click across rejection';
    if (acrossRejection) {
      // Deliver the deferred outside handler only after the host has rejected the write.
      const now = Date.now();
      await page.clock.install({ time: now });
      await page.clock.pauseAt(now + 1000);
      await expect(page.getByPlaceholder(/^https:/).first()).toBeDisabled();
      expect(await page.evaluate(() => document.elementFromPoint(10, 10)?.getAttribute('data-slot'))).toBe('sheet-overlay');
    }
    if (key === 'Escape') await page.keyboard.press(key);
    else if (key === 'outside click' || acrossRejection) await page.mouse.click(10, 10);
    else await page.evaluate(() => window.dispatchEvent(new Event('mobile:back', { cancelable: true })));
    await expect(page.locator('[data-profile-add-sheet]')).toBeVisible();
    await release(page);
    if (acrossRejection) {
      await expect(page.getByPlaceholder(/^https:/).first()).toBeEnabled();
      await page.clock.runFor(50);
      await expect(page.locator('[data-profile-add-sheet]')).toHaveAttribute('data-state', 'open');
      await page.clock.resume();
    }
    await expect(page.getByPlaceholder(/^https:/).first()).toBeEnabled();
    const error = page.getByRole('dialog', { name: '导入订阅失败' });
    await expect(error).toContainText('订阅校验失败，请检查输入后重试。');
    await page.keyboard.press('Escape');
    await expect(error).toHaveCount(0);
    await expect(button(page, '导入订阅')).toBeFocused();
    await expect(page.getByPlaceholder(/^https:/).first()).toHaveValue(source);
    expect(await writes(page)).toEqual(['proxy_config_add_subscription']);
    if (acrossRejection) await page.mouse.click(10, 10);
    else await page.keyboard.press('Escape');
    await expect(page.getByPlaceholder(/^https:/).first()).toHaveCount(0);
  });
}

test('retry occupies the same submission and pops only the import flow', async ({ page }) => {
  await setup(page, 'retry');
  await open(page, 'import');
  await submit(page);
  await button(page, '重试').click();
  await expect.poll(() => writes(page)).toHaveLength(2);
  await expect(page.locator('form button[type=submit]')).toBeDisabled();
  await page.locator('form').evaluate(form => (form as HTMLFormElement).requestSubmit());
  await release(page);
  await expect(page.getByPlaceholder(/^https:/)).toHaveCount(0);
  await expect(page.getByText('从文件导入')).toHaveCount(0);
  expect((await writes(page)).filter(cmd => cmd === 'proxy_config_add_subscription')).toHaveLength(2);
});

test('add sheet resubmits the saved placeholder without creating a second subscription', async ({ page }) => {
  await setup(page, 'placeholder');
  await submit(page, true);
  const error = page.getByRole('dialog', { name: '导入订阅失败' });
  await expect(error).toContainText('订阅已保存，下载或校验失败，可重试下载。');
  await page.mouse.click(10, 10);
  await expect(error).toHaveCount(0);
  await button(page, '导入订阅').click();
  await expect(page.locator('[data-profile-add-sheet]')).toHaveCount(0);
  expect(await writes(page)).toEqual(['proxy_config_add_subscription', 'proxy_config_update', 'proxy_config_sync_subscription', 'proxy_config_set_active']);
});

test('resubmitting from the form updates only its own placeholder', async ({ page }) => {
  await setup(page, 'placeholder');
  await submit(page);
  await expect(button(page, '重试')).toBeVisible();
  await page.keyboard.press('Escape');
  await button(page, '导入订阅').click();
  await expect(page.getByPlaceholder(/^https:/)).toHaveCount(0);
  expect((await writes(page)).slice(0, 3)).toEqual(['proxy_config_add_subscription', 'proxy_config_update', 'proxy_config_sync_subscription']);
  expect(await writes(page)).toEqual(['proxy_config_add_subscription', 'proxy_config_update', 'proxy_config_sync_subscription', 'proxy_config_set_active']);
  expect((await writes(page)).filter(cmd => cmd === 'proxy_config_add_subscription')).toHaveLength(1);
});

for (const race of ['no-proof', 'candidate', 'aba', 'source', 'leave', 'stale-sync', 'lost']) {
  test('retry stops at the last authorized step: ' + race, async ({ page }) => {
    await setup(page, 'placeholder', race);
    await submit(page);
    await expect(page.getByText('导入订阅失败')).toBeVisible();
    const expected = ['proxy_config_add_subscription'];
    if (race === 'no-proof' || race === 'candidate') {
      await expect(button(page, '重试')).toHaveCount(0);
    } else {
      await button(page, '重试').click();
      expected.push('proxy_config_update');
      if (race === 'leave') {
        await expect.poll(() => writes(page)).toEqual(expected);
        await open(page, 'import-file');
        await release(page);
        await expect(page.getByText(/待重试配置已变化/).first()).toBeVisible();
      } else {
        await expect(page.getByText('导入订阅失败')).toBeVisible();
        if (race === 'stale-sync' || race === 'lost') expected.push('proxy_config_sync_subscription');
        if (race === 'lost') {
          expected.push('proxy_config_set_active');
          await page.keyboard.press('Escape');
          await open(page, 'profile-detail');
          await expect(button(page, '删除配置')).toBeDisabled();
        }
      }
    }
    expect(await writes(page)).toEqual(expected);
  });
}

test('a connect retry observes the newly running host without disconnecting', async ({ page }) => {
  await setup(page, 'power');
  await button(page, '开启代理连接').click();
  await button(page, '重试').click();
  await expect(button(page, '重试')).toHaveCount(0);
  await expect(button(page, '开启代理连接')).toHaveCount(0);
  expect(await writes(page)).toEqual(['gui_connect']);
});

test('unknown detail save locks every write until reconciliation', async ({ page }) => {
  await setup(page, 'unknown');
  await open(page, 'profile-detail');
  await page.getByPlaceholder('请输入配置名称').fill('草稿');
  await button(page, '保存').click();
  await expect(page.getByRole('alert')).toHaveCount(1);
  for (const name of ['保存', '立即更新', '切换为此配置', '删除配置']) {
    await expect(button(page, name)).toBeDisabled();
  }
  expect(await writes(page)).toEqual(['proxy_config_update']);
});

test('late success cannot navigate away from a different route', async ({ page }) => {
  await setup(page, 'delayed');
  await submit(page);
  await expect.poll(() => writes(page)).toHaveLength(1);
  await open(page, 'import-file');
  await expect(page.getByText('从文件导入').first()).toBeVisible();
  await release(page);
  await expect(page.getByText('配置添加成功')).toBeVisible();
  await expect(button(page, '确认导入')).toBeVisible();
  expect(await writes(page)).toEqual(['proxy_config_add_subscription']);
});

test('restoring a previous error never restores a write action', async ({ page }) => {
  await setup(page, 'reject');
  await submit(page);
  await expect(button(page, '重试')).toBeVisible();
  await page.evaluate(() => history.back());
  await expect(button(page, '导入订阅')).toBeVisible();
  await page.evaluate(() => history.forward());
  await expect(page.getByText('导入订阅失败')).toBeVisible();
  await expect(button(page, '重试')).toHaveCount(0);
  expect(await writes(page)).toEqual(['proxy_config_add_subscription']);
});

test('unknown switch only refreshes', async ({ page }) => {
  await setup(page, 'unknown');
  await open(page, 'profile-detail');
  await button(page, '切换为此配置').click();
  await expect(page.getByText(/已保留原有配置/)).toHaveCount(0);
  await button(page, '刷新核对').click();
  await expect(button(page, '切换为此配置')).toBeDisabled();
  expect(await writes(page)).toEqual(['proxy_config_set_active']);
});

test('renaming a local bootstrap summary does not submit display defaults', async ({ page }) => {
  await openMobileMenusFixture(page, { coldStart: true });
  await page.evaluate(() => {
    const w = window as unknown as Harness;
    const host = w.__TAURI_INTERNALS__;
    const invoke = host.invoke;
    const gate = new Promise<void>(resolve => { w.release = resolve; });
    const stored = { id: 'prof-3', name: '备用本地配置', revision: 5, content: { outbounds: [] },
      preserveRules: false, dnsPreference: 'use-profile' };
    w.writes = [];
    host.invoke = async (cmd, args) => {
      if (cmd === 'proxy_config_get' && args?.id === stored.id) {
        await gate;
        return structuredClone(stored);
      }
      if (cmd !== 'proxy_config_update') return invoke(cmd, args);
      const input = args?.input as Record<string, unknown>;
      w.writes.push(JSON.stringify(input));
      Object.assign(stored, JSON.parse(JSON.stringify(input)), { revision: stored.revision + 1 });
      return [structuredClone(stored), null];
    };
    w.__mobileUiPolishFixture.openPage('profile-detail', { profileId: stored.id });
  });
  await page.getByPlaceholder('请输入配置名称').fill('仅改名称');
  const advanced = page.getByRole('button', { name: /^高级选项/ });
  await advanced.click();
  const dns = button(page, 'DNS 来源');
  await expect(dns).toHaveText('自动');
  await button(page, '保存').click();
  await expect(button(page, '保存中')).toBeDisabled();
  await expect(dns).toBeDisabled();
  expect(await writes(page)).toEqual([]);
  await release(page);
  await expect.poll(() => writes(page)).toHaveLength(1);
  expect(JSON.parse((await writes(page))[0])).toEqual({ id: 'prof-3', expectedRevision: 5, name: '仅改名称' });
  await expect(page.getByText(/已保存配置修改/)).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify((window as unknown as Harness).__mobileToastHarness.getToast()).includes('仅改名称'))).toBe(false);
  async function reopenAndCheck(selected: string) {
    await page.keyboard.press('Escape');
    await expect(page.getByPlaceholder('请输入配置名称')).toHaveCount(0);
    await page.evaluate(() => (window as unknown as Harness).__mobileUiPolishFixture.openPage('profile-detail', { profileId: 'prof-3' }));
    await expect(page.getByPlaceholder('请输入配置名称')).toHaveValue('仅改名称');
    await advanced.click();
    await expect(page.getByRole('switch', { name: '保留配置自带分流规则' })).not.toBeChecked();
    await expect(dns).toHaveText(selected);
    await dns.click();
    await expect(page.getByRole('option', { selected: true })).toHaveText(selected);
  }
  await reopenAndCheck('配置自带');
  for (const [label, dnsPreference, expectedRevision, writeCount] of [
    ['自动', 'auto', 6, 2], ['客户端', 'use-client', 7, 3], ['配置自带', 'use-profile', 8, 4],
  ] as const) {
    await page.getByRole('option', { name: label, exact: true }).click();
    await button(page, '保存').click();
    await expect.poll(() => writes(page)).toHaveLength(writeCount);
    expect(JSON.parse((await writes(page))[writeCount - 1])).toEqual({ id: 'prof-3', expectedRevision, name: '仅改名称', dnsPreference });
    await expect(button(page, '保存')).toBeDisabled();
    await reopenAndCheck(label);
  }
  expect(await writes(page)).toHaveLength(4);
});

test('detail save reads back the normalized name', async ({ page }) => {
  await setup(page, 'ok');
  await open(page, 'profile-detail');
  const name = page.getByPlaceholder('请输入配置名称');
  await name.fill('  回读  ');
  await button(page, '保存').click();
  await expect(name).toHaveValue('回读');
  await expect(page.getByText(/已保存配置修改/)).toBeVisible();
  expect(await page.evaluate(() => JSON.stringify((window as unknown as Harness).__mobileToastHarness.getToast()).includes('回读'))).toBe(false);
  await expect(button(page, '保存')).toBeDisabled();
  expect(await writes(page)).toEqual(['proxy_config_update']);
});

test('revision conflict keeps the draft without automatic resubmission', async ({ page }) => {
  await setup(page, 'conflict');
  await open(page, 'profile-detail');
  const name = page.getByPlaceholder('请输入配置名称');
  await name.fill('新名称');
  await button(page, '保存').click();
  await expect(page.getByRole('alert')).toHaveCount(1);
  await expect(name).toHaveValue('新名称');
  await expect(page.locator('[data-slot=mobile-status-toast]')).toHaveCount(0);
  expect(await writes(page)).toEqual(['proxy_config_update']);
});

for (const scenario of ['update', 'unknown'] as const) {
  test('manual subscription sync after ' + scenario, async ({ page }) => {
    await setup(page, scenario);
    await open(page, 'profile-detail');
    await button(page, '立即更新').click();
    if (scenario === 'update') {
      await button(page, '重试').click();
      await expect(page.getByText('订阅更新成功')).toBeVisible();
      expect(await writes(page)).toEqual(['proxy_config_sync_subscription', 'proxy_config_sync_subscription']);
    } else {
      await button(page, '刷新核对').click();
      await expect(button(page, '立即更新')).toBeDisabled();
      expect(await writes(page)).toEqual(['proxy_config_sync_subscription']);
    }
  });
}

test('a delayed sheet success closes only the original sheet', async ({ page }) => {
  await setup(page, 'delayed');
  await submit(page, true);
  await expect.poll(() => writes(page)).toHaveLength(1);
  await page.keyboard.press('Escape');
  await expect(page.locator('[data-profile-add-sheet]')).toBeVisible();
  await release(page);
  await expect(page.locator('[data-profile-add-sheet]')).toHaveCount(0);
  await expect(page.getByText('配置添加成功')).toBeVisible();
  expect((await writes(page)).filter(cmd => cmd === 'proxy_config_add_subscription')).toHaveLength(1);
});
