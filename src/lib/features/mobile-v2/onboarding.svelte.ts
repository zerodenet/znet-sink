export const ONBOARDING_ENABLED_KEY = 'zero_mobile_v2_onboarding_enabled';

function readOnboardingEnabled(): boolean {
	if (typeof window === 'undefined') return true;
	try {
		const raw = window.localStorage.getItem(ONBOARDING_ENABLED_KEY);
		// Absent on fresh install -> default ON.
		if (raw === null) return true;
		const normalized = raw.trim().toLowerCase();
		if (normalized === 'false' || normalized === '0') return false;
		return true;
	} catch {
		return true;
	}
}

function writeOnboardingEnabled(enabled: boolean): void {
	if (typeof window === 'undefined') return;
	try {
		window.localStorage.setItem(ONBOARDING_ENABLED_KEY, enabled ? 'true' : 'false');
	} catch {
		// Ignore storage quota or private-mode errors safely.
	}
}

/**
 * Resolve whether the first-launch onboarding flow should open automatically.
 *
 * Precedence:
 * 1. `?onboarding=1` -> always show (dev/QA verification)
 * 2. `?onboarding=0` -> always hide (dev/QA bypass)
 * 3. `?demo=1` without `?onboarding=1` -> hide so demo-home screenshots are not blocked
 * 4. Otherwise -> persisted preference (defaults to `true` on first install)
 */
export function shouldAutoShowOnboarding(search?: string): boolean {
	const rawSearch =
		search !== undefined
			? search
			: typeof window !== 'undefined'
				? window.location.search
				: '';

	if (rawSearch) {
		const params = new URLSearchParams(rawSearch);
		const onboardingParam = params.get('onboarding');
		if (onboardingParam === '1') return true;
		if (onboardingParam === '0') return false;
		if (params.get('demo') === '1') return false;
	}

	return getOnboardingEnabled();
}

class MobileOnboardingStore {
	/**
	 * Persisted Settings toggle state ("新手引导").
	 * Defaults to `true` on first install until the user finishes, skips, or switches it off.
	 */
	enabled = $state<boolean>(readOnboardingEnabled());

	/**
	 * Controls whether the full-screen OnboardingView overlay is currently presented.
	 */
	visible = $state<boolean>(false);

	/**
	 * Current zero-based step index (persisted across temporary import pauses).
	 */
	stepIndex = $state<number>(0);

	/**
	 * True while OnboardingView is temporarily suspended so the user can finish
	 * importing a profile in ProfileAddSheet and then automatically resume.
	 */
	pausedForImport = $state<boolean>(false);

	/**
	 * Number of profiles present when onboarding paused for import, used to detect
	 * whether an import actually completed when the sheet closes.
	 */
	profileCountAtPause = $state<number>(0);

	/**
	 * Currently highlighted tour target id (used e.g. by NodesView to ensure the
	 * active profile and first policy group are expanded on step 4/7).
	 */
	activeTarget = $state<string | null>(null);

	/**
	 * Initialize once on app shell mount.
	 */
	init(search?: string): boolean {
		this.enabled = readOnboardingEnabled();
		const autoShow = shouldAutoShowOnboarding(search);
		this.stepIndex = 0;
		this.pausedForImport = false;
		this.profileCountAtPause = 0;
		this.activeTarget = null;
		this.visible = autoShow;
		return autoShow;
	}

	/**
	 * Sync reactive state from storage (for example on storage events or tests).
	 */
	sync(): boolean {
		const current = readOnboardingEnabled();
		this.enabled = current;
		return current;
	}

	/**
	 * Settings Switch handler:
	 * - Turning ON persists `true` and opens OnboardingView immediately so the user can view/replay it.
	 * - Turning OFF persists `false` and closes OnboardingView.
	 */
	setEnabled(next: boolean, options?: { openWhenEnabled?: boolean }): void {
		writeOnboardingEnabled(next);
		this.enabled = next;
		if (next) {
			if (options?.openWhenEnabled ?? true) {
				this.stepIndex = 0;
				this.pausedForImport = false;
				this.visible = true;
			}
		} else {
			this.pausedForImport = false;
			this.activeTarget = null;
			this.visible = false;
		}
	}

	/**
	 * Temporarily suspend onboarding while the user opens ProfileAddSheet from step 1
	 * or preview step 4, without marking onboarding completed.
	 */
	pauseForImport(currentProfileCount: number): void {
		this.pausedForImport = true;
		this.profileCountAtPause = Math.max(0, currentProfileCount);
		this.activeTarget = null;
		this.visible = false;
	}

	/**
	 * Resume onboarding after ProfileAddSheet closes:
	 * - If profile count increased (import succeeded), auto-advance to step 2 (index 1)
	 *   in the full 7-step interactive tour.
	 * - Otherwise, return to the paused step so the user can continue previewing or skip.
	 */
	resumeAfterImportSheetClosed(newProfileCount: number): {
		resumed: boolean;
		advancedToInteractiveStep2: boolean;
	} {
		if (!this.pausedForImport) {
			return { resumed: false, advancedToInteractiveStep2: false };
		}
		this.pausedForImport = false;
		const imported = newProfileCount > this.profileCountAtPause;
		if (imported) {
			this.stepIndex = 1;
		}
		this.visible = true;
		return { resumed: true, advancedToInteractiveStep2: imported };
	}

	/**
	 * Complete or skip onboarding: persists OFF so subsequent launches go straight to Home.
	 */
	complete(): void {
		writeOnboardingEnabled(false);
		this.enabled = false;
		this.visible = false;
		this.pausedForImport = false;
		this.stepIndex = 0;
		this.activeTarget = null;
	}

	/**
	 * Present the onboarding flow on demand without altering persisted preference.
	 */
	open(): void {
		this.stepIndex = 0;
		this.pausedForImport = false;
		this.visible = true;
	}

	/**
	 * Dismiss the onboarding overlay without altering persisted preference.
	 */
	close(): void {
		this.pausedForImport = false;
		this.activeTarget = null;
		this.visible = false;
	}
}

export const mobileOnboarding = new MobileOnboardingStore();

/**
 * Read whether the onboarding switch is enabled (defaults to `true` on first install).
 */
export function getOnboardingEnabled(): boolean {
	return readOnboardingEnabled();
}

/**
 * Persist the onboarding switch preference and keep the reactive store in sync.
 */
export function setOnboardingEnabled(enabled: boolean): void {
	writeOnboardingEnabled(enabled);
	mobileOnboarding.enabled = enabled;
	if (!enabled) {
		mobileOnboarding.visible = false;
	}
}

/**
 * Convenience helpers matching first-launch completion terminology.
 */
export function isOnboardingDone(): boolean {
	return !getOnboardingEnabled();
}

export function markOnboardingDone(): void {
	mobileOnboarding.complete();
}

export function resetOnboarding(): void {
	setOnboardingEnabled(true);
}
