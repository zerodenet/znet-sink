import { invoke } from '@tauri-apps/api/core';
import { controlScope } from '$lib/features/nodes/scope';
import type { ProbeHistorySnapshot, StartProbeRequest, ProbeJobSnapshot } from '$lib/types/gui-api';
export async function startProbeJob(request: StartProbeRequest): Promise<ProbeJobSnapshot> {
  const {expectedScope, ...input}=request;
  return invoke('gui_probe_job_start', { request: input, expectedScope: expectedScope ? controlScope(expectedScope) : undefined });
}

export async function getProbeJob(jobId: number, since?: number): Promise<ProbeJobSnapshot> {
  return invoke('gui_probe_job_get', { jobId, since });
}

export async function listProbeJobs(profileId?: string): Promise<ProbeJobSnapshot[]> {
  return invoke('gui_probe_job_list', { profileId });
}

export async function getProbeHistory(): Promise<ProbeHistorySnapshot> {
  return invoke('gui_probe_history');
}

export async function cancelProbeJob(jobId: number): Promise<ProbeJobSnapshot> {
  return invoke('gui_probe_job_cancel', { jobId });
}

export interface ProbeRuntimeSnapshot {
  maxConcurrency: number; maxPendingTargets: number; maxTargetsPerJob: number;
  queued: number; inFlight: number; draining: number; jobs: number;
  kernelCancellation: 'unsupported';
}
export async function getProbeRuntimeSnapshot(): Promise<ProbeRuntimeSnapshot> {
  return invoke('gui_probe_runtime_snapshot');
}
