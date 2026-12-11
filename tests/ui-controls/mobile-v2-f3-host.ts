/** Only the in-memory host is replaced. The import sheet, state and typed IPC
 * clients run unmodified. init is serialized by Playwright (no closures). */
export function content1024() {
  const tags = Array.from({ length: 1024 }, (_, i) => `fixture-${String(i).padStart(4, '0')}`);
  return {
    outbounds: [
      ...tags.map((tag) => ({ tag, protocol: { type: 'socks5', server: `${tag}.example.invalid`, server_port: 1080 } })),
      { tag: 'DIRECT', protocol: { type: 'direct' } },
      { tag: 'REJECT', protocol: { type: 'block' } },
    ],
    outbound_groups: [{ tag: 'Proxy', type: 'select', outbounds: tags }],
    route: { final: { type: 'outbound', outbound: 'Proxy' } },
  };
}

export type FixtureContent = ReturnType<typeof content1024>;
export type Call = { command: string; input: Record<string, unknown> };
export type Receipt = { id: string; active: boolean; outbounds: number };
export type HostSettings = {
  content: FixtureContent;
  profiles: number;
  connected?: boolean;
  failSync?: boolean;
  failActivation?: boolean;
  unknownActivation?: boolean;
  connectFailure?: 'dns' | 'fenced';
};

declare global {
  interface Window {
    f3Host: {
      calls: Call[];
      publications: Receipt[];
      exportSizes: number[];
      hold: (command: string) => void;
      release: (command: string) => void;
      grantVpn: () => void;
    };
    f3View: {
      select: (id: string) => Promise<void>;
      ready: () => boolean;
      current: () => string | null;
      nodes: () => string[];
      cardCount: (id: string) => number;
      vpnState: () => string | undefined;
    };
  }
}

