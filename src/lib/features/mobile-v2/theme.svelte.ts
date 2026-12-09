import {
	getMobileSystemIntegrationStatus,
	setMobileSystemBarStyle,
} from '$lib/features/mobile/runtime';

export type MobileThemePref = 'system' | 'light' | 'dark' | 'orange' | 'pink' | 'lavender' | 'mint' | 'peach';
export type ResolvedMobileTheme = 'light' | 'dark' | 'orange' | 'pink' | 'lavender' | 'mint' | 'peach';

export interface MobileSystemBarStyle {
	dark: boolean;
	barColor: string;
	navBarColor: string;
}

export const MOBILE_THEME_STORAGE_KEY = 'zero.mobile.theme';

export const MOBILE_THEME_BAR_STYLES: Record<ResolvedMobileTheme, MobileSystemBarStyle> = {
	light: { dark: false, barColor: '#F2F2F7', navBarColor: '#FFFFFF' },
	dark: { dark: true, barColor: '#0A0A0C', navBarColor: '#151518' },
	orange: { dark: false, barColor: '#F3EFEA', navBarColor: '#FFFFFF' },
	pink: { dark: false, barColor: '#FBF1F4', navBarColor: '#FFFFFF' },
	lavender: { dark: false, barColor: '#F1EEF9', navBarColor: '#FFFFFF' },
	mint: { dark: false, barColor: '#E3F3EC', navBarColor: '#F8FCFA' },
	peach: { dark: false, barColor: '#F6EEF7', navBarColor: '#FCFAFE' },
};

export function isMobileThemePref(value: unknown): value is MobileThemePref {
	return (
		value === 'system' ||
		value === 'light' ||
		value === 'dark' ||
		value === 'orange' ||
		value === 'pink' ||
		value === 'lavender' ||
		value === 'mint' ||
		value === 'peach'
	);
}

export function resolveMobileTheme(
	pref: MobileThemePref,
	systemPrefersDark: boolean,
): ResolvedMobileTheme {
	if (pref === 'system') {
		return systemPrefersDark ? 'dark' : 'light';
	}
	return pref;
}

export function getMobileSystemBarStyle(resolved: ResolvedMobileTheme): MobileSystemBarStyle {
	return MOBILE_THEME_BAR_STYLES[resolved] ?? MOBILE_THEME_BAR_STYLES.light;
}

export function getMobileThemeLabel(pref: MobileThemePref): string {
	switch (pref) {
		case 'system':
			return '跟随系统';
		case 'dark':
			return '深色';
		case 'orange':
			return '暖橙';
		case 'pink':
			return '樱粉';
		case 'lavender':
			return '雾紫';
		case 'mint':
			return '青绿';
		case 'peach':
			return '桃紫';
		case 'light':
		default:
			return '浅色';
	}
}

export function getMobileThemeHelper(
	pref: MobileThemePref,
	resolved: ResolvedMobileTheme,
): string {
	switch (pref) {
		case 'system':
			return resolved === 'dark' ? '跟随系统 · 当前深色' : '跟随系统 · 当前浅色';
		case 'dark':
			return '深色外观 · 低眩光深曜石表面，适合夜间阅读';
		case 'orange':
			return '暖橙外观 · 温润纸感底色与高对比暖橙强调';
		case 'pink':
			return '樱粉外观 · 柔雾樱粉底色与高对比玫瑰粉强调';
		case 'lavender':
			return '雾紫外观 · 柔雾薰衣草底色与杏桃暖调，深鸢尾紫强调';
		case 'mint':
			return '青绿外观 · 柔和薄荷绿与暖桃光晕，深绿强调';
		case 'peach':
			return '桃紫外观 · 蜜桃与浅薰衣草粉彩底色，亮蓝强调';
		case 'light':
		default:
			return '浅色外观 · 明亮通透，适合日间使用';
	}
}

export function readNativeSystemDarkMode(status: unknown): boolean | null {
	if (!status || typeof status !== 'object') return null;
	const value = (status as { systemDarkMode?: unknown }).systemDarkMode;
	return typeof value === 'boolean' ? value : null;
}

export function readSystemThemeEventDark(event: unknown): boolean | null {
	if (!event || typeof event !== 'object') return null;
	const detail = (event as { detail?: unknown }).detail;
	if (!detail || typeof detail !== 'object') return null;
	const dark = (detail as { dark?: unknown }).dark;
	return typeof dark === 'boolean' ? dark : null;
}

function readStoredMobileThemePref(): MobileThemePref {
	if (typeof window === 'undefined') return 'light';
	try {
		const raw = window.localStorage.getItem(MOBILE_THEME_STORAGE_KEY);
		return isMobileThemePref(raw) ? raw : 'light';
	} catch {
		return 'light';
	}
}

function writeStoredMobileThemePref(pref: MobileThemePref): void {
	if (typeof window === 'undefined') return;
	try {
		window.localStorage.setItem(MOBILE_THEME_STORAGE_KEY, pref);
	} catch {
		// Ignore storage quota or private-mode errors safely.
	}
}

function readSystemPrefersDark(): boolean {
	if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false;
	try {
		return window.matchMedia('(prefers-color-scheme: dark)').matches;
	} catch {
		return false;
	}
}

function prefersReducedMotion(): boolean {
	if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return false;
	try {
		return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
	} catch {
		return false;
	}
}

class MobileThemeStore {
	pref = $state<MobileThemePref>(readStoredMobileThemePref());
	systemDark = $state<boolean>(readSystemPrefersDark());
	resolved = $derived<ResolvedMobileTheme>(resolveMobileTheme(this.pref, this.systemDark));
	label = $derived<string>(getMobileThemeLabel(this.pref));
	helper = $derived<string>(getMobileThemeHelper(this.pref, this.resolved));

