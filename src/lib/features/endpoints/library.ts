export interface EndpointDirections {
  inbound: boolean;
  outbound: boolean;
}

export interface EndpointListen {
  address: string;
  port: number;
}

export interface WireGuardPeer {
  public_key: string;
  endpoint?: string;
  allowed_ips: string[];
  pre_shared_key?: string;
  keepalive_secs?: number;
  reserved?: number[];
}

export interface WireGuardProtocol {
  type: 'wireguard';
  private_key: string;
  addresses: string[];
  mtu?: number;
  peers: WireGuardPeer[];
  outer_udp_proxy?: string;
}

export interface TailscaleProtocol {
  type: 'tailscale';
  control_url: string;
  auth_key?: string;
  hostname?: string;
  state_path?: string;
  ephemeral?: boolean;
  exit_node?: string;
  exit_node_allow_lan_access?: boolean;
  accept_routes?: boolean;
  advertise_routes?: string[];
  advertise_exit_node?: boolean;
  accept_dns?: boolean;
  enable_portmap?: boolean;
  mtu?: number;
  udp_port?: number;
}

export type UserEndpointProtocol =
  | WireGuardProtocol
  | TailscaleProtocol
  | { type: string; [key: string]: unknown };

export interface EndpointPolicy {
  capture_cidrs?: string[];
  dns_domains?: string[];
  capture_mode?: 'translate' | 'preserve_source';
}

export interface UserEndpoint {
  tag: string;
  enabled: boolean;
  directions: EndpointDirections;
  listen?: EndpointListen;
  protocol: UserEndpointProtocol;
  dns?: {
    servers: string[];
    search_domains?: string[];
    use_as_default?: boolean;
  };
  policy?: EndpointPolicy;
}

export interface EndpointPolicySummary {
  tag: string;
  protocol: string;
  configuredEnabled: boolean;
  effectiveEnabled: boolean;
  inbound: boolean;
  outbound: boolean;
  active: boolean;
  inactiveReason: string | null;
  captureCidrs: string[];
  captureMode: 'translate' | 'preserve_source';
  dnsServers: string[];
  dnsDomains: string[];
  searchDomains: string[];
  useAsDefault: boolean;
  capabilities: {
    captureCidrs: boolean;
    dnsDomains: boolean;
  };
}

export interface DerivedRouteEntry {
  id: string;
  endpointTag: string;
  protocol: string;
  cidrs: string[];
  outbound: string;
  routeMode: string;
  active: boolean;
  inactiveReason: string | null;
}

export interface DerivedDnsServerEntry {
  serverTag: string;
  endpointTag: string;
  address: string;
  port: number;
  detour: string | null;
  useAsDefault: boolean;
  active: boolean;
  inactiveReason: string | null;
}

export interface DerivedDnsDispatchEntry {
  id: string;
  endpointTag: string;
  serverTag: string;
  domains: string[];
  active: boolean;
  inactiveReason: string | null;
}

export interface EffectiveBypassPlan {
  savedRules: string[];
  subtractedCidrs: { cidr: string; endpointTag: string }[];
  effectiveTunExcludeCidrs: string[];
  tunExcludeCount: number;
  tunExcludeLimit: number;
  tunExcludeError: string | null;
  platform: 'windows' | 'macos' | 'linux' | string;
  effectiveSystemProxyBypass: string[];
  unsupportedSystemProxyCidrs: string[];
  windowsProxyOverrideLength: number;
  windowsProxyOverrideLimit: number;
}

export interface PolicyConflictNotice {
  scope: string;
  severity: string;
  endpointTag: string;
  message: string;
}

export interface EndpointPoliciesInspection {
  profileId: string | null;
  profileName: string | null;
  endpoints: EndpointPolicySummary[];
  derivedRoutes: DerivedRouteEntry[];
  derivedDnsServers: DerivedDnsServerEntry[];
  derivedDnsDispatches: DerivedDnsDispatchEntry[];
  bypassPlan: EffectiveBypassPlan;
  conflicts: PolicyConflictNotice[];
}

export interface UserEndpointProtocolOption {
  type: string;
  label: string;
}

export interface UserEndpointLibrary {
  protocols: UserEndpointProtocolOption[];
  revision: string;
  endpoints: UserEndpoint[];
}

export function parseCommaList(text: string): string[] {
  return text
    .split(/[,\n\r\t ]+/)
    .map((item) => item.trim())
    .filter(Boolean);
}

/**
 * Parse WireGuard non-zero reserved header bytes (3 bytes, e.g. `1, 2, 3`, `[1,2,3]`,
 * or 4-character Base64 decoding to 3 bytes such as Cloudflare WARP reserved tags).
 * Returns `undefined` when empty, `[b0, b1, b2]` when valid, or `null` when malformed.
 */
export function parseWireGuardReserved(text: string): number[] | undefined | null {
  const trimmed = text.trim();
  if (!trimmed) return undefined;
  const unwrapped = trimmed.replace(/^\[/, '').replace(/\]$/, '').trim();
  const parts = unwrapped.split(/[,\s]+/).filter(Boolean);
  if (parts.length === 3 && parts.every((part) => /^\d+$/.test(part))) {
    const nums = parts.map((part) => Number(part));
    if (nums.every((n) => Number.isInteger(n) && n >= 0 && n <= 255)) {
      return nums;
    }
    return null;
  }
  if (/^[A-Za-z0-9+/]{4}$/.test(trimmed)) {
    try {
      const binary = atob(trimmed);
      if (binary.length === 3) {
        return [binary.charCodeAt(0), binary.charCodeAt(1), binary.charCodeAt(2)];
      }
    } catch {
      return null;
    }
  }
  return null;
}

