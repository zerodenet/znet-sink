import { expect, test } from '@playwright/test';
import { installBootstrapFixture } from '../mobile-launch/bootstrap-fixture';
import { mobileAppConfig } from './mobile-app-config';

type ProbeMode =
  | 'event-first'
  | 'poll-first'
  | 'event-lost'
  | 'duplicate'
  | 'cancel-then-late'
  | 'cross-config-late';

const terms = new Set(['completed', 'partially_failed', 'failed', 'timed_out', 'cancelled', 'invalidated_by_config_change', 'invalidated_by_core_restart']);

test.describe('mobile probe terminal event fast path (runtime behavior)', () => {
  for (const mode of ['event-first', 'poll-first', 'event-lost', 'duplicate', 'cancel-then-late', 'cross-config-late'] as ProbeMode[]) {
    test(`${mode} consumes only this task terminal and keeps results honest`, async ({ page }) => {
      await page.setViewportSize({ width: 390, height: 844 });
      await installBootstrapFixture(page);
      await page.addInitScript((cfg) => {
        localStorage.setItem('zero_mobile_v2_onboarding_enabled', 'false');
        const { mode } = cfg;
        const base = cfg;
        const scope = { profileId: base.activeProxyConfigId, configRevision: '1', coreInstanceId: 1 };
        const otherScope = { profileId: base.activeProxyConfigId, configRevision: '2', coreInstanceId: 1 };
        const tags = ['A', 'B', 'C'];
        const nodes = tags.map(tag => ({ tag, protocol: 'vless' }));
        const groups = [{ name: 'Proxy', kind: 'selector', selected: 'A', outbounds: tags.map(tag => ({ tag, type: 'vless' })) }];
        const state: any = {
          control: { starts: 0, jobId: 0, tags: [], calls: [] as any[], cancels: [] as any[], pollRequested: [] as number[] },
          resultsByJob: new Map<number, any[]>(),
        };
        const result = (tag: string, latency: number) => ({ targetTag: tag, reachable: latency >= 0, latencyMs: latency >= 0 ? latency : null,
          message: latency < 0 ? '节点延迟测速超时' : null, observedAtUnixMs: Date.now(), source: 'manual_outbound' });
        const fullResults = () => [result('A', 40), result('B', 55), result('C', -1)];
        const jobSnapshot = (overrides: any = {}) => ({
          id: state.control.jobId, kind: 'outbound', scope,
          targetTags: state.control.tags, startedAtUnixMs: Date.now(), deadlineAtUnixMs: Date.now() + 60000,
          updatedAtUnixMs: Date.now(), state: 'running', completed: 0, succeeded: 0, failed: 0,
          results: [], ...overrides,
        });
        state.snapshot = () => jobSnapshot({
          state: 'completed', completed: 3, succeeded: 2, failed: 1, results: fullResults(),
        });
        state.emit = (payload: any) => window.dispatchEvent(new CustomEvent('client-core:probe-job-updated', { detail: payload }));
        const originalAddEventListener = window.addEventListener.bind(window);
        window.addEventListener = ((type: string, listener: EventListenerOrEventListenerObject, options?: any) => {
          if (type === 'client-core:probe-job-updated') state.control.listenerReady = true;
          return originalAddEventListener(type, listener, options);
        }) as typeof window.addEventListener;
        const invoke = async (command: string, args?: any): Promise<unknown> => {
          switch (command) {
            case 'mobile_bootstrap_snapshot': return (window as any).fixtureBootstrap(invoke);
            case 'app_config_get': return base;
            case 'gui_mobile_platform_snapshot': return { mobile: true, platform: 'android', vpnSupported: true };
            case 'gui_connection_status': return { connected: false, state: 'disconnected', core_available: true };
            case 'gui_tun_status': return { enabled: false, running: false, supported: true };
            case 'gui_proxy_mode_status': return { currentMode: 'rule', requiresReconnect: false };
            case 'proxy_config_list': return [{ id: scope.profileId, active: true, name: 'Fixture', format: 'zero', revision: 1,
              content: { outbounds: nodes.map(({ tag }) => ({ tag, protocol: { type: 'vless' } })) } }];
            case 'gui_proxy_nodes': return nodes;
            case 'gui_list_policy_groups': case 'gui_config_policy_groups': case 'gui_policy_groups': return groups;
            case 'gui_probe_history': return { scope, observations: [] };
            case 'gui_probe_job_start': {
              state.control.starts += 1;
              state.control.jobId += 1;
              state.control.tags = args?.request?.targetTags ?? tags;
              state.resultsByJob.set(state.control.jobId, fullResults());
              return jobSnapshot();
            }
            case 'gui_probe_job_get': {
              state.control.calls.push(args?.since ?? 0);
              // Poll-first: first cursor poll already sees a terminal full/delta snapshot.
              if ((mode === 'poll-first' || mode === 'event-lost') && state.control.calls.length === 1) return state.snapshot();
              // Event-driven and cancelled/cross-config runs stay running until
              // the harness delivers its terminal event.
              return jobSnapshot();
            }
            case 'gui_probe_job_cancel': state.control.cancels.push(args?.jobId); return state.snapshot({ state: 'cancelled' });
            default: return null;
          }
        };
        Object.assign(window, { __TAURI_INTERNALS__: { invoke, transformCallback: () => 1 }, __probeRuntimeState: state });
      }, { ...mobileAppConfig, mode });

      await page.goto('/mobile-v2-ui-polish.html?view=shell-toast');
      await expect(page.locator('[data-fixture-ready="true"]')).toBeVisible();
      await page.getByRole('button', { name: '节点', exact: true }).click();
      const header = page.locator('header [data-tour-target="node-probe"]');
      await expect(header).toBeVisible();
      await header.click();
      if (mode === 'event-first' || mode === 'duplicate' || mode === 'cancel-then-late' || mode === 'cross-config-late') {
        await page.waitForFunction(() => {
          const state = (window as any).__probeRuntimeState;
          return state.control.starts === 1 && state.control.listenerReady === true;
        });
        if (mode === 'event-first') {
          // Foreign job id must not complete or abort this run.
          await page.evaluate(() => {
            const state = (window as any).__probeRuntimeState;
            state.emit({ ...state.snapshot(), id: 999 });
          });
          await page.waitForTimeout(20);
          expect(await page.evaluate(() => (window as any).__probePerfFixture.app.probe.running)).toBe(true);
          await page.evaluate(() => {
            const state = (window as any).__probeRuntimeState;
            state.emit(state.snapshot());
          });
        } else if (mode === 'duplicate') {
          await page.evaluate(() => {
            const state = (window as any).__probeRuntimeState;
            state.emit(state.snapshot());
            state.emit(state.snapshot());
          });
        } else if (mode === 'cancel-then-late') {
          await page.evaluate(() => {
            const app = (window as any).__probePerfFixture.app;
            const state = (window as any).__probeRuntimeState;
            app.stopNodeProbe(false, true);
            state.emit(state.snapshot());
          });
        } else if (mode === 'cross-config-late') {
          await page.evaluate(() => {
            const app = (window as any).__probePerfFixture.app;
            const state = (window as any).__probeRuntimeState;
            app.probeHistoryScope = { profileId: 'prof-1', configRevision: '2', coreInstanceId: 1 };
            app.projectedProbeScope = { profileId: 'prof-1', configRevision: '2', coreInstanceId: 1 };
            state.emit(state.snapshot());
          });
        }
      }
      await expect.poll(async () => page.evaluate(() => {
        const app = (window as any).__probePerfFixture.app;
        return { running: app.probe.running, terminal: app.probe.terminalState, done: app.probe.done };
      }), { timeout: 8000 }).toMatchObject({ running: false });

      const result = await page.evaluate(() => {
        const app = (window as any).__probePerfFixture.app;
        const state = (window as any).__probeRuntimeState;
        const byTag = Object.fromEntries(app.nodes.map((n: any) => [n.tag, { delayMs: n.delayMs, alive: n.alive, probeErrorKind: n.probeErrorKind }]));
        return {
          terminal: app.probe.terminalState, done: app.probe.done, total: app.probe.total,
          byTag, starts: state.control.starts, calls: state.control.calls,
          cancels: state.control.cancels,
        };
      });

      expect(result.starts).toBe(1);
      expect(result.total).toBe(3);
      if (mode !== 'cancel-then-late' && mode !== 'cross-config-late') {
        expect(result.done).toBe(3);
        // Probe results stay honest: A/B real positive latencies, C remains failed;
        // no fake green from event duplication or stale snapshot.
        expect(result.byTag.A.delayMs).toBe(40);
        expect(result.byTag.B.delayMs).toBe(55);
        expect(result.byTag.C.alive).toBe(false);
        expect(result.byTag.C.probeErrorKind).not.toBeNull();
      }

      if (mode === 'event-first' || mode === 'duplicate') {
        expect(result.calls.length).toBeLessThanOrEqual(1); // fast path reached before a poll
      } else if (mode === 'poll-first' || mode === 'event-lost') {
        expect(result.calls.length).toBeGreaterThanOrEqual(1); // poll fallback consumed it
        expect(result.calls[0]).toBe(0);
      } else if (mode === 'cancel-then-late') {
        expect(result.terminal).toBe('aborted');
        expect(result.cancels).toContain(1);
      } else if (mode === 'cross-config-late') {
        // A late event from another config revision must never contribute results.
        expect(result.terminal).toBe('aborted');
        expect(result.byTag.A.delayMs).toBeNull();
      }
      if (mode !== 'cancel-then-late' && mode !== 'cross-config-late') {
        expect(terms.has(result.terminal)).toBe(true);
      }
    });
  }
});
