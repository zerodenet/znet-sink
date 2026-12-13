declare module 'virtual:znet-mobile-tools' {
  export const guiDnsLookup: typeof import('$lib/features/dns/client').guiDnsLookup;
  export const cancelProbeJob: typeof import('$lib/features/node-probes/client').cancelProbeJob;
  export const getProbeHistory: typeof import('$lib/features/node-probes/client').getProbeHistory;
  export const getProbeJob: typeof import('$lib/features/node-probes/client').getProbeJob;
  export const startProbeJob: typeof import('$lib/features/node-probes/client').startProbeJob;
}

declare module 'virtual:znet-product' {
  import type { Component } from 'svelte';
  export const diagnosticTools: readonly { id: string; panel: Component }[];
}
declare module 'virtual:znet-product-metadata' {
  export const productName: string;
  export const moduleCatalog: readonly { id: string; title: string }[];
  export const diagnosticCatalog: readonly { id: string; title: string }[];
}
declare module 'virtual:znet-node-probes' {
  import type { NodeScreenSnapshot } from '$lib/types/gui-api';
  import type { ProbeJobsState } from '$lib/features/node-probes/jobs.svelte';
  export const createProbeJobs: ((query: (reason: string) => Promise<NodeScreenSnapshot>) => ProbeJobsState) | null;
}

declare module 'virtual:znet-tool-diagnostics' {
  export const toolDiagnostics: import('$lib/features/diagnostics/model').ModuleSource[];
}
