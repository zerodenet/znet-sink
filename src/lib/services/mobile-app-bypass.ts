import { invoke } from '@tauri-apps/api/core';

import type { AppTunConfig } from '$lib/types/app-config';

export type AppBypassMode = AppTunConfig['appBypassMode'];

export interface InstalledAndroidApp {
  packageName: string;
  label: string;
  isSystem: boolean;
  iconDataUrl: string | null;
}

export interface MobileAppBypassConfig {
  mode: AppBypassMode;
  packages: string[];
}

export type MobileAppBypassSaveStatus =
  | 'applied'
  | 'saved_pending_apply'
  | 'saved_pending_tun'
  | 'requires_selection';

export interface MobileAppBypassSaveResult {
  config: MobileAppBypassConfig;
  applied: boolean;
  tunRunning: boolean;
  status: MobileAppBypassSaveStatus;
  message: string | null;
}

export interface AppBypassModeOption {
  value: AppBypassMode;
  label: string;
  description: string;
}

export const APP_BYPASS_MODE_OPTIONS: readonly AppBypassModeOption[] = [
  {
    value: 'all',
    label: '全部',
    description: '所有应用流量均经过代理。',
  },
  {
    value: 'blacklist',
    label: '直连',
    description: '以下选中的应用直连绕过代理，其余应用经过代理。',
  },
  {
    value: 'whitelist',
    label: '经过代理',
    description: '仅以下选中的应用经过代理，其余应用直连。',
  },
] as const;

const PACKAGE_NAME_RE = /^[A-Za-z][A-Za-z0-9_]*(\.[A-Za-z][A-Za-z0-9_]*)+$/;

const FALLBACK_TILE_COLORS = [
  '#007AFF',
  '#34C759',
  '#FF9500',
  '#AF52DE',
  '#FF2D55',
  '#5856D6',
  '#00A8B5',
  '#FF6B35',
] as const;

export function isAppBypassMode(value: string): value is AppBypassMode {
  return value === 'all' || value === 'blacklist' || value === 'whitelist';
}

export function isValidAndroidPackageName(raw: string): boolean {
  const trimmed = raw.trim();
  return trimmed.length >= 3 && trimmed.length <= 192 && PACKAGE_NAME_RE.test(trimmed);
}

export function normalizeAndroidPackages(packages: readonly string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of packages) {
    const trimmed = typeof raw === 'string' ? raw.trim() : '';
    if (!trimmed || !isValidAndroidPackageName(trimmed) || seen.has(trimmed)) continue;
    seen.add(trimmed);
    out.push(trimmed);
  }
  return out;
}

export function formatAppBypassModeLabel(mode: AppBypassMode): string {
  switch (mode) {
    case 'blacklist':
      return '直连';
    case 'whitelist':
      return '经过代理';
    default:
      return '全部';
  }
}

export function formatAppBypassModeDescription(mode: AppBypassMode): string {
  switch (mode) {
    case 'blacklist':
      return '以下选中的应用直连绕过代理，其余应用经过代理。';
    case 'whitelist':
      return '仅以下选中的应用经过代理，其余应用直连。';
    default:
      return '所有应用流量均经过代理。';
  }
}

export function formatAppBypassSummary(mode: AppBypassMode, selectedCount: number): string {
  const count = Math.max(0, Math.floor(selectedCount));
  if (mode === 'blacklist') return `直连 · ${count} 个`;
  if (mode === 'whitelist') return `经过代理 · ${count} 个`;
  return '全部';
}

export function formatAppBypassSubtitle(mode: AppBypassMode, selectedCount: number): string {
  const count = Math.max(0, Math.floor(selectedCount));
  if (mode === 'blacklist') {
    return count > 0 ? `${count} 个应用直连绕过代理` : '暂未选择直连绕过应用';
  }
  if (mode === 'whitelist') {
    return count > 0 ? `仅 ${count} 个已选应用经过代理` : '请至少选择 1 个应用';
  }
  return '所有应用流量均经过代理';
}

export function formatAppBypassCaptureScope(mode: AppBypassMode, selectedCount: number): string {
  const count = Math.max(0, Math.floor(selectedCount));
  if (mode === 'whitelist') {
    return count > 0 ? `仅代理已选 ${count} 个应用` : '未选择代理应用';
  }
  if (mode === 'blacklist') {
    return count > 0 ? `全部流量（直连排除 ${count} 个）` : '全部流量';
  }
  return '全部流量';
}

export function computeAppBypassFingerprint(
  mode: AppBypassMode,
  packages: readonly string[],
): string {
  if (mode === 'all') return 'all:';
  const sorted = [...normalizeAndroidPackages(packages)].sort();
  return `${mode}:${sorted.join(',')}`;
}

export function pickAppFallbackVisual(
  label: string,
  packageName: string,
): { glyph: string; color: string } {
  const source = label.trim() || packageName.trim() || '?';
  const firstChar = Array.from(source)[0] ?? '?';
  let hash = 0;
  for (let i = 0; i < packageName.length; i++) {
    hash = (hash * 31 + packageName.charCodeAt(i)) >>> 0;
  }
  return {
    glyph: firstChar.toUpperCase(),
    color: FALLBACK_TILE_COLORS[hash % FALLBACK_TILE_COLORS.length],
  };
}

function selection(mode: unknown, packages: unknown): MobileAppBypassConfig {
  if (typeof mode !== 'string' || !isAppBypassMode(mode) || !Array.isArray(packages) ||
      !packages.every((pkg) => typeof pkg === 'string' && isValidAndroidPackageName(pkg))) {
    throw new Error('无效的分应用代理配置');
  }
  return { mode, packages: normalizeAndroidPackages(packages) };
}

export function readAppBypassSelection(tun: AppTunConfig): MobileAppBypassConfig {
  return selection(tun.appBypassMode, tun.appBypassPackages);
}

export async function listInstalledAndroidApps(
  forceRefresh = false,
): Promise<InstalledAndroidApp[]> {
  const raw = await invoke<InstalledAndroidApp[]>('mobile_list_installed_apps', {
    forceRefresh,
  });
  if (!Array.isArray(raw)) return [];
  return raw
    .filter(
      (item): item is InstalledAndroidApp =>
        Boolean(item) &&
        typeof item.packageName === 'string' &&
        isValidAndroidPackageName(item.packageName),
    )
    .map((item) => ({
      packageName: item.packageName.trim(),
      label:
        typeof item.label === 'string' && item.label.trim().length > 0
          ? item.label.trim()
          : item.packageName.trim(),
      isSystem: Boolean(item.isSystem),
      iconDataUrl:
        typeof item.iconDataUrl === 'string' && item.iconDataUrl.startsWith('data:image/')
          ? item.iconDataUrl
          : null,
    }));
}

export async function saveMobileAppBypassConfig(
  mode: AppBypassMode,
  packages: readonly string[],
  applyIfRunning = false,
): Promise<MobileAppBypassSaveResult> {
  const request = selection(mode, packages);
  const result = await invoke<MobileAppBypassSaveResult>('mobile_save_app_bypass_config', {
    ...request, applyIfRunning,
  });
  const config = selection(result.config?.mode, result.config?.packages);
  if (!['applied', 'saved_pending_apply', 'saved_pending_tun', 'requires_selection'].includes(result.status) ||
      typeof result.tunRunning !== 'boolean' || result.applied !== (result.status === 'applied')) {
    throw new Error('无效的分应用代理保存回执');
  }
  return { ...result, config };
}
