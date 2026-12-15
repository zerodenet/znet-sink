import { expect, test, type Page } from '@playwright/test';
import { openMobileMenusFixture } from './mobile-v2-menus-fixture';

const rulesCard = (page: Page) => page.locator('button', { hasText: '条规则' });

test('cold-start home shows unloaded rule placeholder until the existing lazy loader hydrates', async ({ page }) => {
  await openMobileMenusFixture(page, {
    coldStart: true,
    ruleSets: [{ id: 'rs-direct', name: '直连规则', commonBinding: { action: 'direct' } }],
  });
  await expect(rulesCard(page)).toContainText('—');
  await expect(rulesCard(page)).not.toContainText('0');

  await page.evaluate(() => {
    const w = window as unknown as {
      __TAURI_INTERNALS__: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };
      __releaseRules: () => void;
      __rulesReads: number;
    };
    const host = w.__TAURI_INTERNALS__;
    const invoke = host.invoke;
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    w.__releaseRules = release;
    w.__rulesReads = 0;
    host.invoke = async (cmd, args) => {
      if (cmd === 'proxy_config_get' && args?.id === 'prof-1') {
        w.__rulesReads++;
        await gate;
      }
      return invoke(cmd, args);
    };
  });

  await rulesCard(page).click();
  await page.getByRole('button', { name: /路由规则/ }).click();
  await expect(page.getByText('正在读取当前配置中的规则…')).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as { __rulesReads: number }).__rulesReads)).toBe(1);
  await page.evaluate(() => (window as unknown as { __releaseRules: () => void }).__releaseRules());
  await expect(page.getByRole('button', { name: /路由规则/ })).toContainText('(1)');
  await page.evaluate(() => window.dispatchEvent(new Event('mobile:back', { cancelable: true })));
  await expect(rulesCard(page)).toContainText('1');
  await expect(rulesCard(page)).toContainText('自动 0 · 直连 1');
});

test('legitimate empty rules display zero only after hydration', async ({ page }) => {
  await openMobileMenusFixture(page, { coldStart: true });
  await expect(rulesCard(page)).toContainText('—');
  await expect(rulesCard(page)).not.toContainText('0');

  await rulesCard(page).click();
  await page.getByRole('button', { name: /路由规则/ }).click();
  await expect(page.getByText('当前配置未包含显式路由规则')).toBeVisible();
  await page.evaluate(() => window.dispatchEvent(new Event('mobile:back', { cancelable: true })));
  await expect(rulesCard(page)).toContainText('0');
  await expect(rulesCard(page)).toContainText('自动 0 · 直连 0');
});

type HarnessWindow = Window & {
  __TAURI_INTERNALS__: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };
  __releaseOldRuntime?: () => void;
  __oldRefresh?: Promise<void>;
};

