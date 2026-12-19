import type { KernelVersionDetect } from '$lib/types/kernel-version';

export type AndroidKernelProbe =
  | { state: 'installed'; version: string }
  | { state: 'load-failed' | 'version-unavailable' | 'unknown'; version: null };

// Inspect the JNI library loaded in the VPN process independently of VPN health.
export async function inspectAndroidKernel(
  detect: () => Promise<KernelVersionDetect>,
): Promise<AndroidKernelProbe> {
  const unknown = { state: 'unknown', version: null } as const;
  try {
    const receipt = await detect();
    if (receipt.source !== 'bundled' && !/^plugin:org\.zerodenet\.znetsink\.kernel(?:\.debug)?$/.test(receipt.source)) return unknown;
    if (receipt.executableExists && !receipt.executablePath?.endsWith('/libznet_mobile_runtime.so')) return unknown;
    if (receipt.executableExists === false && receipt.version == null) {
      return { state: 'load-failed', version: null };
    }
    if (receipt.executableExists !== true) return unknown;
    const version = receipt.version?.trim();
    if (!version) return { state: 'version-unavailable', version: null };
    if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$/.test(version)) return unknown;
    return { state: 'installed', version };
  } catch {
    return unknown;
  }
}

export const kernelProbeLabel = {
  installed: '已安装',
  'load-failed': '加载失败',
  'version-unavailable': '已加载，版本未知',
  unknown: '检测未完成',
};
