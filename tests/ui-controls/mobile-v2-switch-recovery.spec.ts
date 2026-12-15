import { expect, test, type Page } from '@playwright/test';
import { openMobileMenusFixture } from './mobile-v2-menus-fixture';

type Harness = {
  __TAURI_INTERNALS__: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };
  __mobileUiPolishFixture: { openPage(page: string, params?: object): void; openSheet(sheet: object): void };
  operations: { cmd: string; id: unknown; guard: unknown }[];
  revise(): void;
  release(): void;
  reads: number;
};
const button = (page: Page, name: string) => page.getByRole('button', { name, exact: true });
const writes = (page: Page) => page.evaluate(() => (window as unknown as Harness).operations);
const openSheet = (page: Page) => page.evaluate(() =>
  (window as unknown as Harness).__mobileUiPolishFixture.openSheet({ kind: 'profile-switch' }));
const openDetail = (page: Page) => page.evaluate(() =>
  (window as unknown as Harness).__mobileUiPolishFixture.openPage('profile-detail', { profileId: 'detail' }));
const select = (page: Page) => button(page, '切换为此配置').click();
const expected = { expectedActiveId: 'prof-1', expectedRevision: 2, expectedSelectionGeneration: 7 };
const sync = { cmd: 'proxy_config_sync_subscription', id: 'detail', guard: { ...expected, recoverEmpty: true } };
const choose = { cmd: 'proxy_config_set_active', id: 'detail', guard: expected };

async function setup(page: Page, mode: string) {
  const logs: string[] = [];
  page.on('console', event => logs.push(event.text()));
  page.on('pageerror', event => logs.push(event.message));
  await openMobileMenusFixture(page, { detailSubscriptionId: 'detail' });
  await page.evaluate(async mode => {
    const w = window as unknown as Harness;
    const host = w.__TAURI_INTERNALS__;
    const invoke = host.invoke;
    const original = await invoke('proxy_config_get', { id: 'detail' }) as { subscription: object };
    const sentinel = '敏感哨兵 connect MIXED_SENTINEL';
    let active: string | null = mode === 'no-active' ? null : 'prof-1';
    let revision = 2;
    let reason: string | null = mode === 'rules' ? 'subscription_rules' : mode === 'unknown-reason' ? sentinel :
      mode === 'main' ? 'subscription_http' : 'provider_download';
    let empty = ['main', 'provider', 'rules', 'unknown-reason', 'retry', '304', 'stale', 'sealed', 'waiting', 'no-active'].includes(mode);
    const row = () => ({ ...original, revision, content: empty ? null : { outbounds: [] },
      managedSource: mode === 'sealed' ? { sealed: true } : null,
      subscription: { ...original.subscription, lastError: reason && mode !== 'waiting' ? sentinel : null,
        lastErrorReason: reason, pendingApply: mode === 'pending-row' ? {} : null } });
    w.operations = [];
    const operationIds = new Set<string>();
    w.reads = 0;
    w.revise = () => { revision++; };
    const gate = new Promise<void>(resolve => { w.release = resolve; });
    host.invoke = async (cmd, args) => {
      if (cmd === 'gui_mobile_platform_snapshot' && ['online', 'wrong-instance', 'restart'].includes(mode)) {
        return { ...await invoke(cmd, args) as object, kernelState: 'ready', profileId: active,
          coreInstanceId: mode === 'wrong-instance' || (mode === 'restart' && w.reads >= 2) ? 'other' : 'synthetic', configRevision: '71' };
      }
      if (cmd === 'app_config_get') return { ...await invoke(cmd, args) as object, activeProxyConfigId: active,
        selectionGeneration: active === 'detail' ? 8 : 7,
        pendingProxyConfigActivation: mode === 'pending' ? {} : null };
      if (cmd === 'proxy_config_get' && args?.id === 'prof-1' && mode === 'active-pending') {
        return { ...await invoke(cmd, args) as object, subscription: { pendingApply: { candidateRevision: 2 } } };
      }
      if (cmd === 'proxy_config_get' && args?.id === 'detail') {
        w.reads++;
        if (mode === 'slow-read') await gate;
        if (mode === 'lost-read' && w.operations.length) throw new Error(sentinel);
        return row();
      }
      if (cmd === 'proxy_config_list') return (await invoke(cmd, args) as { id: string }[])
        .map(item => item.id === 'detail' ? row() : item);
      if (!/^(proxy_config_(set_active|sync_subscription|add_subscription|create|update|remove|import)|gui_(connect|disconnect)|mobile_bootstrap_snapshot)$/.test(cmd)) return invoke(cmd, args);
      w.operations.push({ cmd, id: args?.id, guard: args?.guard });
      if (cmd === 'proxy_config_set_active' || cmd === 'proxy_config_sync_subscription') {
        const id = args?.operationId;
        if (typeof id !== 'string' || !/^[0-9a-f]{32}$/.test(id) || operationIds.has(id) || args?.requestId === id) {
          throw { code: 'invalid_argument' };
        }
        operationIds.add(id);
      }
      if (mode === 'private-error') throw { code: 'conflict', message: sentinel, details: { message: sentinel } };
      if (cmd === 'proxy_config_sync_subscription') {
        if (mode.startsWith('rollback')) {
          revision += mode === 'rollback-short' ? 1 : 2;
          reason = mode === 'rollback-lost' ? null : 'refresh_rollback';
          return { config: row(), contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: {
            trigger: 'subscription-updated', profileId: 'detail', status: 'failed', message: sentinel,
          } };
        }
        if (mode === '304') return { config: row(), contentUpdated: false };
        revision++;
        if (mode === 'retry' && revision === 3) {
          reason = 'subscription_download';
          throw { code: 'download', message: sentinel, details: { reason, originalDetails: sentinel } };
        }
        empty = false;
        reason = null;
        return { config: row(), contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: null };
      }
      if (cmd === 'proxy_config_add_subscription') throw { code: 'conflict', details: { reason: 'subscription_duplicate' } };
      if (cmd !== 'proxy_config_set_active') return;
      if (mode === 'delayed') await gate;
      if (mode === 'preflight') throw { code: 'invalid_argument', message: sentinel, details: { reason: 'switch_preflight' } };
      if (mode === 'lost') throw new Error(sentinel);
      if (mode === 'missing') return null;
      const receipt = { trigger: 'switch-config', profileId: args?.id, message: sentinel };
      if (['unknown', 'failed', 'in-progress'].includes(mode)) return { ...receipt, status: mode };
      if (mode !== 'mismatch') active = String(args?.id);
      if (['online', 'wrong-instance', 'restart', 'bad-scope'].includes(mode)) return { ...receipt, status: 'succeeded',
        coreInstanceId: 'synthetic', configRevision: mode === 'bad-scope' ? '99' : String(revision) };
      return { ...receipt, status: 'not-submitted' };
    };
  }, mode);
  return async () => {
    const leaked = await page.evaluate(() => /敏感哨兵|MIXED_SENTINEL/.test(document.body.innerText + JSON.stringify(history.state)));
    expect(leaked || logs.some(line => /敏感哨兵|MIXED_SENTINEL/.test(line))).toBe(false);
  };
}

