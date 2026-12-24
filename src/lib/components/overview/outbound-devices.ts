import type { EndpointCatalog, EndpointDetails, EndpointGateway, NetworkEndpoint } from '$lib/features/endpoints/types';
import { healthAgeLabel, outboundDeviceStateLabel } from '$lib/services/kernel-health';
import type { GuiOutboundDeviceHealth } from '$lib/types/gui-api';

export interface OutboundEndpointPeerMeta {
  /** Zero-based peer index matching endpoint details peer order. */
  peerIndex: number;
  /** Trimmed non-empty peer_id when provided by verified endpoint details. */
  peerId?: string | null;
  /** Allowed IP/CIDR entries from verified endpoint details (never contains keys). */
  allowedIps?: readonly string[];
}

export interface OutboundEndpointMetadata {
  tag: string;
  protocol?: string | null;
  coreInstanceId?: string | null;
  generation?: number | null;
  peers?: readonly OutboundEndpointPeerMeta[];
}

export type OutboundPeerSeverity = 'error' | 'neutral' | 'healthy';

export interface OutboundDevicePeerItem {
  key: string;
  tag: string;
  /** Original zero-based peerIndex from kernel health snapshot. */
  peerIndex: number;
  /** Display name aligned with EndpointDetailsView (`peer_id` or `Peer 1/2/3`). */
  displayName: string;
  metadataMatched: boolean;
  /** Verified allowed IPs for this peer; empty when metadata is absent or unverified. */
  allowedIps: readonly string[];
  state: string;
  stateLabel: string;
  endpointResolutionFailed: boolean;
  resolutionFailureHint: string | null;
  lastHandshakeAgeMs?: number;
  lastAuthenticatedPacketAgeMs?: number;
  handshakeAgeLabel: string;
  authenticatedPacketAgeLabel: string;
  severity: OutboundPeerSeverity;
  isFault: boolean;
}

export interface OutboundDeviceSummaryBadge {
  key: string;
  label: string;
  tone: OutboundPeerSeverity;
}

export interface OutboundDeviceGroup {
  tag: string;
  protocol: string | null;
  protocolLabel: string | null;
  peerCount: number;
  peers: readonly OutboundDevicePeerItem[];
  severity: OutboundPeerSeverity;
  faultCount: number;
  degradedCount: number;
  endpointUnresolvedCount: number;
  awaitingHandshakeCount: number;
  summaryBadges: readonly OutboundDeviceSummaryBadge[];
  summaryText: string;
}

type RawWireGuardPeerDetails = {
  peer_id?: unknown;
  allowed_ips?: unknown;
};

export function formatOutboundProtocolLabel(protocol: string | null | undefined): string | null {
  const trimmed = protocol?.trim();
  if (!trimmed) return null;
  switch (trimmed.toLowerCase()) {
    case 'wireguard':
      return 'WireGuard';
    case 'tailscale':
      return 'Tailscale';
    default:
      return trimmed;
  }
}

export function formatOutboundPeerLabel(
  peerIndex: number,
  peerMeta?: Pick<OutboundEndpointPeerMeta, 'peerId'> | null,
): string {
  const peerId = peerMeta?.peerId?.trim();
  if (peerId) return peerId;
  return `Peer ${peerIndex + 1}`;
}

function normalizeAllowedIps(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  const seen = new Set<string>();
  const result: string[] = [];
  for (const entry of raw) {
    if (typeof entry !== 'string') continue;
    const trimmed = entry.trim();
    if (!trimmed || seen.has(trimmed)) continue;
    seen.add(trimmed);
    result.push(trimmed);
  }
  return result;
}

function extractVerifiedWireGuardPeers(
  endpoint: NetworkEndpoint,
  details: EndpointDetails | undefined,
): OutboundEndpointPeerMeta[] | undefined {
  if (!details) return undefined;
  if (details.endpoint_id !== endpoint.endpoint_id) return undefined;
  if (details.generation !== endpoint.generation) return undefined;
  if (details.schema_id !== 'zero.endpoint.wireguard.v1' || details.schema_version !== 1) return undefined;
  if (!details.details || typeof details.details !== 'object') return undefined;
  const rawPeers = (details.details as { peers?: unknown }).peers;
  if (!Array.isArray(rawPeers)) return undefined;

  return rawPeers.map((item, peerIndex) => {
    const peer = item && typeof item === 'object' ? (item as RawWireGuardPeerDetails) : null;
    const peerId = typeof peer?.peer_id === 'string' && peer.peer_id.trim().length > 0
      ? peer.peer_id.trim()
      : null;
    return {
      peerIndex,
      peerId,
      allowedIps: normalizeAllowedIps(peer?.allowed_ips),
    };
  });
}

