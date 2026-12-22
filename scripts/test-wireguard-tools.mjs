import assert from 'node:assert/strict';
import {
  deriveWireGuardPublicKey,
  generateWireGuardKeypair,
  generateWireGuardPresharedKey,
  x25519,
} from '../src/lib/features/endpoints/wireguard-keys.ts';
import {
  formatWireGuardConf,
  parseWireGuardConf,
} from '../src/lib/features/endpoints/wireguard-conf.ts';
import {
  cleanUserEndpointForSave,
  createTailscaleEndpoint,
  createWireGuardEndpoint,
  formatWireGuardReserved,
  parseWireGuardReserved,
} from '../src/lib/features/endpoints/library.ts';

function hexToBytes(hex) {
  const bytes = new Uint8Array(hex.length / 2);
  for (let i = 0; i < bytes.length; i += 1) {
    bytes[i] = Number.parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  }
  return bytes;
}

function bytesToHex(bytes) {
  return [...bytes].map((b) => b.toString(16).padStart(2, '0')).join('');
}

// RFC 7748 §6.1 official test vectors (Alice and Bob)
{
  const alicePriv = hexToBytes('77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a');
  const alicePubExpected = '8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a';
  const base = new Uint8Array(32);
  base[0] = 9;
  assert.equal(bytesToHex(x25519(alicePriv, base)), alicePubExpected);

  const bobPriv = hexToBytes('5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb');
  const bobPubExpected = 'de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f';
  assert.equal(bytesToHex(x25519(bobPriv, base)), bobPubExpected);

  const sharedExpected = '4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742';
  assert.equal(bytesToHex(x25519(alicePriv, hexToBytes(bobPubExpected))), sharedExpected);
  assert.equal(bytesToHex(x25519(bobPriv, hexToBytes(alicePubExpected))), sharedExpected);

  const alicePrivB64 = Buffer.from(alicePriv).toString('base64');
  const alicePubB64 = Buffer.from(hexToBytes(alicePubExpected)).toString('base64');
  assert.equal(deriveWireGuardPublicKey(alicePrivB64), alicePubB64);
  assert.equal(deriveWireGuardPublicKey('not-a-key'), null);

  const generated = generateWireGuardKeypair();
  assert.equal(generated.privateKey.length, 44);
  assert.equal(generated.publicKey.length, 44);
  assert.equal(deriveWireGuardPublicKey(generated.privateKey), generated.publicKey);
  assert.equal(generateWireGuardPresharedKey().length, 44);
}

// wg-quick .conf import + export round-trip (DNS search domains stay distinct from split-DNS domains)
{
  const conf = `
# Home WireGuard
[Interface]
PrivateKey = ${Buffer.alloc(32, 7).toString('base64')}
Address = 10.66.0.2/32, fd66::2/128
MTU = 1380
ListenPort = 51820
DNS = 10.66.0.1, search.test
PostUp = iptables -A FORWARD -i %i -j ACCEPT

[Peer]
PublicKey = ${Buffer.alloc(32, 9).toString('base64')}
PresharedKey = ${Buffer.alloc(32, 11).toString('base64')}
Endpoint = vpn.example.com:51820
AllowedIPs = 10.66.0.0/24, 192.168.50.0/24
PersistentKeepalive = 25
`;

  const { endpoint, warnings } = parseWireGuardConf(conf, 'home-wg');
  assert.equal(endpoint.tag, 'home-wg');
  assert.equal(endpoint.directions.inbound, true);
  assert.equal(endpoint.directions.outbound, true);
  assert.deepEqual(endpoint.listen, { address: '0.0.0.0', port: 51820 });
  assert.equal(endpoint.protocol.type, 'wireguard');
  assert.deepEqual(endpoint.protocol.addresses, ['10.66.0.2/32', 'fd66::2/128']);
  assert.equal(endpoint.protocol.mtu, 1380);
  assert.equal(endpoint.protocol.peers.length, 1);
  assert.equal(endpoint.protocol.peers[0].keepalive_secs, 25);
  assert.equal(endpoint.protocol.peers[0].pre_shared_key, Buffer.alloc(32, 11).toString('base64'));
  assert.deepEqual(endpoint.dns, {
    servers: ['10.66.0.1'],
    search_domains: ['search.test'],
    use_as_default: false,
  });
  assert.deepEqual(endpoint.policy, {
    capture_cidrs: ['10.66.0.0/24', '192.168.50.0/24'],
  });
  assert.equal(warnings.length, 1);
  assert.match(warnings[0], /postup/i);

  // Add split-DNS dispatch domain separately from search domain and verify export does not conflate them
  const withSplitDns = {
    ...endpoint,
    policy: {
      ...endpoint.policy,
      dns_domains: ['corp.test'],
    },
  };
  const exported = formatWireGuardConf(withSplitDns);
  assert.match(exported, /\[Interface\]/);
  assert.match(exported, /MTU = 1380/);
  assert.match(exported, /ListenPort = 51820/);
  assert.match(exported, /DNS = 10\.66\.0\.1, search\.test/);
  assert.doesNotMatch(exported, /corp\.test/);
  assert.match(exported, /PresharedKey = /);
  assert.match(exported, /PersistentKeepalive = 25/);

  const reparsed = parseWireGuardConf(exported, 'home-wg');
  assert.deepEqual(reparsed.endpoint.protocol, endpoint.protocol);
  assert.deepEqual(reparsed.endpoint.dns, endpoint.dns);
  assert.equal(reparsed.endpoint.policy?.dns_domains, undefined);
}

