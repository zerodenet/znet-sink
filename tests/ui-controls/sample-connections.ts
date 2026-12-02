import type { GuiConnectionItem } from '$lib/types/gui-api';

export const sampleConnections: GuiConnectionItem[] = [
  'media', 'assets', 'sync', 'docs', 'updates', 'resolver', 'calendar', 'static',
].map((service, index) => ({
  flowId: String(index + 1),
  network: index % 3 === 2 ? 'udp' : 'tcp',
  destination: service + '.example.test:443',
  outboundTag: index % 3 === 1 ? 'direct' : 'edge-west',
  selectionChain: [], relayChain: [],
  bytesUp: 8400 * index, bytesDown: 132000 * index,
  throughputUpBps: index === 5 ? undefined : 640 * index,
  throughputDownBps: 12400 * index,
}));
