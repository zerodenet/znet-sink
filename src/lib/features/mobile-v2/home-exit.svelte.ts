import { browser } from '$app/environment';
import { guiManagedExitProbe, type NetworkProbeResult } from '$lib/services/core';

const ENABLED = 'zero.mobile.homeExit.enabled';
const MASKED = 'zero.mobile.homeExit.masked';

function readFlag(key: string, fallback: boolean) {
	if (!browser) return fallback;
	try {
		const value = localStorage.getItem(key);
		return value === null ? fallback : value === 'true';
	} catch { return fallback; }
}

function remember(key: string, value: boolean) {
	try { localStorage.setItem(key, String(value)); } catch { /* Session only. */ }
}

class HomeExit {
	enabled = $state(readFlag(ENABLED, true));
	masked = $state(readFlag(MASKED, false));
	private sample?: { key: string; expires: number; request: Promise<NetworkProbeResult> };

	setEnabled(value: boolean) {
		this.enabled = value;
		if (!value) this.sample = undefined;
		remember(ENABLED, value);
	}

	toggleMask() {
		this.masked = !this.masked;
		remember(MASKED, this.masked);
	}

	// Coalesce remounts without persisting addresses or reusing a different route.
	read(key: string) {
		if (this.sample?.key === key && this.sample.expires > Date.now()) return this.sample.request;
		const request = guiManagedExitProbe();
		this.sample = { key, expires: Date.now() + 60_000, request };
		return request;
	}
}

export const homeExit = new HomeExit();
