import type { ProxyConfig, SubscriptionOptions, UpdateProxyConfigInput } from '../../src/lib/types/domain';

// Exercise the real client adapter. Only the Tauri transport is replaced.
export function subscriptionHost(rows: ProxyConfig[], source: SubscriptionOptions, scenario: string) {
  const [main, other] = rows;
  const pending = { candidateRevision: 2, startedAtUnixMs: 100 };
  main.subscription = { ...source };
  if (['prepared', 'stale', 'unsafe'].includes(scenario)) {
    main.subscription.pendingApply = pending;
    main.revision = scenario === 'unsafe' ? Number('18446744073709551615') : scenario === 'prepared' ? 3 : 4;
  }
  if (scenario === 'validators') {
    Object.assign(main.subscription, { enabled: false, etag: 'original', lastModified: 'yesterday',
      contentSha256: 'digest', lastError: '条件请求记录损坏 private-canary' });
    other.subscription = { ...source, pendingApply: pending };
    other.revision = 3;
  }
  let release: (() => void) | undefined;
  const hold = () => new Promise<void>(resolve => { release = resolve; });
  const probe = {
    calls: [] as unknown[], rows, reads: 0, replies: 0,
    release() {
      if (!release) throw new Error('Nothing in flight');
      release();
      release = undefined;
    },
  };
  window.addEventListener('fixture-card-command', event => probe.calls.push((event as CustomEvent).detail));
  async function invoke(command: string, args?: { id?: string; input?: UpdateProxyConfigInput }) {
    if (command === 'plugin:app|version') return '0.0.3-dev';
    if (command === 'proxy_config_list') {
      const snapshot = structuredClone(rows);
      probe.reads++;
      if (scenario === 'late' && probe.reads === 2) await hold();
      probe.replies++;
      return snapshot;
    }
    probe.calls.push(structuredClone({ command, args }));
    const sub = main.subscription!;
    if (command === 'proxy_config_sync_subscription' && args?.id === main.id) {
      if (scenario === 'busy') await hold();
      if (scenario === 'unmarked') {
        throw { code: 'config_apply_uncertain', message: '结果未知 private-canary' };
      }
      main.revision = 3;
      sub.pendingApply = pending;
      if (scenario === 'failed') {
        throw { code: 'config_apply_uncertain', message: '配置结果尚未确认，请核对',
          details: { reason: 'subscription_finalize_failed' } };
      }
      return { config: structuredClone(main), contentUpdated: true, ruleSetsUpdated: 0,
        applyOutcome: { status: 'unknown', trigger: 'subscription-updated', profileId: main.id } };
    }
    const input = args?.input;
    if (command === 'proxy_config_update' && input?.id === main.id && scenario === 'validators') {
      if (input.expectedRevision !== main.revision) throw new Error('配置版本冲突');
      if (input.subscription?.userAgent !== sub.userAgent) {
        sub.userAgent = input.subscription?.userAgent;
        sub.etag = sub.lastModified = sub.contentSha256 = null;
      }
      main.revision++;
      return [structuredClone(main), null];
    }
    throw new Error(command);
  }
  Object.assign(window, { subscriptionProbe: probe, __TAURI_INTERNALS__: { invoke } });
  return { probe, client: () => import('../../src/lib/services/config') };
}

declare global {
  interface Window { subscriptionProbe: ReturnType<typeof subscriptionHost>['probe'] }
}
