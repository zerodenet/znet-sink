import { expect, test } from '@playwright/test';
import { openMobileMenusFixture } from './mobile-v2-menus-fixture';

type Bridge = { invoke(cmd: string, args?: Record<string, unknown>): Promise<unknown> };

for (const fault of ['late', 'removed', 'automatic', 'revision', 'generation', 'current']) {
  test('mobile policy boundary: ' + fault, async ({ page }) => {
    await openMobileMenusFixture(page);
    const result = await page.evaluate(async fault => {
      const load = (suffix: string) => import(performance.getEntriesByType('resource')
        .find(e => new URL(e.name).pathname.endsWith(suffix))!.name);
      const { mobileApp } = await load('/mobile-v2/state.svelte.ts');
      const { guiState } = await load('/services/gui-state.svelte.ts');
      const host = (window as unknown as { __TAURI_INTERNALS__: Bridge }).__TAURI_INTERNALS__;
      const invoke = host.invoke;
      const scope = { profileId: 'prof-1', configRevision: '9007199254740993', coreInstanceId: 3 };
      const group = { tag: 'Pool', kind: 'select', selected: 'First',
        outbounds: ['First', 'Second'].map(tag => ({ tag, type: 'ss' })) };
      const stale = { ...group, outbounds: [...group.outbounds, { tag: 'Old', type: 'ss' }] };
      let dispatch = 0, remembered = 0;
      host.invoke = async (cmd, args) => {
        switch (cmd) {
          case 'gui_client_core_snapshot': return { scope, scopeGeneration: fault === 'generation' ? -1 : 2 };
          case 'gui_probe_history': return { scope, observations: [] };
          case 'gui_config_policy_groups': return [fault === 'automatic' ? { ...group, kind: 'url_test' } : group];
          case 'gui_policy_groups': return [{ ...(fault === 'removed' ? stale : group),
            scope: fault === 'revision' ? { ...scope, configRevision: '9007199254740992' } : scope }];
          case 'gui_select_policy': {
            dispatch++;
            if ((args?.expectedScope as typeof scope)?.configRevision === scope.configRevision) remembered++;
            return { policyTag: 'Pool', targetTag: args?.targetTag, selected: args?.targetTag, accepted: true };
          }
          default: return invoke(cmd, args);
        }
      };
      await mobileApp.refreshAll();
      if (fault === 'late') {
        guiState.applyPolicyProbeCompleted({ policyTag: 'Pool', selected: 'Old', members: stale.outbounds });
        mobileApp.syncNodesFromGuiState();
      }
      const injected = mobileApp.groups[0].members.includes('Old') && fault === 'late';
      const accepted = await mobileApp.selectNodeInGroup('Pool', ['late', 'removed'].includes(fault) ? 'Old' : 'Second');
      return { injected, accepted, dispatch, remembered };
    }, fault);
    const accepted = fault === 'current';
    expect(result).toEqual({ injected: false, accepted, dispatch: +accepted, remembered: +accepted });
  });
}

for (const fault of ['revision', 'generation', 'lost']) {
  test('mobile selection admission: ' + fault, async ({ page }) => {
    await openMobileMenusFixture(page);
    const result = await page.evaluate(async fault => {
      const load = (suffix: string) => import(performance.getEntriesByType('resource')
        .find(e => new URL(e.name).pathname.endsWith(suffix))!.name);
      const { mobileApp } = await load('/mobile-v2/state.svelte.ts');
      const { subscriptionUnconfirmed } = await load('/services/subscription-outcome.svelte.ts');
      const { profileWriteUnconfirmed } = await load('/services/config.ts');
      const host = (window as unknown as { __TAURI_INTERNALS__: Bridge }).__TAURI_INTERNALS__;
      const invoke = host.invoke;
      const id = 'prof-3';
      let writes = 0;
      host.invoke = async (cmd, args) => {
        if (cmd === 'proxy_config_set_active') {
          writes++;
          throw { code: 'config_apply_uncertain' };
        }
        const value = await invoke(cmd, args);
        if (fault === 'generation' && cmd === 'app_config_get') return { ...value as object, selectionGeneration: -1 };
        if (fault === 'revision') {
          if (cmd === 'proxy_config_list') return (value as { id: string }[]).map(row => row.id === id ? { ...row, revision: 0 } : row);
          if (cmd === 'proxy_config_get' && args?.id === id) return { ...value as object, revision: 0 };
        }
        return value;
      };
      await mobileApp.refreshAll();
      const accepted = await mobileApp.selectProfile(id);
      return { accepted, writes, runtime: mobileApp.runtimeWriteLocked, target: subscriptionUnconfirmed(id),
        service: profileWriteUnconfirmed(id) };
    }, fault);
    const sent = fault === 'lost';
    expect(result).toEqual({ accepted: false, writes: +sent, runtime: sent, target: sent, service: sent });
  });
}
