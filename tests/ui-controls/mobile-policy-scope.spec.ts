import { expect, test, type Page } from '@playwright/test';
import { openMobileMenusFixture } from './mobile-v2-menus-fixture';

type Harness = Window & {
  __TAURI_INTERNALS__: { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };
  __mobileUiPolishFixture: { openPage(page: string): void };
  counts: { dispatch: number; a: number; b: number };
};

async function refresh(page: Page, mode: string) {
  await openMobileMenusFixture(page);
  await page.evaluate(async mode => {
    const w = window as unknown as Harness;
    const url = performance.getEntriesByType('resource').find(r => r.name.includes('/mobile-v2/state.svelte.ts'))!.name;
    const { mobileApp } = await import(url);
    const host = w.__TAURI_INTERNALS__;
    const invoke = host.invoke;
    let second = false;
    let generation = 2;
    let reproject = false;
    const group = { tag: 'Pool', kind: 'select', selected: 'First',
      outbounds: ['First', 'Second'].map(tag => ({ tag, type: 'ss' })) };
    const counts = w.counts = { dispatch: 0, a: 0, b: 0 };
    host.invoke = async (cmd, args) => {
      const profileId = second ? 'prof-3' : 'prof-1';
      const scope = { profileId, configRevision: second ? '22' : '11', coreInstanceId: 3 };
      switch (cmd) {
        case 'app_config_get': return { ...await invoke(cmd, args) as object, activeProxyConfigId: profileId };
        case 'gui_probe_history': return { scope, observations: [] };
        case 'mobile_bootstrap_snapshot': return {
          ...await window.fixtureBootstrap(host.invoke) as object,
          scope: mode === 'bootstrap-conflict' ? { ...scope, configRevision: '11' } : scope,
          probeHistory: { scope, observations: [] },
        };
        case 'gui_client_core_snapshot': return { scope, scopeGeneration: second ? generation : 1 };
        case 'gui_config_policy_groups':
          if (second && mode === 'static-error') throw new Error('fixture');
          if (second && mode === 'static-generation') generation++;
          return [group];
        case 'gui_policy_groups':
          if (mode.startsWith('static')) return [];
          if (second && mode === 'runtime-error') throw new Error('fixture');
          if (second && mode === 'missing') return [group];
          if (second && mode === 'revision') return [{ ...group, scope: { ...scope, configRevision: '11' } }];
          return [{ ...group, scope: second && mode === 'instance' ? { ...scope, coreInstanceId: 2 } : scope }];
        case 'proxy_config_get':
          if (reproject) {
            reproject = false;
            mode = 'instance';
            await mobileApp.refreshAll();
          }
          return invoke(cmd, args);
        case 'gui_select_policy': {
          counts.dispatch++;
          const expected = args?.expectedScope as typeof scope;
          if (expected.profileId === profileId && expected.configRevision === scope.configRevision &&
              expected.coreInstanceId === scope.coreInstanceId && args?.policyTag === 'Pool' && args.targetTag === 'Second') {
            if (second) counts.b++; else counts.a++;
            return { policyTag: 'Pool', targetTag: 'Second', selected: 'Second', accepted: true };
          }
          throw new Error('conflict');
        }
        default: return invoke(cmd, args);
      }
    };
    await mobileApp.refreshAll();
    if (mobileApp.activeProfile?.id !== 'prof-1' || mobileApp.groups[0]?.name !== 'Pool') throw new Error('initial projection');
    second = true;
    if (mode.startsWith('bootstrap')) await mobileApp.bootstrapFirstScreen();
    else await mobileApp.refreshAll();
    reproject = mode === 'preflight';
    if (mobileApp.activeProfile?.id !== 'prof-3' || mobileApp.probeHistoryScope?.profileId !== 'prof-3') throw new Error('second projection');
  }, mode);
}

for (const [mode, entry] of [
  ['runtime-error', 'list'], ['runtime-error', 'detail'], ['runtime-error', 'search'],
  ['static-error', 'list'], ['instance', 'detail'], ['missing', 'search'],
  ['static-generation', 'list'], ['revision', 'search'], ['preflight', 'detail'],
  ['bootstrap', 'list'], ['bootstrap-conflict', 'detail'],
  ['runtime', 'list'], ['static', 'detail'],
]) {
  test('mobile policy identity: ' + mode + ' / ' + entry, async ({ page }) => {
    await refresh(page, mode);
    await page.getByRole('button', { name: '节点', exact: true }).click();
    if (entry === 'search') await page.evaluate(() => (window as unknown as Harness).__mobileUiPolishFixture.openPage('node-search'));
    else if (entry === 'detail') await page.getByLabel('查看分组详情 Pool').click();
    else if (await page.getByLabel('展开分组 Pool').isVisible()) await page.getByLabel('展开分组 Pool').click();
    await page.getByText('Second', { exact: true }).last().click();
    const accepted = mode === 'runtime' || mode === 'static' || mode === 'bootstrap';
    const feedback = page.getByText(/^(已切换到节点|当前配置未确认，请刷新后重选)$/).first();
    await expect(feedback).toBeVisible();
    expect(await page.evaluate(() => (window as unknown as Harness).counts)).toEqual({ dispatch: +accepted, a: 0, b: +accepted });
    await expect(feedback).toHaveText(accepted ? '已切换到节点' : '当前配置未确认，请刷新后重选');
  });
}
