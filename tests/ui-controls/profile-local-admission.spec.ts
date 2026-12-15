import { expect, test, type Page } from '@playwright/test';
import { openMobileMenusFixture } from './mobile-v2-menus-fixture';

type Fixture = {
  __TAURI_INTERNALS__?: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };
  __mobileUiPolishFixture: { openPage(page: string, params: object): void; openSheet(sheet: object): void };
  choose: typeof import('../../src/lib/services/config').setActiveProxyConfig;
  checkAdmission(): Promise<unknown>;
};

async function loseInactiveRefresh(page: Page, platform: 'mobile' | 'desktop') {
  await page.evaluate(async platform => {
    const w = window as unknown as Fixture;
    const loaded = (suffix: string) => {
      const entry = performance.getEntriesByType('resource').find(e => new URL(e.name).pathname.endsWith(suffix));
      if (!entry) throw new Error('Missing service: ' + suffix);
      return import(entry.name);
    };
    const service: typeof import('../../src/lib/services/config') = await loaded('/services/config.ts');
    const signals: typeof import('../../src/lib/services/subscription-outcome.svelte') =
      await loaded('/services/subscription-outcome.svelte.ts');
    const mobile: typeof import('../../src/lib/features/mobile-v2/state.svelte') | null =
      platform === 'mobile' ? await loaded('/mobile-v2/state.svelte.ts') : null;
    const host: NonNullable<Fixture['__TAURI_INTERNALS__']> = w.__TAURI_INTERNALS__ ??= { invoke: async () => undefined };
    const invoke = host.invoke;
    const writes: string[] = [];
    let release!: () => void;
    const gate = new Promise<void>(resolve => { release = resolve; });
    let hold = true;
    let original: unknown;
    host.invoke = async (cmd, args) => {
      if (cmd === 'proxy_config_operation_status') {
        if (!original || args?.operationId !== original) throw new Error();
        return { operationId: original, kind: 'refresh', status: 'published' };
      }
      if (cmd === 'proxy_config_list' && hold) {
        hold = false;
        await gate;
        return [];
      }
      if (cmd === 'proxy_config_set_active' || cmd === 'proxy_config_sync_subscription') {
        writes.push(cmd);
        if (args?.id === 'independent') return {
          config: { id: 'independent', revision: 3, content: {}, subscription: {} },
          applyOutcome: null, ruleSetsUpdated: 0, contentUpdated: true,
        };
        if (args?.id === 'pending') original = args.operationId;
        throw new Error();
      }
      return invoke(cmd, args);
    };
    const late = service.listProxyConfigs();
    await service.syncSubscriptionConfig('pending').catch(error => signals.recordSubscriptionError('pending', error));
    let conflict = false;
    w.choose = id => service.setActiveProxyConfig(id).catch(error => {
      conflict = service.isBlockedByUnconfirmedRow(error) && !service.isBlockedByUnconfirmedRow({ ...error });
      throw error;
    });
    w.checkAdmission = async () => {
      release();
      await late;
      const result = await service.syncSubscriptionConfig('independent');
      if (!mobile && !conflict) throw new Error('Expected local selection conflict');
      return {
        original: await service.inspectProfileOperation('pending'), runtimeLocked: mobile?.mobileApp.runtimeWriteLocked ?? false,
        targetLocked: signals.subscriptionUnconfirmed(mobile ? 'detail' : 'work'),
        writes, revision: result.config.revision, row: signals.subscriptionUnconfirmed('pending'),
        independent: signals.subscriptionUnconfirmed('independent'), globalBlocked: service.profileWriteUnconfirmed(null),
        selection: signals.selectionUnconfirmed(), receipt: await signals.inspectSelectionFailure(),
      };
    };
  }, platform);
}

async function checkAdmission(page: Page) {
  expect(await page.evaluate(() => (window as unknown as Fixture).checkAdmission())).toEqual({
    original: 'published', runtimeLocked: false, targetLocked: false,
    writes: ['proxy_config_sync_subscription', 'proxy_config_sync_subscription'], revision: 3,
    row: true, independent: false, globalBlocked: true, selection: false, receipt: null,
  });
}