function matchEndpointsByTag(
  endpoints: readonly NetworkEndpoint[],
  expectedCoreInstanceId?: string | null,
): Map<string, NetworkEndpoint> {
  const eligible = endpoints.filter(
    (endpoint) =>
      !expectedCoreInstanceId
      || !endpoint.core_instance_id
      || endpoint.core_instance_id === expectedCoreInstanceId,
  );
  const directMatches = new Map<string, NetworkEndpoint[]>();
  const outboundTagMatches = new Map<string, NetworkEndpoint[]>();

  for (const endpoint of eligible) {
    const primaryTag = endpoint.tag?.trim();
    if (primaryTag) {
      const list = directMatches.get(primaryTag);
      if (list) list.push(endpoint);
      else directMatches.set(primaryTag, [endpoint]);
    }
    const seenOutbound = new Set<string>();
    for (const rawOutboundTag of endpoint.outbound_tags ?? []) {
      const outboundTag = rawOutboundTag?.trim();
      if (!outboundTag || seenOutbound.has(outboundTag)) continue;
      seenOutbound.add(outboundTag);
      const list = outboundTagMatches.get(outboundTag);
      if (list) list.push(endpoint);
      else outboundTagMatches.set(outboundTag, [endpoint]);
    }
  }

  const resolved = new Map<string, NetworkEndpoint>();
  const allKeys = new Set<string>([...directMatches.keys(), ...outboundTagMatches.keys()]);
  for (const key of allKeys) {
    const direct = directMatches.get(key) ?? [];
    if (direct.length === 1) {
      resolved.set(key, direct[0]);
      continue;
    }
    if (direct.length > 1) continue;
    const byOutbound = outboundTagMatches.get(key) ?? [];
    if (byOutbound.length === 1) {
      resolved.set(key, byOutbound[0]);
    }
  }
  return resolved;
}

export function extractOutboundEndpointMetadata(
  catalog: EndpointCatalog | null | undefined,
  detailsByEndpointId: ReadonlyMap<string, EndpointDetails>,
  expectedCoreInstanceId?: string | null,
): Record<string, OutboundEndpointMetadata> {
  if (!catalog?.endpoints?.length) return {};
  const matched = matchEndpointsByTag(catalog.endpoints, expectedCoreInstanceId);
  const result: Record<string, OutboundEndpointMetadata> = {};
  for (const [tag, endpoint] of matched.entries()) {
    const details = detailsByEndpointId.get(endpoint.endpoint_id);
    const peers = extractVerifiedWireGuardPeers(endpoint, details);
    result[tag] = {
      tag,
      protocol: endpoint.protocol?.trim() || null,
      coreInstanceId: endpoint.core_instance_id || null,
      generation: endpoint.generation ?? null,
      ...(peers ? { peers } : {}),
    };
  }
  return result;
}

export async function loadOutboundEndpointMetadata(
  tags: readonly string[],
  expectedCoreInstanceId: string | null | undefined,
  gateway: Pick<EndpointGateway, 'catalog' | 'details'>,
): Promise<Record<string, OutboundEndpointMetadata>> {
  const wantedTags = new Set(tags.map((tag) => tag.trim()).filter(Boolean));
  if (wantedTags.size === 0) return {};

  const catalog = await gateway.catalog();
  const matched = matchEndpointsByTag(catalog.endpoints ?? [], expectedCoreInstanceId);
  const uniqueEndpoints = new Map<string, NetworkEndpoint>();
  for (const tag of wantedTags) {
    const endpoint = matched.get(tag);
    if (!endpoint) continue;
    if (!endpoint.supported?.operations?.includes('details')) continue;
    if (!endpoint.core_instance_id) continue;
    uniqueEndpoints.set(endpoint.endpoint_id, endpoint);
  }

  const detailsByEndpointId = new Map<string, EndpointDetails>();
  const fetches = Array.from(uniqueEndpoints.values()).map(async (endpoint) => {
    try {
      const details = await gateway.details(endpoint.endpoint_id, endpoint.core_instance_id);
      if (details.endpoint_id === endpoint.endpoint_id && details.generation === endpoint.generation) {
        detailsByEndpointId.set(endpoint.endpoint_id, details);
      }
    } catch {
      // Missing or unsupported details fall back cleanly to peerIndex-only display.
    }
  });
  await Promise.all(fetches);

  return extractOutboundEndpointMetadata(catalog, detailsByEndpointId, expectedCoreInstanceId);
}