// Omitted AllowedIPs must NEVER silently widen peer authorization to 0.0.0.0/0, ::/0
{
  const confWithoutAllowedIps = `
[Interface]
PrivateKey = ${Buffer.alloc(32, 3).toString('base64')}
Address = 10.77.0.2/32

[Peer]
PublicKey = ${Buffer.alloc(32, 4).toString('base64')}
Endpoint = vpn.example.com:51820
`;
  const { endpoint, warnings } = parseWireGuardConf(confWithoutAllowedIps, 'narrow-wg');
  assert.deepEqual(endpoint.protocol.peers[0].allowed_ips, []);
  assert.equal(endpoint.policy, undefined);
  assert.ok(warnings.some((w) => w.includes('AllowedIPs')));
}

// Explicit 0.0.0.0/0, ::/0 in AllowedIPs is preserved on peer without auto-injecting global capture routes
{
  const confWithExplicitDefault = `
[Interface]
PrivateKey = ${Buffer.alloc(32, 5).toString('base64')}
Address = 10.88.0.2/32

[Peer]
PublicKey = ${Buffer.alloc(32, 6).toString('base64')}
Endpoint = vpn.example.com:51820
AllowedIPs = 0.0.0.0/0, ::/0
`;
  const { endpoint, warnings } = parseWireGuardConf(confWithExplicitDefault, 'full-wg');
  assert.deepEqual(endpoint.protocol.peers[0].allowed_ips, ['0.0.0.0/0', '::/0']);
  assert.equal(endpoint.policy, undefined);
  assert.equal(warnings.length, 0);
}

// Reject invalid .conf inputs
{
  assert.throws(() => parseWireGuardConf('[Peer]\nPublicKey = abc'), /\[Interface\]/);
  assert.throws(() => parseWireGuardConf('[Interface]\nAddress = 10.0.0.2/32'), /PrivateKey/);
}

// WireGuard reserved bytes parsing + Tailscale enable_portmap backward-compatible omission
{
  assert.equal(parseWireGuardReserved(''), undefined);
  assert.deepEqual(parseWireGuardReserved('1, 2, 3'), [1, 2, 3]);
  assert.deepEqual(parseWireGuardReserved('[10, 20, 255]'), [10, 20, 255]);
  assert.deepEqual(parseWireGuardReserved('AQID'), [1, 2, 3]);
  assert.equal(parseWireGuardReserved('1, 2'), null);
  assert.equal(parseWireGuardReserved('1, 2, 256'), null);
  assert.equal(parseWireGuardReserved('not-b64!'), null);
  assert.equal(formatWireGuardReserved([1, 2, 3]), '1, 2, 3');
  assert.equal(formatWireGuardReserved(undefined), '');

  const wg = createWireGuardEndpoint();
  wg.tag = 'wg-warp';
  wg.protocol.peers[0].reserved = [1, 2, 3];
  const cleanedWg = cleanUserEndpointForSave(wg);
  assert.deepEqual(cleanedWg.protocol.peers[0].reserved, [1, 2, 3]);

  const tsDefault = createTailscaleEndpoint();
  tsDefault.tag = 'ts-default';
  tsDefault.protocol.enable_portmap = true;
  const cleanedTsDefault = cleanUserEndpointForSave(tsDefault);
  assert.equal('enable_portmap' in cleanedTsDefault.protocol, false);

  const tsOff = createTailscaleEndpoint();
  tsOff.tag = 'ts-off';
  tsOff.protocol.enable_portmap = false;
  const cleanedTsOff = cleanUserEndpointForSave(tsOff);
  assert.equal(cleanedTsOff.protocol.enable_portmap, false);

  const bidirectional = createWireGuardEndpoint();
  bidirectional.tag = 'wg-both';
  bidirectional.directions = { inbound: true, outbound: true };
  bidirectional.policy = { capture_cidrs: ['192.168.1.0/24'], capture_mode: 'preserve_source' };
  assert.equal(
    cleanUserEndpointForSave(bidirectional).policy.capture_mode,
    'preserve_source',
  );
  assert.equal(
    'capture_mode' in
      cleanUserEndpointForSave({
        ...bidirectional,
        directions: { inbound: false, outbound: true },
      }).policy,
    false,
    'outbound-only endpoints must fall back to the translate default',
  );
  assert.equal(
    'capture_mode' in
      cleanUserEndpointForSave({
        ...bidirectional,
        policy: { capture_cidrs: ['192.168.1.0/24'], capture_mode: 'translate' },
      }).policy,
    false,
  );
}

console.log('wireguard-tools: ok');
