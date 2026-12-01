export const ONBOARDING_STORAGE_KEY = 'znet-onboarding-version';
export const CURRENT_ONBOARDING_VERSION = '2';

const LEGACY_RESET_STORAGE_KEY = 'znet-reset';

export interface OnboardingStorage {
  getItem(key: string): string | null;
  setItem(key: string, value: string): void;
  removeItem(key: string): void;
}

export function isOnboardingRequired(storage: OnboardingStorage): boolean {
  if (storage.getItem(LEGACY_RESET_STORAGE_KEY) === '1') {
    storage.removeItem(LEGACY_RESET_STORAGE_KEY);
    storage.removeItem(ONBOARDING_STORAGE_KEY);
    return true;
  }

  return storage.getItem(ONBOARDING_STORAGE_KEY) !== CURRENT_ONBOARDING_VERSION;
}

export function completeOnboarding(storage: OnboardingStorage): void {
  storage.setItem(ONBOARDING_STORAGE_KEY, CURRENT_ONBOARDING_VERSION);
}

export function resetOnboarding(storage: OnboardingStorage): void {
  storage.removeItem(ONBOARDING_STORAGE_KEY);
}

/** Missing WebView state alone must not replay onboarding during an upgrade. */
export function shouldStartDesktopGuide(
  required: boolean, mode: 'lite' | 'pro', knownEntryCount: number | null,
): boolean {
  return required && mode === 'lite' && knownEntryCount === 0;
}

export type DesktopGuideStep = 'read' | 'add' | 'activate' | 'kernel' | 'connect' | 'done';

export function desktopGuideStep(input: {
  entryCount: number | null; active: boolean; kernel: boolean | null; connected: boolean;
}): DesktopGuideStep {
  if (input.entryCount === null) return 'read';
  if (!input.active) return input.entryCount === 0 ? 'add' : 'activate';
  if (input.connected) return 'done';
  if (input.kernel === null) return 'read';
  return input.kernel ? 'connect' : 'kernel';
}