export function formatWireGuardReserved(reserved?: number[]): string {
  return Array.isArray(reserved) && reserved.length === 3 ? reserved.join(', ') : '';
}

export function createWireGuardEndpoint(): UserEndpoint {
  return {
    tag: '',
    enabled: true,
    directions: { inbound: false, outbound: true },
    protocol: {
      type: 'wireguard',
      private_key: '',
      addresses: [],
      peers: [{ public_key: '', allowed_ips: ['0.0.0.0/0', '::/0'] }],
    },
  };
}

export function createTailscaleEndpoint(): UserEndpoint {
  return {
    tag: '',
    enabled: true,
    directions: { inbound: true, outbound: true },
    protocol: {
      type: 'tailscale',
      control_url: 'https://controlplane.tailscale.com',
      auth_key: '',
      hostname: '',
      state_path: '',
      ephemeral: false,
      exit_node: '',
      exit_node_allow_lan_access: false,
      accept_routes: false,
      advertise_routes: [],
      advertise_exit_node: false,
      accept_dns: true,
      mtu: 1280,
      udp_port: 0,
    },
  };
}

export function cleanUserEndpointForSave(endpoint: UserEndpoint): UserEndpoint {
  const next = JSON.parse(JSON.stringify(endpoint)) as UserEndpoint;
  next.tag = next.tag.trim();
  if (next.protocol.type === 'wireguard') {
    const wg = next.protocol as WireGuardProtocol;
    wg.private_key = wg.private_key.trim();
    wg.addresses = wg.addresses.map((v) => v.trim()).filter(Boolean);
    if (wg.mtu == null || !Number.isFinite(wg.mtu)) delete wg.mtu;
    if (!wg.outer_udp_proxy?.trim()) delete wg.outer_udp_proxy;
    wg.peers = wg.peers.map((peer) => {
      const cleaned: WireGuardPeer = {
        public_key: peer.public_key.trim(),
        allowed_ips: peer.allowed_ips.map((v) => v.trim()).filter(Boolean),
      };
      if (peer.endpoint?.trim()) cleaned.endpoint = peer.endpoint.trim();
      if (peer.pre_shared_key?.trim()) cleaned.pre_shared_key = peer.pre_shared_key.trim();
      if (peer.keepalive_secs != null && Number.isFinite(peer.keepalive_secs) && peer.keepalive_secs > 0) {
        cleaned.keepalive_secs = Math.trunc(peer.keepalive_secs);
      }
      if (
        Array.isArray(peer.reserved) &&
        peer.reserved.length === 3 &&
        peer.reserved.every((b) => Number.isInteger(b) && b >= 0 && b <= 255)
      ) {
        cleaned.reserved = [...peer.reserved];
      }
      return cleaned;
    });
    if (!next.directions.inbound && !next.listen?.address?.trim()) {
      delete next.listen;
    }
  } else if (next.protocol.type === 'tailscale') {
    const ts = next.protocol as TailscaleProtocol;
    ts.control_url = ts.control_url?.trim() || 'https://controlplane.tailscale.com';
    if (ts.auth_key?.trim()) ts.auth_key = ts.auth_key.trim();
    else delete ts.auth_key;
    if (ts.hostname?.trim()) ts.hostname = ts.hostname.trim();
    else delete ts.hostname;
    if (ts.state_path?.trim()) ts.state_path = ts.state_path.trim();
    else delete ts.state_path;
    if (ts.exit_node?.trim()) ts.exit_node = ts.exit_node.trim();
    else delete ts.exit_node;
    ts.advertise_routes = (ts.advertise_routes ?? []).map((v) => v.trim()).filter(Boolean);
    // Keep default (`true`) omitted so older Zero kernels with deny_unknown_fields stay compatible.
    if (ts.enable_portmap === false) ts.enable_portmap = false;
    else delete ts.enable_portmap;
    if (ts.mtu == null || !Number.isFinite(ts.mtu)) ts.mtu = 1280;
    else ts.mtu = Math.trunc(ts.mtu);
    if (ts.udp_port == null || !Number.isFinite(ts.udp_port)) ts.udp_port = 0;
    else ts.udp_port = Math.trunc(ts.udp_port);
    delete next.listen;
  }

  // Normalize endpoint-owned DNS preferences (remove empty objects so existing endpoints stay clean)
  if (next.dns) {
    const servers = (next.dns.servers ?? []).map((v) => v.trim()).filter(Boolean);
    const searchDomains = (next.dns.search_domains ?? []).map((v) => v.trim()).filter(Boolean);
    if (servers.length === 0) {
      delete next.dns;
    } else {
      next.dns = {
        servers,
        ...(searchDomains.length > 0 ? { search_domains: searchDomains } : {}),
        use_as_default: Boolean(next.dns.use_as_default),
      };
    }
  }

  // Normalize protocol-agnostic endpoint policy (capture CIDRs + DNS split domains)
  if (next.policy) {
    const captureCidrs = (next.policy.capture_cidrs ?? []).map((v) => v.trim()).filter(Boolean);
    const dnsDomains = (next.policy.dns_domains ?? []).map((v) => v.trim()).filter(Boolean);
    const preserveSource =
      next.policy.capture_mode === 'preserve_source' &&
      captureCidrs.length > 0 &&
      Boolean(next.directions.inbound && next.directions.outbound);
    if (captureCidrs.length === 0 && dnsDomains.length === 0) {
      delete next.policy;
    } else {
      next.policy = {
        ...(captureCidrs.length > 0 ? { capture_cidrs: captureCidrs } : {}),
        ...(dnsDomains.length > 0 ? { dns_domains: dnsDomains } : {}),
        ...(preserveSource ? { capture_mode: 'preserve_source' as const } : {}),
      };
    }
  }

  return next;
}
