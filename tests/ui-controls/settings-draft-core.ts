// Scoped deterministic IO fixtures. These never invoke Tauri, DNS or a kernel.
export * from './config';
import * as base from './config';
import type { AppConfig, AppConfigPatch } from '../../src/lib/types/app-config';
import type { ApplyOutcome } from '../../src/lib/types/domain';

const enabled = () => new URLSearchParams(location.search).get('fixture') === 'settings-drafts';
interface Controls {
  reads: number;
  writes: number;
  holdWrites: boolean;
  failWrites: boolean;
  releaseWrite: () => void;
}
let appConfigState: AppConfig | null = null;
let finishWrite: (() => void) | null = null;
const controls: Controls = {
  reads: 0,
  writes: 0,
  holdWrites: false,
  failWrites: false,
  releaseWrite() {
    const finish = finishWrite;
    finishWrite = null;
    finish?.();
  },
};
if (enabled()) Object.assign(window, { settingsDraftFixture: controls });

export async function getAppConfig(): Promise<AppConfig> {
  if (!enabled()) return (await base.getAppConfig()) as AppConfig;
  controls.reads++;
  appConfigState ??= (await base.getAppConfig()) as AppConfig;
  return structuredClone(appConfigState);
}

export async function updateAppConfig(patch: AppConfigPatch): Promise<AppConfig> {
  const [updated] = await updateAppConfigWithOutcome(patch);
  return updated;
}

export async function updateAppConfigWithOutcome(
  patch: AppConfigPatch,
): Promise<[AppConfig, ApplyOutcome | null]> {
  if (!enabled()) {
    const updated = (await base.updateAppConfig(patch)) as AppConfig;
    const panel = new URLSearchParams(location.search).get('panel');
    const outcome = ['tun', 'endpoint', 'url-test'].includes(panel ?? '')
      ? ({ status: 'succeeded' } as unknown as ApplyOutcome)
      : null;
    return [updated, outcome];
  }
  controls.writes++;
  if (controls.holdWrites) await new Promise<void>((resolve) => { finishWrite = resolve; });
  if (controls.failWrites) throw { code: 'unconfirmed', message: '原设置提交结果未确认；草稿保留，不自动重放' };
  const current = await getAppConfig();
  appConfigState = {
    ...current,
    ...(patch.dns ? { dns: patch.dns } : {}),
    ...(patch.dnsCustomized !== undefined ? { dnsCustomized: patch.dnsCustomized } : {}),
    ...(patch.core ? { core: { ...current.core, ...patch.core, urlTest: { ...current.core.urlTest, ...(patch.core.urlTest ?? {}) } } } : {}),
    ...(patch.systemProxy
      ? {
          systemProxy: {
            ...current.systemProxy,
            ...patch.systemProxy,
            localProxy: { ...current.systemProxy.localProxy, ...(patch.systemProxy.localProxy ?? {}) },
            tun: { ...current.systemProxy.tun, ...(patch.systemProxy.tun ?? {}) },
          },
        }
      : {}),
  } as AppConfig;
  return [structuredClone(appConfigState), null];
}

export { clearDebugFrames, setDebugCapture } from '../../src/lib/services/core';
export { getAppBuildInfo } from './config';
export async function getGuiTrafficStats() {
  return {
    uploadBytesPerSec: 0,
    downloadBytesPerSec: 0,
    totalUploadBytes: 0,
    totalDownloadBytes: 0,
    connectionCount: 0,
    sampledAtUnixMs: Date.now(),
    stable: true,
  };
}

export async function getGuiProxyModeStatus() {
  return { currentMode: 'rule' };
}

export async function getGuiTunStatus() {
  return { enabled: false, state: 'stopped' };
}