for (const via of ['sheet', 'nodes', 'detail']) {
  test('explicit recovery only, then separate selection via ' + via, async ({ page }) => {
    const clean = await setup(page, via === 'detail' ? 'main' : 'provider');
    if (via === 'sheet') {
      await openSheet(page);
      await page.getByRole('button', { name: /^测试/ }).click();
    } else if (via === 'nodes') {
      await page.locator('[data-home-profile-jump]').click();
      await button(page, '切换并展开配置：测试').click();
    } else {
      await openDetail(page);
      await select(page);
    }
    await expect(button(page, '重新同步')).toBeVisible();
    await button(page, '详情').click();
    await expect(page.getByRole('dialog')).toContainText(via === 'detail' ? '主订阅下载失败' : '提供者下载失败');
    await clean();
    expect(await writes(page)).toEqual([]);
    await button(page, '重新同步').evaluate(el => { (el as HTMLElement).click(); (el as HTMLElement).click(); });
    await expect(page.getByText('已同步，请手动切换')).toBeVisible();
    expect(await writes(page)).toEqual([sync]);
    await openSheet(page);
    await page.getByRole('button', { name: /^测试/ }).click();
    await expect(page.getByText('已选择，将在内核启动时应用')).toBeVisible();
    expect(await writes(page)).toEqual([sync, { ...choose, guard: { ...expected, expectedRevision: 3 } }]);
  });
}

