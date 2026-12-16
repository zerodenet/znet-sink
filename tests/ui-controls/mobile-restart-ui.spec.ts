import { expect, test, type Page } from '@playwright/test';
import { openMobileMenusFixture } from './mobile-v2-menus-fixture';

const rulesCard = (page: Page) => page.locator('button', { hasText: '条规则' });
const releaseRuleReads = (page: Page) => page.evaluate(() => {
  (window as unknown as { __releaseRuleReads: () => void }).__releaseRuleReads();
});
const ruleReadCount = (page: Page) => page.evaluate(
  () => (window as unknown as { __ruleReadCount: number }).__ruleReadCount,
);

test('cold-start home auto-hydrates rule counts after first frame without entering the rules page', async ({ page }) => {
  await openMobileMenusFixture(page, {
    coldStart: true,
    holdRuleReads: true,
    ruleSets: [{ id: 'rs-direct', name: '直连规则', commonBinding: { action: 'direct' } }],
  });
  await expect(rulesCard(page)).toContainText('—');
  await expect(rulesCard(page)).not.toContainText('0');
  await expect.poll(() => ruleReadCount(page)).toBe(1);
  await expect(rulesCard(page)).toContainText('—');

  await releaseRuleReads(page);
  await expect(rulesCard(page)).toContainText('1');
  await expect(rulesCard(page)).toContainText('自动 0 · 直连 1');
  expect(await ruleReadCount(page)).toBe(1);
});

test('cold-start autoload does not duplicate reads when the rules page opens while pending', async ({ page }) => {
  await openMobileMenusFixture(page, {
    coldStart: true,
    holdRuleReads: true,
    ruleSets: [{ id: 'rs-direct', name: '直连规则', commonBinding: { action: 'direct' } }],
  });
  await expect(rulesCard(page)).toContainText('—');
  await expect.poll(() => ruleReadCount(page)).toBe(1);

  await rulesCard(page).click();
  await expect(page.locator('[data-active-route="rules"]')).toBeVisible();
  await expect(page.getByRole('button', { name: /路由规则/ })).toBeVisible();
  await page.waitForTimeout(100);
  expect(await ruleReadCount(page)).toBe(1);

  await releaseRuleReads(page);
  await page.getByRole('button', { name: /路由规则/ }).click();
  await expect(page.getByRole('button', { name: /路由规则/ })).toContainText('(1)');
  await page.evaluate(() => window.dispatchEvent(new Event('mobile:back', { cancelable: true })));
  await expect(rulesCard(page)).toContainText('1');
  await expect(rulesCard(page)).toContainText('自动 0 · 直连 1');
  expect(await ruleReadCount(page)).toBe(1);
});

test('cold-start autoload survives subscription revision hydration while rules are pending', async ({ page }) => {
  await openMobileMenusFixture(page, {
    coldStart: true,
    activeProfileSubscription: true,
    holdRuleReads: true,
    ruleSets: [{ id: 'rs-direct', name: '直连规则', commonBinding: { action: 'direct' } }],
  });
  await expect(rulesCard(page)).toContainText('—');
  await expect.poll(() => ruleReadCount(page)).toBe(1);
  await page.evaluate(async () => {
    const url = performance.getEntriesByType('resource').find(r => r.name.includes('/mobile-v2/state.svelte.ts'))!.name;
    const { mobileApp } = await import(url);
    const deadline = Date.now() + 1000;
    while (mobileApp.profiles.find((profile: { id: string }) => profile.id === 'prof-1')?.revision !== 2) {
      if (Date.now() > deadline) throw new Error('subscription hydration did not hydrate the active revision');
      await new Promise(resolve => setTimeout(resolve, 10));
    }
  });
  await expect(rulesCard(page)).toContainText('—');

  await releaseRuleReads(page);
  await expect(rulesCard(page)).toContainText('1');
  await expect(rulesCard(page)).toContainText('自动 0 · 直连 1');
  expect(await ruleReadCount(page)).toBe(1);
});

