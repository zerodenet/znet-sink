import type { GuiConnectionItem } from '$lib/types/gui-api';

export const sampleConnections: GuiConnectionItem[] = [
  'media', 'assets', 'sync', 'docs', 'updates', 'resolver', 'calendar', 'static',
  'maps', 'images', 'archive', 'mail', 'notes', 'api', 'events', 'storage',
].map((service, index) => ({
  flowId: String(index + 1),
  network: index % 3 === 2 ? 'udp' : 'tcp',
  destination: service + '.example.test:443',
  outboundTag: index % 3 === 1 ? 'direct' : 'edge-west',
  processName: ['Browser', 'Updater', undefined, 'Workspace'][index % 4],
  source: '192.0.2.' + (index + 10),
  policyTag: ['Office', 'Default', 'Media'][index % 3],
  matchedRule: ['domain', 'geoip', 'default'][index % 3],
  outcome: index === 4 ? 'forwarded' : undefined,
  startedAtUnixMs: Date.UTC(2026, 11, 1, 10, 32, index),
  durationMs: 3000 + index * 6500,
  selectionChain: [], relayChain: [],
  bytesUp: 8400 * index, bytesDown: 132000 * index,
  throughputUpBps: index === 5 ? undefined : 640 * index,
  throughputDownBps: 12400 * index,
}));
