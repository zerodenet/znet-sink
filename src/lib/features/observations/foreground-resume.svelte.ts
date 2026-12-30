import { getAppErrorMessage, getGuiTrafficStats } from '$lib/services/core';
import { ForegroundRecovery, type ForegroundRecoveryReason } from '$lib/services/foreground-recovery';
import { guiState } from '$lib/services/gui-state.svelte';
import { overviewData } from '$lib/services/overview-data.svelte';
import { fetchOverviewDigest, overviewDigest } from '$lib/features/observations/overview-digest.svelte';
import { runtimeSignals } from '$lib/features/observations/runtime-signals.svelte';

const RUNTIME_STALE_RESUME_MS = 8_000;
const TRAFFIC_STALE_RESUME_MS = 4_000;
const DEVICE_LOAD_STALE_RESUME_MS = 15_000;

function isControlCommandBusy(): boolean {
  return guiState.isStartingCore
    || guiState.isStoppingCore
    || guiState.isConnecting
    || guiState.isDisconnecting
    || guiState.isSwitchingSystemProxy
    || guiState.isSwitchingTun
    || guiState.isSwitchingMode
    || guiState.isSelectingPolicy;
}

function isTrafficStale(now: number): boolean {
  if (!guiState.supportsTrafficStats) return false;
  const lastSampleAt = overviewData.latestSampleAtUnixMs;
  const isLive = overviewData.latestIsLive;
  return lastSampleAt === 0
    || !isLive
    || now - lastSampleAt > TRAFFIC_STALE_RESUME_MS;
}

function shouldRecoverForeground(reason: ForegroundRecoveryReason, now: number): boolean {
  if (typeof document !== 'undefined' && document.visibilityState !== 'hidden') {
    overviewData.setVisible(true);
    overviewDigest.setVisible(true);
  }
  if (isControlCommandBusy()) return false;
  if (reason === 'wake' || reason === 'manual') return true;

  const connectionStale = guiState.connectionUpdatedAt === 0
    || now - guiState.connectionUpdatedAt > RUNTIME_STALE_RESUME_MS;
  const policiesStale = guiState.policyGroupsUpdatedAt === 0
    || now - guiState.policyGroupsUpdatedAt > RUNTIME_STALE_RESUME_MS;
  const deviceLoadStale = guiState.supportsDeviceLoad
    && runtimeSignals.deviceLoadUpdatedAt > 0
    && now - runtimeSignals.deviceLoadUpdatedAt > DEVICE_LOAD_STALE_RESUME_MS;

  return connectionStale || policiesStale || isTrafficStale(now) || deviceLoadStale;
}

async function recoverForegroundObservations(): Promise<void> {
  const startedAt = Date.now();
  const sampleBefore = overviewData.latestSampleAtUnixMs;
  const shouldRefreshTraffic = isTrafficStale(startedAt);

  if (shouldRefreshTraffic) {
    overviewData.beginRecovery();
  }

  try {
    const tasks: Promise<unknown>[] = [
      guiState.refreshForForegroundResume(),
      fetchOverviewDigest()
        .then((digest) => {
          if (digest) overviewDigest.apply(digest, { source: 'pull' });
        })
        .catch(() => {}),
    ];

    if (shouldRefreshTraffic) {
      tasks.push(
        getGuiTrafficStats()
          .then((snapshot) => {
            overviewData.applyTrafficSnapshot(snapshot);
          })
          .catch((error) => {
            // Only surface recovery failure if no newer live push arrived
            // while this pull request was in flight.
            const newerPushArrived = overviewData.latestIsLive
              && overviewData.latestSampleAtUnixMs > sampleBefore;
            if (!newerPushArrived) {
              overviewData.finishRecovery(getAppErrorMessage(error, '流量采样读取失败'));
            }
          }),
      );
    }

    await Promise.allSettled(tasks);
  } finally {
    if (overviewData.isRecovering) {
      overviewData.finishRecovery();
    }
  }
}

export const foregroundObservationRecovery = new ForegroundRecovery({
  shouldRecover: shouldRecoverForeground,
  recover: recoverForegroundObservations,
});