test('legitimate empty rules auto-hydrate to zero without entering the rules page', async ({ page }) => {
  await openMobileMenusFixture(page, { coldStart: true, holdRuleReads: true });
  await expect(rulesCard(page)).toContainText('—');
  await expect(rulesCard(page)).not.toContainText('0');
  await expect.poll(() => ruleReadCount(page)).toBe(1);

  await releaseRuleReads(page);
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
    holdRuleReads: true,
    holdRuleReadsFor: 'prof-1',
    ruleSets: [{ id: 'rs-direct', name: '直连规则', commonBinding: { action: 'direct' } }],
  });
  await expect.poll(() => ruleReadCount(page)).toBe(1);
  await page.evaluate(async () => {
    const w = window as unknown as HarnessWindow;
    const url = performance.getEntriesByType('resource').find(r => r.name.includes('/mobile-v2/state.svelte.ts'))!.name;
    const { mobileApp } = await import(url);
    const host = w.__TAURI_INTERNALS__;
    const invoke = host.invoke;
    const nextContent = { outbounds: [], route: { rules: [
      { condition: { type: 'domain', values: ['new.example'] }, action: { type: 'direct' } },
      { condition: { type: 'domain', values: ['blocked.example'] }, action: { type: 'reject' } },
    ], final: { type: 'direct' } } };
    host.invoke = async (cmd, args) => {
      if (cmd === 'app_config_get') return { ...(await invoke(cmd, args) as object), activeProxyConfigId: 'prof-3' };
      if (cmd === 'proxy_config_list') {
        return (await invoke(cmd, args) as Array<{ id: string }>).map(profile =>
          profile.id === 'prof-3' ? { ...profile, content: nextContent } : profile);
      }
      if (cmd === 'proxy_config_get' && args?.id === 'prof-3') {
        return { ...(await invoke(cmd, args) as object), id: 'prof-3', content: nextContent };
      }
      return invoke(cmd, args);
    };
    await mobileApp.refreshAll();
    if (mobileApp.rulesProjection.profileId !== 'prof-3' || mobileApp.rulesLoadState !== 'ready') {
      throw new Error('new profile rules did not load');
    }
    if (mobileApp.ruleCounts.total !== 2 || mobileApp.ruleCounts.direct !== 1 || mobileApp.ruleCounts.reject !== 1) {
      throw new Error('new profile rule counts mismatch');
    }
    (w as unknown as { __releaseRuleReads: () => void }).__releaseRuleReads();
    await new Promise(resolve => setTimeout(resolve, 30));
    if (mobileApp.rulesLoadError || mobileApp.rulesProjection.profileId !== 'prof-3'
        || mobileApp.ruleCounts.total !== 2) {
      throw new Error('late old rules response polluted the new profile');
    }
  });
  await expect(rulesCard(page)).toContainText('2');
  await expect(rulesCard(page)).toContainText('自动 0 · 直连 1');
});

test('new profile rules are not blocked by an old in-flight rules read', async ({ page }) => {
  await openMobileMenusFixture(page, {
    coldStart: true,
    holdRuleReads: true,
    holdRuleReadsFor: 'prof-1',
    ruleSets: [{ id: 'rs-direct', name: '直连规则', commonBinding: { action: 'direct' } }],
  });
  await expect.poll(() => ruleReadCount(page)).toBe(1);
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
          content: { outbounds: [], route: { rules: [
            { condition: { type: 'domain', values: ['new.example'] }, action: { type: 'direct' } },
            { condition: { type: 'domain', values: ['blocked.example'] }, action: { type: 'reject' } },
          ], final: { type: 'direct' } } } };
      }
      return invoke(cmd, args);
    };
    mobileApp.profiles = mobileApp.profiles.map((profile: { id: string }) => ({
      ...profile, active: profile.id === 'prof-3',
    }));
    await mobileApp.ensureRulesLoaded();
    if (mobileApp.rulesProjection.profileId !== 'prof-3' || mobileApp.rulesLoadState !== 'ready') {
      throw new Error('old in-flight read blocked the new profile rules');
    }
    if (mobileApp.ruleCounts.total !== 2 || mobileApp.ruleCounts.direct !== 1 || mobileApp.ruleCounts.reject !== 1) {
      throw new Error('new profile rule counts mismatch');
    }
    (w as unknown as { __releaseRuleReads: () => void }).__releaseRuleReads();
    await new Promise(resolve => setTimeout(resolve, 30));
    if (mobileApp.rulesLoadError || mobileApp.rulesProjection.profileId !== 'prof-3'
        || mobileApp.ruleCounts.total !== 2) {
      throw new Error('late old rules response polluted the new profile');
    }
  });
  await expect(rulesCard(page)).toContainText('2');
});
