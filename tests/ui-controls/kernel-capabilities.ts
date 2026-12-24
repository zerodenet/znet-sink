const parameters = () => new URLSearchParams(location.search);
let healthCalls = 0;
export function capabilityFixture(): GuiZeroCapabilities {
  const supported = { supported: true, level: 'experimental', notes: ['shared_peer_tcp_tunnel'] } as const;
  const disabled = { supported: false, level: 'unsupported', notes: [] } as const;
  const old = parameters().get('version') === 'v002';
  const compiled = parameters().get('compiled') !== 'false';
  const longLimitations = parameters().has('long-limitations');
  const full = { supported: true, level: 'supported', notes: [] } as const;
  const protocols: GuiZeroCapabilities['protocols'] = old ? [] : longLimitations ? [
    {
      name: 'http', status: 'supported', compiled: true,
      inboundTcp: true, inboundUdp: false, outboundTcp: true, outboundUdp: false, mux: false,
      inboundTcpState: { ...full, notes: [] }, inboundUdpState: { ...disabled, notes: [] }, outboundTcpState: { ...full, notes: [] }, outboundUdpState: { ...disabled, notes: [] }, muxState: { ...disabled, notes: [] },
      limitations: [],
    },
    {
      name: 'mieru', status: 'partial', compiled: true,
      inboundTcp: true, inboundUdp: true, outboundTcp: true, outboundUdp: true, mux: true,
      inboundTcpState: { ...full, notes: [] }, inboundUdpState: { ...full, notes: [] }, outboundTcpState: { ...full, notes: [] }, outboundUdpState: { ...full, notes: [] }, muxState: { ...full, notes: [] },
      limitations: ['udp_underlay_relay_requires_datagram_carrier', 'long_running_recovery_is_not_verified'],
    },
    {
      name: 'redirect', status: 'unsupported', compiled: true,
      inboundTcp: false, inboundUdp: false, outboundTcp: false, outboundUdp: false, mux: false,
      inboundTcpState: { ...disabled, notes: [] }, inboundUdpState: { ...disabled, notes: [] }, outboundTcpState: { ...disabled, notes: [] }, outboundUdpState: { ...disabled, notes: [] }, muxState: { ...disabled, notes: [] },
      limitations: ['linux_only'],
    },
    {
      name: 'tailscale', status: 'experimental', compiled: true,
      inboundTcp: true, inboundUdp: true, outboundTcp: true, outboundUdp: true, mux: false,
      inboundTcpState: { ...supported, notes: [...supported.notes] }, inboundUdpState: { ...supported, notes: [...supported.notes] }, outboundTcpState: { ...supported, notes: [...supported.notes] }, outboundUdpState: { ...supported, notes: [...supported.notes] }, muxState: { ...disabled, notes: [] },
      limitations: ['tailnet_lock_auth_keys_not_supported', 'inbound_tailnet_connections_require_endpoint_directions_inbound'],
    },
  ] : [{ name: 'wireguard', status: 'experimental', compiled,
      compatibilityBaseline: 'gotatun_v0.9.2', inboundTcp: compiled, inboundUdp: compiled,
      outboundTcp: compiled, outboundUdp: compiled, mux: false,
      inboundTcpState: compiled ? { ...supported, notes: [...supported.notes] } : { ...disabled, notes: [] },
      inboundUdpState: compiled ? { ...supported, notes: [...supported.notes] } : { ...disabled, notes: [] },
      outboundTcpState: compiled ? { ...supported, notes: [...supported.notes] } : { ...disabled, notes: [] },
      outboundUdpState: compiled ? { ...supported, notes: [...supported.notes] } : { ...disabled, notes: [] },
      muxState: { ...disabled, notes: [] }, limitations: [] }];
  return { available: true, features: [], buildFeatures: [], globalLimitations: [],
    errorCodes: [], permissions: [], adapters: [], sinks: [],
    contracts: { capabilities: { current: 1, minimumSupported: 1 },
      controlApi: { current: 2, minimumSupported: 2 }, configSchema: { current: 1, minimumSupported: 1 },
      errorCodes: { current: 1, minimumSupported: 1 } },
    protocols };
}
export function healthFixture(): GuiCoreHealth {
  if (++healthCalls > 1 && parameters().has('fail-health')) throw new Error('connection_closed');
  const old = parameters().get('version') === 'v002';
  return { healthy: true, engineVersion: old ? '0.0.2-rc.202609271132' : '0.0.3-dev.202609271529',
    outboundDevices: old ? undefined : [
      { tag: 'wg-a', peerIndex: 0, state: 'awaiting_handshake', endpointResolutionFailed: false },
      { tag: 'wg-b', peerIndex: 1, state: 'reachable', lastHandshakeAgeMs: 0,
        lastAuthenticatedPacketAgeMs: 1200, endpointResolutionFailed: true },
    ] };
}
import type { GuiCoreHealth, GuiZeroCapabilities } from '../../src/lib/types/gui-api';