function buildVerifiedPeerMetaMap(
  devices: readonly GuiOutboundDeviceHealth[],
  metadata: OutboundEndpointMetadata | null | undefined,
  expectedCoreInstanceId?: string | null,
): Map<number, OutboundEndpointPeerMeta> | null {
  if (!metadata?.peers) return null;
  if (
    expectedCoreInstanceId
    && metadata.coreInstanceId
    && metadata.coreInstanceId !== expectedCoreInstanceId
  ) {
    return null;
  }

  const peerMap = new Map<number, OutboundEndpointPeerMeta>();
  for (const peer of metadata.peers) {
    if (!Number.isInteger(peer.peerIndex) || peer.peerIndex < 0 || peerMap.has(peer.peerIndex)) {
      return null;
    }
    peerMap.set(peer.peerIndex, peer);
  }

  // If health reports a peerIndex outside the details snapshot, avoid partial
  // positional assumptions across potentially out-of-sync snapshots.
  for (const dev of devices) {
    if (!Number.isInteger(dev.peerIndex) || dev.peerIndex < 0 || !peerMap.has(dev.peerIndex)) {
      return null;
    }
  }
  return peerMap;
}

function isPeerFault(device: Pick<GuiOutboundDeviceHealth, 'state' | 'endpointResolutionFailed'>): boolean {
  return (
    device.endpointResolutionFailed
    || device.state === 'degraded'
    || device.state === 'endpoint_unresolved'
  );
}

function peerSeverity(device: Pick<GuiOutboundDeviceHealth, 'state' | 'endpointResolutionFailed'>): OutboundPeerSeverity {
  if (isPeerFault(device)) return 'error';
  if (device.state === 'reachable' || device.state === 'recently_handshaken') return 'healthy';
  return 'neutral';
}

export function groupOutboundDevices(
  devices: readonly GuiOutboundDeviceHealth[],
  metadataByTag?: Readonly<Record<string, OutboundEndpointMetadata>> | null,
  expectedCoreInstanceId?: string | null,
): OutboundDeviceGroup[] {
  if (!devices.length) return [];

  const buckets = new Map<string, { device: GuiOutboundDeviceHealth; order: number }[]>();
  devices.forEach((device, order) => {
    const existing = buckets.get(device.tag);
    if (existing) existing.push({ device, order });
    else buckets.set(device.tag, [{ device, order }]);
  });

  const groups: OutboundDeviceGroup[] = [];
  for (const [tag, entries] of buckets.entries()) {
    const sorted = [...entries].sort(
      (a, b) => a.device.peerIndex - b.device.peerIndex || a.order - b.order,
    );
    const sortedDevices = sorted.map((entry) => entry.device);

    const rawMetadata = metadataByTag?.[tag] ?? null;
    const metadata = rawMetadata
      && (!expectedCoreInstanceId || !rawMetadata.coreInstanceId || rawMetadata.coreInstanceId === expectedCoreInstanceId)
      ? rawMetadata
      : null;
    const peerMetaMap = buildVerifiedPeerMetaMap(sortedDevices, metadata, expectedCoreInstanceId);

    const seenPeerIndexCount = new Map<number, number>();
    let endpointUnresolvedCount = 0;
    let degradedCount = 0;
    let awaitingHandshakeCount = 0;
    let notStartedCount = 0;
    let stoppedCount = 0;
    let unknownCount = 0;

    const peers: OutboundDevicePeerItem[] = sortedDevices.map((device) => {
      const seenCount = seenPeerIndexCount.get(device.peerIndex) ?? 0;
      seenPeerIndexCount.set(device.peerIndex, seenCount + 1);
      const key = seenCount === 0
        ? `${tag}:${device.peerIndex}`
        : `${tag}:${device.peerIndex}#${seenCount}`;

      const peerMeta = peerMetaMap?.get(device.peerIndex) ?? null;
      const fault = isPeerFault(device);
      const severity = peerSeverity(device);

      if (device.state === 'endpoint_unresolved' || device.endpointResolutionFailed) {
        endpointUnresolvedCount++;
      } else if (device.state === 'degraded') {
        degradedCount++;
      } else if (device.state === 'awaiting_handshake') {
        awaitingHandshakeCount++;
      } else if (device.state === 'not_started') {
        notStartedCount++;
      } else if (device.state === 'stopped') {
        stoppedCount++;
      } else if (device.state !== 'reachable' && device.state !== 'recently_handshaken') {
        unknownCount++;
      }

      return {
        key,
        tag,
        peerIndex: device.peerIndex,
        displayName: formatOutboundPeerLabel(device.peerIndex, peerMeta),
        metadataMatched: peerMeta !== null,
        allowedIps: peerMeta?.allowedIps ? [...peerMeta.allowedIps] : [],
        state: device.state,
        stateLabel: outboundDeviceStateLabel(device),
        endpointResolutionFailed: device.endpointResolutionFailed,
        resolutionFailureHint:
          device.endpointResolutionFailed && device.state !== 'endpoint_unresolved'
            ? '端点解析失败'
            : null,
        lastHandshakeAgeMs: device.lastHandshakeAgeMs,
        lastAuthenticatedPacketAgeMs: device.lastAuthenticatedPacketAgeMs,
        handshakeAgeLabel: healthAgeLabel(device.lastHandshakeAgeMs),
        authenticatedPacketAgeLabel: healthAgeLabel(device.lastAuthenticatedPacketAgeMs),
        severity,
        isFault: fault,
      };
    });

    const faultCount = endpointUnresolvedCount + degradedCount;
    const summaryBadges: OutboundDeviceSummaryBadge[] = [];
    if (endpointUnresolvedCount > 0) {
      summaryBadges.push({
        key: 'endpoint_unresolved',
        label: `${endpointUnresolvedCount} 个端点未解析`,
        tone: 'error',
      });
    }
    if (degradedCount > 0) {
      summaryBadges.push({
        key: 'degraded',
        label: `${degradedCount} 个连接退化`,
        tone: 'error',
      });
    }
    if (awaitingHandshakeCount > 0) {
      summaryBadges.push({
        key: 'awaiting_handshake',
        label: `${awaitingHandshakeCount} 个等待握手`,
        tone: 'neutral',
      });
    }
    if (notStartedCount > 0) {
      summaryBadges.push({
        key: 'not_started',
        label: `${notStartedCount} 个未启动`,
        tone: 'neutral',
      });
    }
    if (stoppedCount > 0) {
      summaryBadges.push({
        key: 'stopped',
        label: `${stoppedCount} 个已停止`,
        tone: 'neutral',
      });
    }
    if (unknownCount > 0) {
      summaryBadges.push({
        key: 'unknown',
        label: `${unknownCount} 个状态未知`,
        tone: 'neutral',
      });
    }
    if (summaryBadges.length === 0) {
      summaryBadges.push({
        key: 'healthy',
        label: '全部正常',
        tone: 'healthy',
      });
    }

    const severity: OutboundPeerSeverity = faultCount > 0
      ? 'error'
      : awaitingHandshakeCount > 0 || notStartedCount > 0 || stoppedCount > 0 || unknownCount > 0
        ? 'neutral'
        : 'healthy';

    const protocol = metadata?.protocol?.trim() || null;
    groups.push({
      tag,
      protocol,
      protocolLabel: formatOutboundProtocolLabel(protocol),
      peerCount: peers.length,
      peers,
      severity,
      faultCount,
      degradedCount,
      endpointUnresolvedCount,
      awaitingHandshakeCount,
      summaryBadges,
      summaryText: summaryBadges.map((badge) => badge.label).join(' · '),
    });
  }

  return groups;
}

