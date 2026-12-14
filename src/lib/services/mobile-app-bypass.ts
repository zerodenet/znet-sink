import { invoke } from '@tauri-apps/api/core';
import type { AppTunConfig } from '$lib/types/app-config';

export type AppBypassMode = 'all' | 'direct' | 'proxy';
export type NativeAppBypassMode = 'all' | 'blacklist' | 'whitelist';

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

export interface MobileAppBypassApplyResult {
  applied: boolean;
  tunRunning: boolean;
  status: MobileAppBypassSaveStatus;
  message: string;
}

export type AppBypassChoice = Exclude<AppBypassMode, 'all'>;

export interface AppBypassModeOption {
  value: AppBypassChoice;
  label: string;
  description: string;
}

export const APP_BYPASS_MODE_OPTIONS: readonly AppBypassModeOption[] = [
  {
    value: 'direct',
    label: '选中直连',
    description: '选中的应用直连，其余应用按当前策略分流。',
  },
  {
    value: 'proxy',
    label: '选中代理',
    description: '仅选中的应用按当前策略分流，其余应用直连。',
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

export function isAppBypassChoice(value: string): value is AppBypassChoice {
  return value === 'direct' || value === 'proxy';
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

export function toNativeAppBypassMode(mode: AppBypassMode): NativeAppBypassMode {
  if (mode === 'direct') return 'blacklist';
  if (mode === 'proxy') return 'whitelist';
  return 'all';
}

export function fromNativeAppBypassMode(raw: string | null | undefined): AppBypassMode {
  const normalized = raw?.trim().toLowerCase();
  if (normalized === 'blacklist' || normalized === 'direct') return 'direct';
  if (normalized === 'whitelist' || normalized === 'proxy') return 'proxy';
  return 'all';
}

export function formatAppBypassSummary(mode: AppBypassMode, selectedCount: number): string {
  const count = Math.max(0, Math.floor(selectedCount));
  if (mode === 'all' || (mode === 'direct' && !count)) return '默认分流';
  if (mode === 'direct') return `直连 · ${count} 个`;
  return count ? `经过代理 · ${count} 个` : '未生效';
}

export function formatAppBypassSubtitle(mode: AppBypassMode, selectedCount: number): string {
  const count = Math.max(0, Math.floor(selectedCount));
  if (mode === 'direct') {
    return count > 0 ? `${count} 个应用直连绕过代理` : '遵循当前分流策略';
  }
  if (mode === 'proxy') {
    return count > 0 ? `仅 ${count} 个已选应用经过代理` : '请至少选择 1 个应用';
  }
  return '遵循当前分流策略';
}

export function formatAppBypassCaptureScope(mode: AppBypassMode, selectedCount: number): string {
  const count = Math.max(0, Math.floor(selectedCount));
  if (mode === 'proxy') {
    return count > 0 ? `仅代理已选 ${count} 个应用` : '未选择代理应用';
  }
  if (mode === 'direct') {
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

interface RawNativeAppBypassConfig {
  mode?: string;
  packages?: string[];
}

interface RawNativeAppBypassSaveResult {
  config?: RawNativeAppBypassConfig;
  applied?: boolean;
  tunRunning?: boolean;
  status?: MobileAppBypassSaveStatus;
  message?: string | null;
}

export function readAppBypassSelection(tun: AppTunConfig): MobileAppBypassConfig {
  const mode = fromNativeAppBypassMode(tun.appBypassMode);
  return {
    mode,
    packages: mode === 'all' ? [] : normalizeAndroidPackages(tun.appBypassPackages),
  };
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

export async function getMobileAppBypassConfig(): Promise<MobileAppBypassConfig> {
  const raw = await invoke<RawNativeAppBypassConfig>('mobile_get_app_bypass_config');
  return {
    mode: fromNativeAppBypassMode(raw?.mode),
    packages: normalizeAndroidPackages(Array.isArray(raw?.packages) ? raw.packages : []),
  };
}

export async function saveMobileAppBypassConfig(
  mode: AppBypassMode,
  packages: readonly string[],
  applyIfRunning = false,
): Promise<MobileAppBypassSaveResult> {
  const cleanPackages = normalizeAndroidPackages(packages);
  const raw = await invoke<RawNativeAppBypassSaveResult>('mobile_save_app_bypass_config', {
    mode: toNativeAppBypassMode(mode),
    packages: cleanPackages,
    applyIfRunning,
  });
  return {
    config: {
      mode: fromNativeAppBypassMode(raw?.config?.mode ?? mode),
      packages: normalizeAndroidPackages(
        Array.isArray(raw?.config?.packages) ? raw.config.packages : cleanPackages,
      ),
    },
    applied: Boolean(raw?.applied),
    tunRunning: Boolean(raw?.tunRunning),
    status: raw?.status ?? 'saved_pending_tun',
    message: typeof raw?.message === 'string' ? raw.message : null,
  };
}

export async function applyMobileAppBypassRules(): Promise<MobileAppBypassApplyResult> {
  const raw = await invoke<MobileAppBypassApplyResult>('mobile_apply_app_bypass_rules');
  return {
    applied: Boolean(raw?.applied),
    tunRunning: Boolean(raw?.tunRunning),
    status: raw?.status ?? 'saved_pending_tun',
    message:
      typeof raw?.message === 'string' && raw.message.trim().length > 0
        ? raw.message.trim()
        : raw?.applied
          ? '已应用分应用规则'
          : '已保存，开启 TUN 后生效',
  };
}