test('a hydrated list does not suppress fresh detail on a new route', async ({ page }) => {
  await openMobileMenusFixture(page, { sheet: { kind: 'profile-switch' } });
  await expect(page.getByRole('dialog').getByRole('button', { name: /^日常订阅/, pressed: true })).toBeVisible();
  await page.keyboard.press('Escape');
  await page.evaluate(() => {
    const w = window as unknown as Harness;
    const invoke = w.__TAURI_INTERNALS__.invoke;
    w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
      const result = await invoke(cmd, args);
      if (cmd !== 'proxy_config_list') return result;
      return (result as { id: string }[]).map(row => row.id !== 'prof-1' ? row : {
        ...row, revision: 3, subscription: { enabled: false, nodeCount: 17, lastErrorReason: 'unknown' },
      });
    };
    w.__mobileUiPolishFixture.openPage('profile-detail', { profileId: 'prof-1' });
  });
  await expect(page.getByText('远程订阅', { exact: true })).toBeVisible();
  await expect(button(page, '立即更新')).toBeDisabled();
});

test('rapid detail changes discard a late list and keep the current draft', async ({ page }) => {
  await openMobileMenusFixture(page);
  await page.evaluate(() => {
    const w = window as unknown as Harness;
    const invoke = w.__TAURI_INTERNALS__.invoke;
    const gate = new Promise<void>(resolve => { w.release = resolve; });
    w.reads = 0;
    w.__TAURI_INTERNALS__.invoke = async (cmd, args) => {
      if (cmd !== 'proxy_config_list') return invoke(cmd, args);
      const order = ++w.reads;
      const rows = await invoke(cmd, args) as { id: string }[];
      if (order === 1) await gate;
      return rows.map(row => row.id !== 'prof-3' ? row : { ...row,
        revision: 3, name: order === 1 ? '过期名称' : '最新名称',
        subscription: { enabled: true, nodeCount: order === 1 ? 11 : 17 },
      });
    };
    w.__mobileUiPolishFixture.openPage('profile-detail', { profileId: 'prof-1' });
  });
  await expect.poll(() => page.evaluate(() => (window as unknown as Harness).reads)).toBe(1);
  await page.evaluate(() => (window as unknown as Harness).__mobileUiPolishFixture.openPage('profile-detail', { profileId: 'prof-3' }));
  const name = page.getByPlaceholder('请输入配置名称');
  await expect(name).toHaveValue('最新名称');
  await name.fill('当前草稿');
  await page.evaluate(async () => {
    (window as unknown as Harness).release();
    await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
  });
  await expect(name).toHaveValue('当前草稿');
  await expect(page.getByText('17 个节点', { exact: true })).toBeVisible();
  await expect(page.getByText('11 个节点', { exact: true })).toHaveCount(0);
});

for (const mode of ['pending', 'active-pending']) {
  test('power checks pending even when there is already an active row: ' + mode, async ({ page }) => {
    await setup(page, mode);
    await button(page, '开启代理连接').click();
    await expect(page.getByText('请先核对当前配置和运行状态')).toBeVisible();
    expect(await writes(page)).toEqual([]);
  });
}

test('unknown selection also disables removal of the active profile', async ({ page }) => {
  await setup(page, 'lost');
  await openDetail(page);
  await select(page);
  await button(page, '刷新核对').click();
  await page.evaluate(() => (window as unknown as Harness).__mobileUiPolishFixture.openPage('profile-detail', { profileId: 'prof-1' }));
  await expect(button(page, '删除配置')).toBeDisabled();
  expect(await writes(page)).toEqual([choose]);
});

test('mobile save errors never render host text', async ({ page }) => {
  const clean = await setup(page, 'private-error');
  await openDetail(page);
  await page.getByPlaceholder('请输入配置名称').fill('修改');
  await button(page, '保存').click();
  await expect(page.getByRole('alert')).toBeVisible();
  await clean();
});

for (const mode of ['unknown', 'in-progress', 'lost', 'missing', 'lost-read', 'mismatch', 'bad-scope', 'wrong-instance', 'restart']) {
  test('unconfirmed selection locks other IDs: ' + mode, async ({ page }) => {
    const clean = await setup(page, mode);
    await openDetail(page);
    await select(page);
    await button(page, '刷新核对').click();
    await expect(button(page, '立即更新')).toBeDisabled();
    await openSheet(page);
    await page.getByRole('button', { name: /^备用本地配置/ }).click();
    await expect(button(page, '刷新核对')).toBeVisible();
    expect(await writes(page)).toEqual([choose]);
    await clean();
  });
}

