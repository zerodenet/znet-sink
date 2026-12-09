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
  mtu?: number;
  udp_port?: number;
}

export type UserEndpointProtocol =
  | WireGuardProtocol
  | TailscaleProtocol
  | { type: string; [key: string]: unknown };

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
    if (ts.mtu == null || !Number.isFinite(ts.mtu)) ts.mtu = 1280;
    else ts.mtu = Math.trunc(ts.mtu);
    if (ts.udp_port == null || !Number.isFinite(ts.udp_port)) ts.udp_port = 0;
    else ts.udp_port = Math.trunc(ts.udp_port);
    delete next.listen;
  }
  return next;
}
