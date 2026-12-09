import { invoke } from '@tauri-apps/api/core';

export type MobileRuntimePermission = 'camera' | 'notifications';

export type MobilePermissionStatus =
  | 'granted'
  | 'prompt'
  | 'denied'
  | 'permanently_denied'
  | 'unsupported';

export interface MobilePermissionResult {
  permission: MobileRuntimePermission;
  status: MobilePermissionStatus;
  canAskAgain: boolean;
  reason?: string | null;
}

export type MobileAppSettingsTarget = 'app_details' | 'notifications' | 'unknown_sources';

export interface OpenAppSettingsResult {
  opened: boolean;
  target: MobileAppSettingsTarget;
}

export type CameraPermissionOutcome =
  | { action: 'proceed' }
  | { action: 'denied'; message: string }
  | { action: 'permanently_denied'; message: string };

export type InstallPermissionReturnOutcome =
  | { status: 'granted'; message: string }
  | { status: 'still_blocked'; message: string }
  | { status: 'none' };

const VALID_STATUSES: ReadonlySet<string> = new Set([
  'granted',
  'prompt',
  'denied',
  'permanently_denied',
  'unsupported',
]);

function hasTauriRuntime(): boolean {
  return (
    typeof window !== 'undefined' &&
    Boolean((window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__)
  );
}

function normalizePermissionResult(
  permission: MobileRuntimePermission,
  raw: unknown,
): MobilePermissionResult {
  if (!raw || typeof raw !== 'object') {
    return { permission, status: 'unsupported', canAskAgain: false };
  }
  const candidate = raw as {
    status?: unknown;
    canAskAgain?: unknown;
    reason?: unknown;
  };
  const status =
    typeof candidate.status === 'string' && VALID_STATUSES.has(candidate.status)
      ? (candidate.status as MobilePermissionStatus)
      : 'unsupported';
  return {
    permission,
    status,
    canAskAgain:
      typeof candidate.canAskAgain === 'boolean'
        ? candidate.canAskAgain
        : status === 'prompt' || status === 'denied',
    reason: typeof candidate.reason === 'string' ? candidate.reason : null,
  };
}

/** Check Android runtime permission status without prompting the user. */
export async function checkRuntimePermission(
  permission: MobileRuntimePermission,
): Promise<MobilePermissionResult> {
  if (!hasTauriRuntime()) {
    return { permission, status: 'unsupported', canAskAgain: false };
  }
  try {
    const response = await invoke<MobilePermissionResult>('mobile_check_runtime_permission', {
      permission,
    });
    return normalizePermissionResult(permission, response);
  } catch {
    return { permission, status: 'unsupported', canAskAgain: false };
  }
}

/** Actively request an Android runtime permission through the OS Activity dialog. */
export async function requestRuntimePermission(
  permission: MobileRuntimePermission,
): Promise<MobilePermissionResult> {
  if (!hasTauriRuntime()) {
    return { permission, status: 'unsupported', canAskAgain: false };
  }
  try {
    const response = await invoke<MobilePermissionResult>('mobile_request_runtime_permission', {
      permission,
    });
    return normalizePermissionResult(permission, response);
  } catch {
    return { permission, status: 'denied', canAskAgain: true, reason: 'permission-request-failed' };
  }
}

/** Open the app's Android system settings screen (app details, notifications, or unknown sources). */
export async function openAppSettings(
  target: MobileAppSettingsTarget = 'app_details',
): Promise<OpenAppSettingsResult> {
  if (!hasTauriRuntime()) {
    return { opened: false, target };
  }
  const response = await invoke<OpenAppSettingsResult>('mobile_open_app_settings', { target });
  return {
    opened: Boolean(response?.opened),
    target: (response?.target as MobileAppSettingsTarget) ?? target,
  };
}

/** Map a native camera permission result into the QR scanner UI flow. */
export function resolveCameraPermissionOutcome(
  result: MobilePermissionResult,
): CameraPermissionOutcome {
  if (result.status === 'granted' || result.status === 'unsupported') {
    return { action: 'proceed' };
  }
  if (result.status === 'permanently_denied') {
    return {
      action: 'permanently_denied',
      message: '相机权限已被系统禁止，请前往系统设置开启相机权限，或从相册选择二维码。',
    };
  }
  return {
    action: 'denied',
    message: '相机权限被拒绝，请重新授权或从相册选择二维码。',
  };
}

/** Evaluate install permission status after returning from Android unknown-sources settings. */
export function resolveInstallPermissionReturnOutcome(
  snapshot: { state: string; installPermission: 'allowed' | 'blocked' | 'system-confirmation' } | null,
): InstallPermissionReturnOutcome {
  if (!snapshot || snapshot.state !== 'ready') {
    return { status: 'none' };
  }
  if (snapshot.installPermission === 'blocked') {
    return {
      status: 'still_blocked',
      message: '系统仍未开启「安装未知应用」权限，请再次前往系统设置允许后安装。',
    };
  }
  return {
    status: 'granted',
    message: '已允许安装更新，请点击「立即安装」继续',
  };
}