for (const mode of ['rules', 'unknown-reason', 'preflight', 'failed']) {
  test('fixed safe diagnostics without blind retry: ' + mode, async ({ page }) => {
    const clean = await setup(page, mode);
    await openDetail(page);
    await select(page);
    await button(page, '详情').click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText(mode === 'rules' ? '规则解析失败' : mode === 'unknown-reason' ? '具体原因不可确认' :
      mode === 'preflight' ? '预检失败' : '内核应用失败');
    await expect(dialog.getByRole('button')).toHaveCount(2);
    await expect(dialog).not.toContainText('无法访问远端');
    await clean();
    await button(page, '详情').click();
    await clean();
    expect(await writes(page)).toEqual(['failed', 'preflight'].includes(mode) ? [choose] : []);
  });
}

for (const mode of ['waiting', 'pending', 'pending-row', 'stale', '304']) {
  test('review only: ' + mode, async ({ page }) => {
    await setup(page, mode);
    await openDetail(page);
    if (mode === 'pending-row') {
      await expect(button(page, '切换为此配置')).toBeDisabled();
      await openSheet(page);
      await page.getByRole('button', { name: /^测试/ }).click();
    } else await select(page);
    if (mode === 'stale' || mode === '304') {
      if (mode === 'stale') await page.evaluate(() => (window as unknown as Harness).revise());
      await button(page, '重新同步').click();
    }
    await button(page, '刷新核对').click();
    expect(await writes(page)).toEqual(mode === '304' ? [sync] : []);
  });
}

for (const mode of ['online', 'sealed']) {
  test('host selects populated or protected row: ' + mode, async ({ page }) => {
    await setup(page, mode);
    await openDetail(page);
    await select(page);
    await expect(page.getByText(mode === 'online' ? '已切换配置' : '已选择，将在内核启动时应用', { exact: true })).toBeVisible();
    expect(await writes(page)).toEqual([choose]);
  });
}

test('failed recovery binds a fresh revision', async ({ page }) => {
  await setup(page, 'retry');
  await openDetail(page);
  await select(page);
  await button(page, '重新同步').click();
  await expect(page.getByRole('dialog')).toContainText('尚无可切换');
  await button(page, '重新同步').click();
  await expect(page.getByText('已同步，请手动切换')).toBeVisible();
  expect(await writes(page)).toEqual([sync, { ...sync, guard: { ...sync.guard, expectedRevision: 3 } }]);
});

for (const mode of ['rollback', 'rollback-lost', 'rollback-short']) {
  test('active refresh requires confirmed rollback: ' + mode, async ({ page }) => {
    const clean = await setup(page, mode);
    await openDetail(page);
    await select(page);
    await expect(page.getByText('已选择，将在内核启动时应用')).toBeVisible();
    await button(page, '立即更新').click();
    if (mode === 'rollback') await expect(page.getByRole('dialog')).toContainText('已恢复原内容');
    else {
      await expect(button(page, '刷新核对')).toBeVisible();
      await expect(page.getByRole('dialog')).not.toContainText('已恢复');
    }
    await clean();
    expect(await writes(page)).toEqual([choose, { ...sync, guard: { ...expected, expectedActiveId: 'detail', expectedSelectionGeneration: 8 } }]);
  });
}

test('a read during an active refresh rejects the reservation but not its later rollback', async ({ page }) => {
  await setup(page, 'rollback');
  await openDetail(page);
  await select(page);
  await expect(page.getByText('已选择，将在内核启动时应用')).toBeVisible();
  await page.evaluate(async () => {
    const host = (window as unknown as Harness).__TAURI_INTERNALS__;
    const invoke = host.invoke;
    const url = performance.getEntriesByType('resource').find(r => r.name.includes('/mobile-v2/state.svelte.ts'))!.name;
    const { mobileApp } = await import(url);
    host.invoke = async (cmd, args) => {
      if (cmd === 'proxy_config_sync_subscription') {
        host.invoke = async (op, input) => {
          const value = await invoke(op, input) as { subscription?: object };
          return op === 'proxy_config_get' ? { ...value, revision: 3, subscription: {
            ...value.subscription, pendingApply: { candidateRevision: 4, startedAtUnixMs: 1 },
          } } : value;
        };
        document.body.dataset.admission = String(await mobileApp.ensureActiveProfile());
        host.invoke = invoke;
      }
      return invoke(cmd, args);
    };
  });
  await button(page, '立即更新').click();
  await expect(page.locator('body')).toHaveAttribute('data-admission', 'false');
  await expect(page.getByRole('dialog')).toContainText('已恢复原内容');
  expect(await writes(page)).toHaveLength(2);
});

