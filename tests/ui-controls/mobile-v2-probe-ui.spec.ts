import { expect, test } from '@playwright/test';
import { mobileAppConfig } from './mobile-app-config';

test('Probe UI: shared targets, collapsed groups, motion, completion and cancellation', async ({ page }, info) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(config => {
    localStorage.setItem('zero_mobile_v2_onboarding_enabled', 'false');
    const scope = { profileId: config.activeProxyConfigId, configRevision: '1', coreInstanceId: 1 };
    const nodes = ['A', 'B', 'C', 'D'].map(tag => ({ tag, protocol: 'vless' }));
    const group = (name: string, tags: string[]) => ({ name, kind: 'selector', selected: tags[0],
      outbounds: tags.map(tag => ({ tag, type: 'vless' })) });
    const groups = [group('Alpha', ['A', 'B', 'direct']), group('Beta', ['A', 'C', 'D']), group('Empty', ['direct'])];
    let tags: string[] = [];
    const startedAtUnixMs = Date.now();
    const control = { state: 'running', count: 0, starts: 0, revision: '1' };
    const invoke = async (command: string, args?: { request?: { targetTags: string[] }; since?: number }): Promise<unknown> => {
      switch (command) {
        case 'mobile_bootstrap_snapshot': return {
          revision: 1, generation: 1, scope, activeProfileId: scope.profileId, appConfig: config,
          platform: await invoke('gui_mobile_platform_snapshot'),
          profiles: [{ id: scope.profileId, active: true, name: 'Fixture', kind: 'local',
            nodeCount: nodes.length, createdAtMs: 0, updatedAtMs: 0, hasContent: true, hasDecryptPassword: false }],
          configNodes: nodes.map(node => ({ isSelector: false, ...node })), configPolicyGroups: groups,
          runtimePolicyGroups: [], runtimeAvailable: false, probeHistory: await invoke('gui_probe_history'),
          proxyMode: await invoke('gui_proxy_mode_status'), tunStatus: await invoke('gui_tun_status'),
          connectionStatus: { connected: false, state: 'disconnected', core_available: true, active_proxy_config_id: scope.profileId },
        };
        case 'app_config_get': return config;
        case 'gui_mobile_platform_snapshot': return { mobile: true, platform: 'android', vpnSupported: true };
        case 'gui_connection_status': return { connected: false, state: 'disconnected', core_available: true };
        case 'gui_tun_status': return { enabled: false, running: false, supported: true };
        case 'gui_proxy_mode_status': return { currentMode: 'rule', requiresReconnect: false };
        case 'proxy_config_list': return [{ id: scope.profileId, active: true, name: 'Fixture', format: 'zero',
          content: { outbounds: nodes.map(({ tag }) => ({ tag, protocol: { type: 'vless' } })) } }];
        case 'gui_proxy_nodes': return nodes;
        case 'gui_list_policy_groups': case 'gui_config_policy_groups': case 'gui_policy_groups': return groups;
        case 'gui_probe_history': return { scope, observations: [] };
        case 'gui_probe_job_start': case 'gui_probe_job_get': {
          if (args?.request) {
            control.starts++;
            tags = args.request.targetTags;
          }
          const results = tags.slice(0, control.count).map((targetTag, i) => ({ targetTag,
            reachable: i > 0, latencyMs: i ? 40 : null, message: i ? null : 'timeout',
            observedAtUnixMs: Date.now(), source: 'manual_outbound' }));
          return { id: control.starts, kind: 'outbound', scope: { ...scope, configRevision: control.revision }, targetTags: tags, startedAtUnixMs,
            deadlineAtUnixMs: startedAtUnixMs + 60000, updatedAtUnixMs: Date.now(), state: control.state,
            completed: results.length, succeeded: Math.max(0, results.length - 1), failed: Math.min(1, results.length),
            results: results.slice(args?.since ?? 0) };
        }
        default: return null;
      }
    };
    Object.assign(window, { probeControl: control, __TAURI_INTERNALS__: { invoke, transformCallback: () => 1 } });
  }, mobileAppConfig);
  const update = (count: number, state = 'running', revision = '1') => page.evaluate(change => {
    Object.assign((window as any).probeControl, change);
  }, { count, state, revision });
  await page.goto('/mobile-v2-ui-polish.html?view=shell-toast');
  await expect(page.locator('[data-fixture-ready="true"]')).toBeVisible();
  const button = (name: string) => page.getByRole('button', { name, exact: true });
  await button('节点').click();
  if (await button('展开分组 Alpha').isVisible()) await button('展开分组 Alpha').click();
  await expect(button('展开分组 Beta')).toBeVisible();
  const header = page.locator('header [data-tour-target="node-probe"]');
  const bars = page.getByRole('progressbar', { name: /测速进度/ });
  const capture = (name: string) => page.screenshot({ path: info.outputPath(name + '.png') });
  await capture('idle');
  await header.click();
  await update(1);
  await expect(bars).toHaveCount(2);
  await expect(bars.first()).toHaveAttribute('aria-valuenow', '1');
  await expect(bars.first()).toHaveAttribute('aria-valuemax', '2');
  await expect(bars.last()).toHaveAttribute('aria-valuenow', '1');
  await expect(bars.last()).toHaveAttribute('aria-valuemax', '3');
  await expect(bars.last()).toBeVisible();
  await expect(button('Alpha 测速中，已完成 50%')).toBeDisabled();
  await expect(button('Beta 测速中，已完成 33%')).toBeDisabled();
  const rotors = page.locator('button[aria-busy=true] .m-progress-spin, [data-node-probing] .m-progress-spin').filter({ visible: true });
  await expect(rotors).toHaveCount(4);
  const angles = await rotors.evaluateAll(async elements => {
    const frames: number[][] = [];
    for (let i = 0; i < 12; i++) {
      await new Promise(requestAnimationFrame);
      frames.push(elements.map(el => {
        const matrix = new DOMMatrix(getComputedStyle(el).transform);
        return Math.round(Math.atan2(matrix.b, matrix.a) * 180 / Math.PI);
      }));
    }
    return frames;
  });
  console.log('Probe angles', JSON.stringify(angles));
  for (let i = 0; i < 4; i++) expect(new Set(angles.map(frame => frame[i])).size).toBeGreaterThan(5);
  await capture('running');
  await update(2);
  await expect(bars).toHaveCount(1);
  await expect(bars.first()).toHaveAccessibleName('Beta 测速进度');
  await update(4, 'partially_failed');
  await expect(page.getByText('测速完成 · 3/4 可用')).toBeVisible();
  await expect(rotors).toHaveCount(0);
  await expect(bars).toHaveCount(0);
  await capture('completed');
  await update(0);
  await button('测速分组 Beta').click();
  await expect(bars).toHaveCount(1);
  await expect(bars.first()).toHaveAttribute('aria-valuenow', '0');
  await expect(header).toBeDisabled();
  await update(0, 'cancelled');
  await expect(header).toBeEnabled();
  await expect(bars).toHaveCount(0);
  await expect(rotors).toHaveCount(0);
  await capture('cancelled');
  await page.emulateMedia({ reducedMotion: 'reduce' });
  for (const state of ['failed', 'timed_out', 'invalidated_by_config_change', 'running']) {
    await update(0);
    await header.click();
    await expect(bars).toHaveCount(2);
    await update(1, state, state === 'running' ? '2' : '1');
    await expect(header).toBeEnabled();
    await expect(bars).toHaveCount(0);
    await expect(rotors).toHaveCount(0);
  }
  expect(await page.evaluate(() => (window as any).probeControl.starts)).toBe(6);
});
