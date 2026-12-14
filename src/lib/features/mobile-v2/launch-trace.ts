/**
 * Zero-I/O in-memory cold-start trace ring buffer for WebView `performance.now()`
 * aligned with Android `SystemClock.elapsedRealtimeNanos()` via midpoint IPC calibration.
 */

export interface LaunchTraceMark {
	stage: string;
	elapsedNs: number;
}

export interface HostLaunchTraceSnapshot {
	launchId: string;
	processStartElapsedNs: number;
	androidNowElapsedNs: number;
	hostOriginElapsedNs: number;
	androidMarks: LaunchTraceMark[];
	hostMarks: LaunchTraceMark[];
}

export interface WebViewLaunchMark {
	stage: string;
	perfNowMs: number;
	estimatedElapsedNs: number | null;
	revision?: number;
	payloadBytes?: number;
}

export interface LaunchTraceState {
	launchId: string;
	clockOffsetNs: number | null;
	processStartElapsedNs: number | null;
	hostSnapshot: HostLaunchTraceSnapshot | null;
	webMarks: WebViewLaunchMark[];
}

const MAX_MARKS = 64;

const state: LaunchTraceState = {
	launchId: 'pending',
	clockOffsetNs: null,
	processStartElapsedNs: null,
	hostSnapshot: null,
	webMarks: [],
};

function publishToGlobal() {
	if (typeof globalThis !== 'undefined') {
		(globalThis as Record<string, unknown>).__ZNET_LAUNCH_TRACE__ = state;
	}
}

export function markWebLaunchStage(
	stage: string,
	extra?: { revision?: number; payloadBytes?: number },
): number {
	const perfNowMs = typeof performance !== 'undefined' ? performance.now() : 0;
	const estimatedElapsedNs =
		state.clockOffsetNs !== null ? Math.round(perfNowMs * 1_000_000 + state.clockOffsetNs) : null;
	while (state.webMarks.length >= MAX_MARKS) {
		state.webMarks.shift();
	}
	state.webMarks.push({
		stage,
		perfNowMs,
		estimatedElapsedNs,
		...(extra?.revision !== undefined ? { revision: extra.revision } : {}),
		...(extra?.payloadBytes !== undefined ? { payloadBytes: extra.payloadBytes } : {}),
	});
	publishToGlobal();
	return perfNowMs;
}

export function calibrateWebLaunchTrace(
	host: HostLaunchTraceSnapshot | null | undefined,
	ipcStartPerfMs: number,
	ipcEndPerfMs: number,
): void {
	if (!host) return;
	const midpointMs = (ipcStartPerfMs + ipcEndPerfMs) / 2;
	const offsetNs = host.androidNowElapsedNs - midpointMs * 1_000_000;
	state.launchId = host.launchId;
	state.clockOffsetNs = offsetNs;
	state.processStartElapsedNs = host.processStartElapsedNs;
	state.hostSnapshot = host;
	// Backfill earlier pre-IPC web marks with the calibrated monotonic offset.
	for (const mark of state.webMarks) {
		mark.estimatedElapsedNs = Math.round(mark.perfNowMs * 1_000_000 + offsetNs);
	}
	publishToGlobal();
}

export function getWebLaunchTraceSnapshot(): LaunchTraceState {
	return state;
}