for (const late of [false, true]) {
  test('in-flight pending cannot poison a confirmed switch, late=' + late, async ({ page }) => {
    await setup(page, 'delayed');
    await openDetail(page);
    await select(page);
    await expect.poll(() => writes(page)).toEqual([choose]);
    await page.evaluate(async late => {
      const w = window as unknown as Harness & { finish(): Promise<void> };
      const url = performance.getEntriesByType('resource').find(r => r.name.includes('/mobile-v2/state.svelte.ts'))!.name;
      const { mobileApp } = await import(url);
      const host = w.__TAURI_INTERNALS__;
      const invoke = host.invoke;
      let release!: () => void;
      const gate = new Promise<void>(resolve => { release = resolve; });
      host.invoke = async (cmd, args) => {
        if (cmd !== 'app_config_get') return invoke(cmd, args);
        host.invoke = invoke;
        const snapshot = await invoke(cmd, args) as object;
        if (late) await gate;
        return { ...snapshot, pendingProxyConfigActivation: { targetId: 'detail', targetRevision: 2, startedAtUnixMs: 1 } };
      };
      const read = mobileApp.refreshAll();
      w.finish = async () => { release(); await read; };
      if (!late) await read;
      w.release();
    }, late);
    await expect(page.getByText('已选择，将在内核启动时应用')).toBeVisible();
    await page.evaluate(() => (window as unknown as { finish(): Promise<void> }).finish());
    await button(page, '立即更新').click();
    await expect.poll(() => writes(page)).toHaveLength(2);
  });
}

for (const mode of ['slow-read', 'delayed']) {
  test('late response leaves new sheet alone: ' + mode, async ({ page }) => {
    await setup(page, mode);
    await openDetail(page);
    await select(page);
    await expect.poll(() => page.evaluate(() => (window as unknown as Harness).reads)).toBeGreaterThan(0);
    if (mode === 'delayed') await expect.poll(() => writes(page)).toEqual([choose]);
    await openSheet(page);
    await page.evaluate(() => (window as unknown as Harness).release());
    await expect(page.getByRole('button', { name: /^测试/ })).toBeEnabled();
    await expect(page.getByRole('button', { name: /^测试/ })).toHaveAttribute('aria-pressed', String(mode === 'delayed'));
    await expect(page.getByText('已选择，将在内核启动时应用')).toHaveCount(0);
    expect(await writes(page)).toEqual(mode === 'delayed' ? [choose] : []);
  });
}

test('restored recovery sheet cannot authorize a write', async ({ page }) => {
  await setup(page, 'main');
  await openDetail(page);
  await select(page);
  await expect(button(page, '重新同步')).toBeVisible();
  await page.evaluate(() => history.back());
  await expect(button(page, '切换为此配置')).toBeVisible();
  await page.evaluate(() => history.forward());
  await expect(page.getByText('订阅尚不可用')).toBeVisible();
  await expect(button(page, '重新同步')).toHaveCount(0);
  expect(await writes(page)).toEqual([]);
});

test('changed selection needs review; recovery with explicit null never activates', async ({ page }) => {
  await setup(page, 'no-active');
  await openDetail(page);
  await select(page);
  await button(page, '刷新核对').click();
  await expect(page.getByText('上次同步：提供者下载失败。')).toBeVisible();
  expect(await writes(page)).toEqual([]);
  await select(page);
  await button(page, '重新同步').click();
  await expect(page.getByText('已同步，请手动切换')).toBeVisible();
  expect(await writes(page)).toEqual([{ ...sync, guard: { ...sync.guard, expectedActiveId: null } }]);
  await expect(button(page, '切换为此配置')).toBeEnabled();
});

test('duplicate conflict never adopts an existing item', async ({ page }) => {
  await setup(page, 'duplicate');
  await page.evaluate(() => (window as unknown as Harness).__mobileUiPolishFixture.openPage('import-link'));
  await page.getByPlaceholder(/^https:/).first().fill('https://example.test/sub');
  await button(page, '导入订阅').click();
  await expect(page.getByText('订阅已存在')).toBeVisible();
  await expect(button(page, '重试')).toHaveCount(0);
  expect((await writes(page)).map(row => row.cmd)).toEqual(['proxy_config_add_subscription']);
});
