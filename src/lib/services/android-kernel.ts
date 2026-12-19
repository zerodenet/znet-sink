import { invoke } from '@tauri-apps/api/core';
import type { AndroidReleaseAsset, MobileReleaseChannel } from '$lib/types/mobile-release';

export interface KernelStatus {
  source: string;
  version?: string;
  path?: string;
  pid: number;
  warning?: string;
  plugin?: { id: string; version: string; build: string };
}

export const androidKernel = {
  lanAddress: () =>
    invoke<{ address: string }>('mobile_kernel_manager', { action: 'lan-address' }),
  status: (value?: string) =>
    invoke<KernelStatus>('mobile_kernel_manager', { action: value ? 'select' : 'status', value }),
  install: (channel: MobileReleaseChannel, asset: AndroidReleaseAsset) =>
    invoke<{ installer: 'permission' | 'opened' }>('mobile_kernel_manager', {
      action: 'install', value: asset.assetId, expectedSha256: asset.sha256, channel,
    }),
};