function peerFaultReason(peer: OutboundDevicePeerItem): string {
  if (peer.endpointResolutionFailed || peer.state === 'endpoint_unresolved') {
    return '端点地址解析失败';
  }
  const details: string[] = [];
  if (peer.lastHandshakeAgeMs != null) {
    details.push(`最近握手 ${peer.handshakeAgeLabel}`);
  }
  if (peer.lastAuthenticatedPacketAgeMs != null) {
    details.push(`认证包 ${peer.authenticatedPacketAgeLabel}`);
  }
  return details.length ? `连接退化（${details.join('，')}）` : '连接退化';
}

export function summarizeDegradedOutboundDeviceGroups(
  groups: readonly OutboundDeviceGroup[],
): string {
  const parts: string[] = [];
  for (const group of groups) {
    const faults = group.peers.filter((peer) => peer.isFault);
    if (!faults.length) continue;
    if (faults.length === 1) {
      const peer = faults[0];
      parts.push(`${group.tag} ${peer.displayName} ${peerFaultReason(peer)}`);
      continue;
    }
    const allPureDegraded = faults.every(
      (peer) => !peer.endpointResolutionFailed && peer.state !== 'endpoint_unresolved',
    );
    const header = allPureDegraded
      ? `${group.tag} 有 ${faults.length} 个 Peer 连接退化`
      : `${group.tag} 有 ${faults.length} 个 Peer 异常`;
    const peerDetails = faults.map((peer) => {
      if (allPureDegraded) {
        const details: string[] = [];
        if (peer.lastHandshakeAgeMs != null) {
          details.push(`最近握手 ${peer.handshakeAgeLabel}`);
        }
        if (peer.lastAuthenticatedPacketAgeMs != null) {
          details.push(`认证包 ${peer.authenticatedPacketAgeLabel}`);
        }
        return details.length
          ? `${peer.displayName}（${details.join('，')}）`
          : peer.displayName;
      }
      return `${peer.displayName} ${peerFaultReason(peer)}`;
    });
    parts.push(`${header}：${peerDetails.join('、')}`);
  }
  return parts.join('；');
}