export function installHost(settings: HostSettings) {
  window.localStorage.setItem('zero_mobile_v2_onboarding_enabled', 'false');
  const calls: Call[] = [];
  const publications: Receipt[] = [];
  const exportSizes: number[] = [];
  const held = new Map<string, { done: Promise<void>; release: () => void }>();
  const connected = Boolean(settings.connected);
  let vpnAuthorized = false;
  let failSync = Boolean(settings.failSync);
  let failActivation = Boolean(settings.failActivation);
  let active = settings.profiles ? 'seed-0' : null;
  const content = settings.content;
  const tags = content.outbound_groups[0].outbounds;
  type ConfigRow = {
    id: string; name: string; position: number; revision: number;
    content: FixtureContent | null; subscription: Record<string, unknown> | null;
    ruleSets: unknown[]; selections: Record<string, string>;
    createdAtUnixMs: number; updatedAtUnixMs: number; capabilities: Record<string, unknown>;
    preserveRules?: boolean; preferProfileDns?: boolean;
  };
  const profiles = new Map<string, ConfigRow>();
  let nextConfig = 1;
  let callbackId = 0;

  function profile(id: string, name: string, material = content, extra: Partial<ConfigRow> = {}): ConfigRow {
    return {
      id, name, position: profiles.size, revision: 1, ruleSets: [],
      content: material as FixtureContent | null, subscription: null as Record<string, unknown> | null,
      createdAtUnixMs: 1, updatedAtUnixMs: 2, selections: { Proxy: material.outbound_groups[0].outbounds[3] }, capabilities: {}, ...extra,
    };
  }
  for (let i = 0; i < settings.profiles; i++) {
    const id = `seed-${i}`;
    const material = {
      ...content,
      outbounds: content.outbounds.map((outbound) => outbound.tag.startsWith('fixture-')
        ? { ...outbound, tag: `${id}-${outbound.tag}` } : outbound),
      outbound_groups: [{ ...content.outbound_groups[0], outbounds: tags.map((tag) => `${id}-${tag}`) }],
    };
    profiles.set(id, profile(id, `Seed ${i}`, material));
  }
  const activeTags = () => profiles.get(active ?? '')?.content?.outbound_groups[0].outbounds ?? [];
  const configNodes = () => activeTags().map((tag) => ({ tag, protocol: 'socks5', network: 'tcp', tls: false }));
  const groups = () => {
    const members = activeTags();
    return members.length ? [{ name: 'Proxy', kind: 'selector', selected: members[3],
      outbounds: members.map((tag) => ({ tag, type: 'socks5' })),
    }] : [];
  };

  const list = () => [...profiles.values()];
  const outcome = (status: string, profileId: string | null, message?: string) => ({ status, trigger: 'switch-config', profileId, message });
  const saveSubscription = (id: string) => {
    const prior = profiles.get(id)!;
    if (failSync) {
      failSync = false;
      const failed = { ...prior, subscription: { ...prior.subscription, lastError: '夹具拒绝首次拉取' } };
      profiles.set(id, failed);
      return { config: failed, contentUpdated: false, ruleSetsUpdated: 0, applyOutcome: null };
    }
    const saved = { ...prior, revision: prior.revision + 1, content, subscription: {
      ...prior.subscription, nodeCount: tags.length, lastUpdatedAtUnixMs: 2, lastError: null,
    } };
    profiles.set(id, saved);
    if (!prior.content) publications.push({ id, active: active === id, outbounds: content.outbounds.length });
    return { config: saved, contentUpdated: true, ruleSetsUpdated: 0, applyOutcome: null };
  };
  const platform = () => ({
    platform: 'android', mobile: true, minimumAndroidApi: 24, runtimeOwner: 'fixture',
    coreDistribution: 'bundled-with-application', bundledKernelAvailable: true, adaptationState: 'adapted',
    vpnSupported: true, kernelState: connected ? 'ready' : 'idle', vpnState: vpnAuthorized || connected ? 'off' : 'not-authorized',
    observationState: connected ? 'active' : 'idle', coreInstanceId: connected ? 'core-fixture' : null,
    profileId: connected ? active : null, configRevision: connected ? '1' : null, reason: null,
  });
  const connection = () => ({ connected, stage: connected ? 'connected' : 'disconnected', core_available: connected,
    process: { state: connected ? 'running' : 'not_started', kernel: 'zero' }, active_proxy_config_id: active });
  const appConfig = () => ({ activeProxyConfigId: active,
    core: { urlTest: { url: 'http://example.invalid/check', toleranceMs: 50 } },
    startup: { autoConnect: false }, systemProxy: { localProxy: { host: '127.0.0.1', port: 7890 }, tun: { enabled: false, appBypassMode: 'all', appBypassPackages: [] }, bypassRules: [] },
  });
  const history = () => ({ scope: { profileId: active, configRevision: active ? '1' : null }, observations: [] });

  window.f3Host = {
    calls, publications, exportSizes,
    grantVpn() { vpnAuthorized = true; },
    hold(command) {
      let release!: () => void;
      const done = new Promise<void>((resolve) => { release = resolve; });
      held.set(command, { done, release });
    },
    release(command) { held.get(command)?.release(); held.delete(command); },
  };
  Object.assign(window, {
    __TAURI_INTERNALS__: {
      transformCallback: () => ++callbackId,
      async invoke(command: string, args: Record<string, unknown> = {}) {
        const input = (args.input ?? args) as Record<string, unknown>;
        // Retain only the proof that the test credential crossed the boundary.
        const { decryptPassword, text, ...publicInput } = input;
        calls.push({ command, input: structuredClone({ ...publicInput,
          ...(text !== undefined ? { textLength: String(text).length } : {}),
          ...(decryptPassword !== undefined ? { testPasswordMatched: decryptPassword === 'fixture-only' } : {}),
        }) });
        if (command === 'proxy_config_add_subscription' || command === 'proxy_config_sync_subscription') {
          const configId = command === 'proxy_config_add_subscription' ? `p-sub-${nextConfig}` : String(args.id);
          window.dispatchEvent(new CustomEvent('proxy-configs:sync-progress', {
            detail: { requestId: args.requestId, configId, stage: 'loading_rules', completed: 1, total: 3 },
          }));
        }
        if (held.has(command)) await held.get(command)?.done;
        switch (command) {
          case 'gui_mobile_platform_snapshot': return platform();
          case 'gui_connection_status': return connection();
          case 'gui_connect': {
            if (settings.connectFailure === 'dns') throw { code: 'invalid_argument', message: '组合后的 DNS 配置未通过内核校验', details: { reason: 'kernel_dns_validation' } };
            if (settings.connectFailure === 'fenced') throw { code: 'internal', message: '上一次代理未能确认停止', details: { runtimeReason: 'previous_runtime_stop_unconfirmed' } };
            return connection();
          }
          case 'app_config_get':
            return appConfig();
          case 'gui_tun_status': return { enabled: false, supported: true, healthy: true };
          case 'gui_self_test_snapshot': return { activeProxyConfigId: active, checks: [], ready: Boolean(active) };
          case 'gui_proxy_mode_status': return { mode: 'rule', activeProxyConfigId: active };
          case 'gui_zero_capabilities': return { available: connected, features: [] };
          case 'gui_core_overview': return { available: connected, policy_groups: [] };
          case 'gui_connections':
          case 'logs_list': return { items: [], total: 0 };
          case 'gui_probe_history': return history();
          case 'gui_proxy_nodes': return configNodes();
          case 'gui_config_policy_groups': return groups();
          case 'gui_policy_groups': return connected ? groups() : [];
          case 'gui_traffic_snapshot': return {};
          case 'get_mobile_system_integration_status': return { ignoringBatteryOptimizations: true };
          case 'gui_dns_edit_snapshot': return { disabled: true, dnsHijack: false, digest: 'fixture',
            config: { servers: { system: { type: 'system' } }, default_server: 'system', dispatch: [], answer: { type: 'real' } },
          };
          case 'proxy_config_list': return list();
          case 'proxy_config_get': return profiles.get(String(args.id)) ?? null;
          case 'gui_user_rule_sets_list': return { revision: '1', ruleSets: [] };
          case 'proxy_config_add_subscription': {
            const id = `p-sub-${nextConfig++}`;
            const { name, activate, preserveRules, preferProfileDns, ...fields } = publicInput;
            profiles.set(id, profile(id, String(name), content, { content: null,
              preserveRules: typeof preserveRules === 'boolean' ? preserveRules : undefined,
              preferProfileDns: typeof preferProfileDns === 'boolean' ? preferProfileDns : undefined,
              subscription: { ...fields, format: 'auto', hasDecryptPassword: decryptPassword === 'fixture-only' },
            }));
            return saveSubscription(id);
          }
          case 'proxy_config_update': {
            const id = String(input.id);
            const current = profiles.get(id)!;
            if (input.expectedRevision !== current.revision) throw { code: 'conflict', message: 'revision mismatch' };
            const { subscription, ...patch } = publicInput;
            const saved = { ...current, ...patch, revision: current.revision + 1,
              subscription: { ...current.subscription, ...(subscription as Record<string, unknown> | undefined) },
            };
            profiles.set(id, saved);
            return [saved, null];
          }
          case 'proxy_config_sync_subscription': return saveSubscription(String(args.id));
          case 'proxy_config_set_active': {
            if (settings.unknownActivation) return outcome('unknown', String(args.id), '夹具丢失激活回执');
            if (failActivation) {
              failActivation = false;
              return outcome('failed', String(args.id), '夹具拒绝激活');
            }
            active = String(args.id);
            return outcome(connected ? 'succeeded' : 'not-submitted', active);
          }
          case 'proxy_config_import': {
            const saved = profile('p-file', String(input.name), JSON.parse(String(input.content)), {
              preserveRules: input.preserveRules === true ? true : input.preserveRules === false ? false : undefined,
              preferProfileDns: input.preferProfileDns === true ? true : input.preferProfileDns === false ? false : undefined,
            });
            if (input.activate) active = saved.id;
            profiles.set(saved.id, saved);
            publications.push({ id: saved.id, active: active === saved.id, outbounds: saved.content!.outbounds.length });
            return [saved, outcome(connected ? 'succeeded' : 'not-submitted', active)];
          }
          case 'platform_clipboard_write': {
            exportSizes.push(JSON.parse(String(text)).outbounds.length);
            return null;
          }
          default: return null;
        }
      },
    },
  });
}
