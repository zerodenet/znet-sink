import { NodeScreenState } from '$lib/features/nodes/screen.svelte';
import type { NodeScreenSnapshot, ProbeJobSnapshot, StartProbeRequest } from '$lib/types/gui-api';
import type { ProbeRuntimeSnapshot } from './client';
import { applyProbeJobSnapshot } from '$lib/features/probes/reconcile';
/** Optional manual-probe projection; execution is injected at the product boundary. */
export class ProbeJobsState extends NodeScreenState {
  directProbeJobs = $state<Map<number, ProbeJobSnapshot>>(new Map());
  terminalProbeJobIds = $state<Set<number>>(new Set());
  runtime = $state<ProbeRuntimeSnapshot | null>(null);
  runtimeError = $state<string | null>(null);
  private runtimeRequest = 0;
  readonly reportedProbeJobs = new Set<number>();
  constructor(query: (reason: string) => Promise<NodeScreenSnapshot>, private execute?: (request: StartProbeRequest) => Promise<ProbeJobSnapshot>, private cancelJob?: (id: number) => Promise<ProbeJobSnapshot>, private runtimeQuery?: () => Promise<ProbeRuntimeSnapshot>) { super(query); }
  override async refresh(reason: string) {
    // A job already known before this read and absent from the new active
    // ledger has terminated, even if its final event was lost.
    const known = [...this.directProbeJobs.values()];
    const before = this.nodeScreen;
    await super.refresh(reason);
    if (!this.nodeScreen || this.nodeScreen === before || this.disposed) return;
    const active = new Set(this.nodeScreen.activeProbeJobs.map(job => job.id));
    for (const job of known) {
      if (!active.has(job.id)) {
        this.directProbeJobs = new Map([...this.directProbeJobs].filter(([id]) => id !== job.id));
        this.terminalProbeJobIds = new Set([...this.terminalProbeJobIds, job.id]);
      }
    }
  }
  async start(request: StartProbeRequest) {
    if (this.disposed || !this.execute) throw new Error('测速模块未就绪');
    const job = await this.execute(request);
    this.apply(job);
    return job;
  }
  async cancel(id: number) {
    if (this.disposed || !this.cancelJob) throw new Error('测速模块未就绪');
    const job = await this.cancelJob(id);
    this.apply(job);
    return job;
  }
  async refreshRuntime() {
    if (this.disposed || !this.runtimeQuery) return;
    const sequence=++this.runtimeRequest;
    try {
      const runtime=await this.runtimeQuery();
      if (!this.disposed && sequence===this.runtimeRequest) { this.runtime=runtime; this.runtimeError=null; }
    } catch (error) { if (!this.disposed && sequence===this.runtimeRequest) { this.runtime=null; this.runtimeError=error instanceof Error ? error.message : String(error); } }
  }
  apply(job: ProbeJobSnapshot) {
    if (this.disposed) return;
    const next = applyProbeJobSnapshot({directJobs: this.directProbeJobs, terminalJobIds: this.terminalProbeJobIds}, job);
    this.directProbeJobs = next.directJobs; this.terminalProbeJobIds = next.terminalJobIds;
  }
  // Page disposal releases subscriptions only; backend tasks retain ownership.
}