	private switchingTimer: number | null = null;
	private dockedNavVisible = true;

	private clearSwitchingFlag(): void {
		if (this.switchingTimer !== null && typeof window !== 'undefined') {
			window.clearTimeout(this.switchingTimer);
			this.switchingTimer = null;
		}
		if (typeof document !== 'undefined') {
			delete document.documentElement.dataset.mobileThemeSwitching;
		}
	}

	private applyDomTheme(resolved: ResolvedMobileTheme): void {
		if (typeof document === 'undefined') return;
		document.documentElement.dataset.mobileTheme = resolved;
	}

	private syncSystemBar(resolved: ResolvedMobileTheme): void {
		const { dark, barColor, navBarColor } = getMobileSystemBarStyle(resolved);
		const effectiveNavBarColor = this.dockedNavVisible ? navBarColor : barColor;
		void setMobileSystemBarStyle(dark, barColor, effectiveNavBarColor).catch(() => {});
	}

	setDockedNavVisible(visible: boolean): void {
		if (this.dockedNavVisible === visible) return;
		this.dockedNavVisible = visible;
		this.syncSystemBar(this.resolved);
	}

	syncSystemBars(useDockedNavColor?: boolean): void {
		if (typeof useDockedNavColor === 'boolean') {
			this.dockedNavVisible = useDockedNavColor;
		}
		this.syncSystemBar(this.resolved);
	}

	private applyWithTransition(resolved: ResolvedMobileTheme, animate: boolean): void {
		if (typeof document === 'undefined') return;
		if (!animate || prefersReducedMotion()) {
			this.clearSwitchingFlag();
			this.applyDomTheme(resolved);
			return;
		}

		const docWithTransition = document as Document & {
			startViewTransition?: (cb: () => void) => unknown;
		};
		if (typeof docWithTransition.startViewTransition === 'function') {
			this.clearSwitchingFlag();
			try {
				docWithTransition.startViewTransition(() => {
					this.applyDomTheme(resolved);
				});
				return;
			} catch {
				// Fall through to CSS transition fallback if View Transitions fail.
			}
		}

		this.clearSwitchingFlag();
		document.documentElement.dataset.mobileThemeSwitching = '';
		this.applyDomTheme(resolved);
		if (typeof window !== 'undefined') {
			this.switchingTimer = window.setTimeout(() => {
				this.switchingTimer = null;
				if (typeof document !== 'undefined') {
					delete document.documentElement.dataset.mobileThemeSwitching;
				}
			}, 200);
		}
	}

	init(): () => void {
		this.pref = readStoredMobileThemePref();
		this.systemDark = readSystemPrefersDark();
		const initialResolved = this.resolved;
		this.applyDomTheme(initialResolved);
		this.syncSystemBar(initialResolved);

		let disposed = false;
		const applySystemDarkChange = (nextDark: boolean, animate: boolean) => {
			if (disposed || this.systemDark === nextDark) return;
			const prevResolved = this.resolved;
			this.systemDark = nextDark;
			if (this.pref === 'system') {
				const nextResolved = this.resolved;
				this.applyWithTransition(nextResolved, animate && prevResolved !== nextResolved);
				this.syncSystemBar(nextResolved);
			}
		};

		let mediaQuery: MediaQueryList | null = null;
		const onMediaChange = (event: MediaQueryListEvent) => {
			applySystemDarkChange(event.matches, true);
		};

		const onNativeSystemThemeChange = (event: Event) => {
			const dark = readSystemThemeEventDark(event);
			if (dark !== null) {
				applySystemDarkChange(dark, true);
			}
		};

		if (typeof window !== 'undefined') {
			window.addEventListener('mobile:system-theme-change', onNativeSystemThemeChange);
			if (typeof window.matchMedia === 'function') {
				try {
					mediaQuery = window.matchMedia('(prefers-color-scheme: dark)');
					if (typeof mediaQuery.addEventListener === 'function') {
						mediaQuery.addEventListener('change', onMediaChange);
					} else if (typeof mediaQuery.addListener === 'function') {
						mediaQuery.addListener(onMediaChange);
					}
				} catch {
					mediaQuery = null;
				}
			}
		}

		// Sync initial Android Configuration.uiMode night mode from native host status when available.
		void getMobileSystemIntegrationStatus()
			.then((status) => {
				const nativeDark = readNativeSystemDarkMode(status);
				if (nativeDark !== null) {
					applySystemDarkChange(nativeDark, false);
				}
			})
			.catch(() => {});

		return () => {
			disposed = true;
			this.clearSwitchingFlag();
			if (typeof window !== 'undefined') {
				window.removeEventListener('mobile:system-theme-change', onNativeSystemThemeChange);
			}
			if (mediaQuery) {
				if (typeof mediaQuery.removeEventListener === 'function') {
					mediaQuery.removeEventListener('change', onMediaChange);
				} else if (typeof mediaQuery.removeListener === 'function') {
					mediaQuery.removeListener(onMediaChange);
				}
			}
			if (typeof document !== 'undefined') {
				delete document.documentElement.dataset.mobileTheme;
			}
		};
	}

	setPref(next: MobileThemePref): void {
		if (!isMobileThemePref(next)) return;
		const prevResolved = this.resolved;
		writeStoredMobileThemePref(next);
		this.pref = next;
		const nextResolved = this.resolved;
		this.applyWithTransition(nextResolved, prevResolved !== nextResolved);
		this.syncSystemBar(nextResolved);
	}
}

export const mobileTheme = new MobileThemeStore();
