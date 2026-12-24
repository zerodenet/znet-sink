// Zero's canonical WireGuard peer_id contains the entire base64 public key.
// Keep that identity out of labels and overview metadata, even without public_key.
export function wireGuardPeerAlias(value: unknown): string | null {
  const id = typeof value === 'string' ? value.trim() : '';
  return !id || /^(?:wireguard:)?[A-Za-z0-9+/]{43}=?$/i.test(id) ? null : id;
}

export function wireGuardPeerLabel(index: number, id: unknown): string {
  return wireGuardPeerAlias(id) ?? `Peer ${index + 1}`;
}