test('profile switch drops old runtime groups and late old responses cannot replace new selection', async ({ page }) => {
  await openMobileMenusFixture(page);
  await page.evaluate(async () => {
    const w = window as unknown as HarnessWindow;
    const url = performance.getEntriesByType('resource').find(r => r.name.includes('/mobile-v2/state.svelte.ts'))!.name;
    const { mobileApp } = await import(url);
    const host = w.__TAURI_INTERNALS__;
    const invoke = host.invoke;
    const scopeA = { profileId: 'prof-1', configRevision: '11', coreInstanceId: 1 };
    const scopeB = { profileId: 'prof-3', configRevision: '22', coreInstanceId: 1 };
    const group = (name: string, members: string[], scope: object | undefined, selected = members[0]) => ({
      name, kind: 'select', selected, scope, outbounds: members.map(tag => ({ tag, type: 'ss' })),
    });
    const nodesA = [{ tag: 'A1', protocol: 'ss' }, { tag: 'A2', protocol: 'ss' }];
    const nodesB = [{ tag: 'B1', protocol: 'ss' }, { tag: 'B2', protocol: 'ss' }, { tag: 'B3', protocol: 'ss' }];
    let active = 'prof-1';
    let phase = 'first';
    let releaseOld: (() => void) | null = null;
    const oldGate = new Promise<void>((resolve) => { releaseOld = resolve; });
    w.__releaseOldRuntime = () => releaseOld?.();
    host.invoke = async (cmd, args) => {
      switch (cmd) {
        case 'app_config_get':
          return { ...(await invoke(cmd, args) as object), activeProxyConfigId: active };
        case 'proxy_config_get':
          return { ...(await invoke(cmd, args) as object), id: active };
        case 'gui_probe_history':
          return { scope: active === 'prof-1' ? scopeA : scopeB, observations: [] };
        case 'gui_client_core_snapshot':
          return { revision: 1, scopeGeneration: active === 'prof-1' ? 1 : 2,
            scope: active === 'prof-1' ? scopeA : scopeB, sourceStatus: 'ready', activeProbeJobs: [] };
        case 'gui_proxy_nodes':
          return active === 'prof-1' ? nodesA : nodesB;
        case 'gui_config_policy_groups':
          return active === 'prof-1'
            ? [group('Pool', ['A1', 'A2'], undefined, 'A1')]
            : [group('Pool', ['B1', 'B2', 'B3'], undefined, 'B1'), group('Extra', ['B3'], undefined, 'B3')];
        case 'gui_policy_groups':
          if (phase === 'first') return [group('Pool', ['A1', 'A2'], scopeA, 'A2')];
          if (phase === 'fail') throw new Error('fixture');
          if (phase === 'late-old') {
            await oldGate;
            return [group('Pool', ['A1', 'A2'], scopeA, 'A1')];
          }
          return [group('Pool', ['B1', 'B2', 'B3'], scopeB, 'B2'), group('Extra', ['B3'], scopeB, 'B3')];
        default:
          return invoke(cmd, args);
      }
    };

    await mobileApp.refreshAll();
    if (mobileApp.activeProfile?.id !== 'prof-1' || mobileApp.groups[0]?.selected !== 'A2') {
      throw new Error('initial projection');
    }

    active = 'prof-3';
    phase = 'fail';
    await mobileApp.refreshAll();
    if (mobileApp.activeProfile?.id !== 'prof-3') throw new Error('switch projection');
    const tagsAfterSwitch = mobileApp.nodes.map((node: { tag: string }) => node.tag).sort();
    if (JSON.stringify(tagsAfterSwitch) !== JSON.stringify(['B1', 'B2', 'B3'])) {
      throw new Error('stale members mixed into new config: ' + JSON.stringify(tagsAfterSwitch));
    }
    if (JSON.stringify(mobileApp.groups.map((g: { name: string }) => g.name)) !== JSON.stringify(['Pool', 'Extra'])) {
      throw new Error('stale runtime group kept');
    }

    active = 'prof-1';
    phase = 'late-old';
    const oldRefresh = mobileApp.refreshAll();
    await new Promise(resolve => setTimeout(resolve, 0));
    active = 'prof-3';
    phase = 'ok';
    await mobileApp.refreshAll();
    w.__releaseOldRuntime?.();
    await oldRefresh;
    const tagsAfterLate = mobileApp.nodes.map((node: { tag: string }) => node.tag).sort();
    if (JSON.stringify(tagsAfterLate) !== JSON.stringify(['B1', 'B2', 'B3'])) {
      throw new Error('late old response polluted nodes: ' + JSON.stringify(tagsAfterLate));
    }
    const pool = mobileApp.groups.find((g: { name: string }) => g.name === 'Pool');
    if (!pool || pool.selected !== 'B2' || !pool.members.includes('B3') || pool.members.includes('A1')) {
      throw new Error('late old response polluted selection');
    }
  });
  await expect(rulesCard(page)).toContainText('0');
});

test('late rules read from the previous profile cannot error or overwrite the new profile', async ({ page }) => {
  await openMobileMenusFixture(page, {
    coldStart: true,
    ruleSets: [{ id: 'rs-direct', name: '直连规则', commonBinding: { action: 'direct' } }],
  });
  await page.evaluate(() => {
    const w = window as unknown as HarnessWindow & { __rulesStarted: boolean };
    const host = w.__TAURI_INTERNALS__;
    const invoke = host.invoke;
    let release!: () => void;
    const gate = new Promise<void>((resolve) => { release = resolve; });
    w.__releaseOldRuntime = release;
    w.__rulesStarted = false;
    host.invoke = async (cmd, args) => {
      if (cmd === 'proxy_config_get' && args?.id === 'prof-1') {
        w.__rulesStarted = true;
        await gate;
      }
      return invoke(cmd, args);
    };
  });
  await rulesCard(page).click();
  await expect.poll(() => page.evaluate(() => (window as unknown as { __rulesStarted: boolean }).__rulesStarted)).toBe(true);
  await page.evaluate(async () => {
    const w = window as unknown as HarnessWindow;
    const url = performance.getEntriesByType('resource').find(r => r.name.includes('/mobile-v2/state.svelte.ts'))!.name;
    const { mobileApp } = await import(url);
    const host = w.__TAURI_INTERNALS__;
    const invoke = host.invoke;
    host.invoke = async (cmd, args) => {
      if (cmd === 'app_config_get') return { ...(await invoke(cmd, args) as object), activeProxyConfigId: 'prof-3' };
      if (cmd === 'proxy_config_get' && args?.id === 'prof-3') {
        return { ...(await invoke(cmd, args) as object), id: 'prof-3',
          content: { outbounds: [], route: { rules: [], final: { type: 'direct' } } } };
      }
      return invoke(cmd, args);
    };
    await mobileApp.refreshAll();
    if (mobileApp.rulesProjection.profileId !== 'prof-3' || mobileApp.rulesLoadState !== 'ready') {
      throw new Error('new profile rules did not load');
    }
    w.__releaseOldRuntime?.();
    await new Promise(resolve => setTimeout(resolve, 30));
    if (mobileApp.rulesLoadError || mobileApp.rulesProjection.profileId !== 'prof-3'
        || mobileApp.ruleCounts.total !== 0) {
      throw new Error('late old rules response polluted the new profile');
    }
  });
});
