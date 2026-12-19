import { mount } from 'svelte';
import './styles.css';
import type {
  AndroidUpdateSnapshot, MobileReleaseCatalog, MobileReleaseChannel, ReleaseScheduleSnapshot,
} from '$lib/types/mobile-release';

const params = new URLSearchParams(location.search);
const scenario = params.get('scenario');
document.documentElement.dataset.mobileTheme = params.get('theme') === 'dark' ? 'dark' : 'light';
const installed = '1.0.0';
let channel: MobileReleaseChannel = 'stable';
let nextCheck = 0;
const snapshot: AndroidUpdateSnapshot = {
  state: scenario === 'store' ? 'store-managed' : scenario === 'active' ? 'downloading' : 'idle',
  operationId: scenario === 'active' ? 'abcd1234-aaaa-bbbb-cccc-123456abcdef' : null,
  reason: null, packageName: scenario === 'debug-build' ? 'org.zerodenet.znetsink.debug' : 'org.zerodenet.znetsink',
  installedVersion: scenario === 'unknown-version' ? '' : installed,
  installedVersionCode: '100', targetVersion: null, targetVersionCode: null, downloadedBytes: '0',
  sizeBytes: null, assetName: null, sha256: null, installPermission: 'allowed', confirmationAvailable: false,
  installerStatus: null,
};

function catalog(source: 'client' | 'kernel', scope: MobileReleaseChannel, assetId = '56'): MobileReleaseCatalog {
  const kernel = source === 'kernel';
  const version = kernel ? '1.2.0' : scenario === 'current' ? installed :
    scenario === 'long' ? `1.1.0+${'longversion'.repeat(17)}` : '1.1.0';
  const tagName = `v${version}`;
  const responseStatus = scenario === 'validated-304' ? 304 : 200;
  const root = `https://github.com/zerodenet/${kernel ? 'core' : 'znet-sink'}/releases`;
  return {
    source, channel: scope, platform: 'android', requestId: `fixture-${++nextCheck}`,
    checkedAtUnixMs: String(Date.now() - (scenario === 'expired' ? 7 * 60 * 60_000 : 0)),
    targetStatus: kernel ? 'android-kernel-plugin' : scenario === 'unsupported' ? 'installation-not-adapted' : 'android-system-installer',
    targetReason: 'Fixture', responseStatus, reusedValidatedCache: responseStatus === 304, catalogLimit: 30,
    releases: [{
      version, tagName, channel: scope, releaseUrl: `${root}/tag/${tagName}`, notes: null,
      notesTruncated: false, publishedAt: null,
      kernelChannel: kernel ? ({ stable: 'stable', preview: 'beta', test: 'nightly' } as const)[scope] : null,
      androidAssets: kernel || scenario === 'no-compatible-apk' ? [] : [{
        assetId, name: 'app-universal.apk', url: `${root}/download/${tagName}/app-universal.apk`,
        sha256: (assetId === '56' ? 'a' : 'b').repeat(64), sizeBytes: '67108864',
      }],
    }],
  };
}

const schedule: ReleaseScheduleSnapshot = {
  hostSessionId: 'fixture', revision: '1', foreground: true, checking: false, enabled: true,
  clientChannel: channel, lastAttemptedAtUnixMs: null, lastSuccessAtUnixMs: null, nextDueAtUnixMs: null,
  retryAtUnixMs: null, outcome: 'idle', reason: null, storageError: false, cachedCatalog: null,
  cacheCurrent: false, preferenceOperation: null, foregroundScheduling: 'native-lifecycle', backgroundScheduling: 'not-adapted',
};
const calls: { command: string; args: Record<string, unknown> }[] = [];
function publishCache(assetId = '56', current = true, clientChannel = channel) {
  channel = clientChannel;
  schedule.clientChannel = channel;
  schedule.cachedCatalog = catalog('client', channel, assetId);
  schedule.cacheCurrent = current;
  schedule.revision = String(Number(schedule.revision) + 1);
  window.dispatchEvent(new CustomEvent('mobile-release:schedule-updated'));
}
if (scenario === 'auto') publishCache();

const harness = { calls, publishCache, patchUpdate: (patch: Partial<AndroidUpdateSnapshot>) => Object.assign(snapshot, patch) };
declare global { interface Window { androidUpdateFixture: typeof harness } }
window.androidUpdateFixture = harness;
Object.assign(window, { __TAURI_INTERNALS__: {
  invoke: async (command: string, args: Record<string, unknown> = {}) => {
    calls.push({ command, args });
    switch (command) {
      case 'plugin:app|version': return installed;
      case 'gui_mobile_platform_snapshot': return { platform: 'android', mobile: true };
      case 'mobile_app_update_status': return { ...snapshot };
      case 'mobile_release_preferences': return {
        preferences: { clientAutoCheck: true, clientChannel: channel, kernelChannel: channel },
        expectedRevision: schedule.revision, schedulerState: 'native-foreground', operation: null,
      };
      case 'mobile_release_schedule': return structuredClone(schedule);
      case 'mobile_release_catalog': {
        const source = args.source as 'client' | 'kernel';
        if (source === 'client' && scenario === 'error') throw Error('fixture network error');
        const result = catalog(source, args.channel as MobileReleaseChannel);
        if (source === 'client') {
          schedule.cachedCatalog = result;
          schedule.cacheCurrent = true;
          schedule.revision = String(Number(schedule.revision) + 1);
        }
        return result;
      }
      case 'mobile_app_update_download':
        Object.assign(snapshot, { state: 'queued', operationId: args.operationId, sizeBytes: '67108864' });
        return { ...snapshot };
      default: throw Error(`Unexpected fixture command: ${command}`);
    }
  },
} });

const { default: ClientUpdateView } = await import('$lib/components/mobile-v2/settings/ClientUpdateView.svelte');
mount(ClientUpdateView, { target: document.getElementById('app')! });