for (const fault of ['app_config_get', 'proxy_config_list', 'blocked-row', 'proxy_config_remove']) {
  test('local admission: removal confirmation ' + fault, async ({ page }) => {
    await openMobileMenusFixture(page);
    if (fault === 'blocked-row') await loseInactiveRefresh(page, 'mobile');
    const result = await page.evaluate(async fault => {
      const entry = performance.getEntriesByType('resource').find(e => new URL(e.name).pathname.endsWith('/mobile-v2/state.svelte.ts'))!;
      const { mobileApp }: typeof import('../../src/lib/features/mobile-v2/state.svelte') = await import(entry.name);
      const gateway = mobileApp.createProfileRemovalGateway();
      const { targetId, guard } = await gateway.preview('prof-1');
      const host = (window as unknown as Fixture).__TAURI_INTERNALS__!;
      const invoke = host.invoke;
      let writes = 0, failures = 0;
      host.invoke = async (cmd, args) => {
        if (cmd === 'proxy_config_remove' || cmd === 'proxy_config_set_active') writes++;
        if (cmd === fault) {
          failures++;
          throw { code: 'config_apply_uncertain' };
        }
        return invoke(cmd, args);
      };
      const code = await gateway.commit({ targetId, guard, action: { kind: 'replace', replacementId: 'prof-2' } })
        .then(() => 'confirmed', error => error.code);
      host.invoke = invoke;
      const { pending } = await gateway.preview(targetId);
      return { code, writes, failures, pending, locked: mobileApp.runtimeWriteLocked };
    }, fault);
    const sent = fault === 'proxy_config_remove';
    expect(result).toEqual({ code: sent ? 'config_apply_uncertain' : 'conflict', writes: Number(sent),
      failures: fault === 'blocked-row' ? 0 : 1, pending: sent, locked: sent });
    if (fault === 'blocked-row') await checkAdmission(page);
  });
}

for (const via of ['sheet', 'nodes', 'detail']) {
  test('local admission: mobile ' + via, async ({ page }) => {
    await openMobileMenusFixture(page, { detailSubscriptionId: 'detail' });
    await loseInactiveRefresh(page, 'mobile');
    if (via === 'sheet') {
      await page.evaluate(() => (window as unknown as Fixture).__mobileUiPolishFixture.openSheet({ kind: 'profile-switch' }));
      await page.getByRole('button', { name: /^测试/ }).click();
    } else if (via === 'nodes') {
      await page.locator('[data-home-profile-jump]').click();
      await page.getByRole('button', { name: '切换并展开配置：测试' }).click();
    } else {
      await page.evaluate(() => (window as unknown as Fixture).__mobileUiPolishFixture.openPage('profile-detail', { profileId: 'detail' }));
      await page.getByRole('button', { name: '切换为此配置' }).click();
    }
    await expect(page.getByRole('dialog')).toContainText('请核对配置');
    await page.getByRole('button', { name: '刷新核对' }).click();
    await checkAdmission(page);
  });
}

for (const via of ['list', 'lite', 'pro']) {
  test('local admission: desktop ' + via, async ({ page }) => {
    await page.addInitScript(() => performance.setResourceTimingBufferSize(2000));
    // Keep catalog reads, but route selection through the same real service as mobile.
    await page.route(url => url.pathname === '/config.ts' && !url.searchParams.has('catalog'), route =>
      route.fulfill({ contentType: 'text/javascript', body:
        "export * from '/config.ts?catalog'; export const setActiveProxyConfig = id => window.choose(id);" }));
    await page.goto('/?panel=mode-overview&mode=unsynced-source');
    const source = page.getByRole('button', { name: '切换配置来源' });
    await expect(source).toContainText('日常网络配置');
    await loseInactiveRefresh(page, 'desktop');
    const manage = page.locator('.lite-source-entry').getByRole('button', { name: '管理', exact: true });
    const activate = page.getByRole('article', { name: '配置 工作配置' }).getByRole('button', { name: '启用配置' });
    if (via === 'list') {
      await manage.click();
      await activate.click();
      await expect(page.getByRole('alert')).toContainText('请重新核对');
      await page.getByRole('button', { name: '刷新配置列表' }).click();
    } else {
      if (via === 'pro') await page.getByRole('button', { name: '专业视图' }).click();
      const current = via === 'lite' ? source : page.getByRole('button', { name: '当前配置', exact: true });
      await current.click();
      await page.getByRole('option', { name: '工作配置', exact: true }).click();
      await expect(current).toContainText('日常网络配置');
      if (via === 'pro') await page.getByRole('button', { name: '简约视图' }).click();
      await manage.click();
    }
    await expect(activate).toBeEnabled();
    await checkAdmission(page);
  });
}
