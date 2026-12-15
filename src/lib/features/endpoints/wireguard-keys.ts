/**
 * Pure RFC 7748 X25519 WireGuard key generation and public-key derivation.
 *
 * Uses constant-structure Montgomery ladder over F_p (p = 2^255 - 19) with
 * basepoint u = 9 so users can generate WireGuard keypairs or copy their
 * derived public key immediately in the desktop/mobile UI without external
 * dependencies or kernel roundtrips.
 */

const P = (1n << 255n) - 19n;
const A24 = 121665n;

function mod(a: bigint): bigint {
  const r = a % P;
  return r >= 0n ? r : r + P;
}

function modPow(base: bigint, exp: bigint): bigint {
  let result = 1n;
  let b = mod(base);
  let e = exp;
  while (e > 0n) {
    if (e & 1n) result = (result * b) % P;
    b = (b * b) % P;
    e >>= 1n;
  }
  return result;
}

function decodeLittleEndian(bytes: Uint8Array): bigint {
  let result = 0n;
  for (let i = 0; i < 32; i += 1) {
    result |= BigInt(bytes[i]) << BigInt(8 * i);
  }
  return result;
}

function encodeLittleEndian(value: bigint): Uint8Array {
  const out = new Uint8Array(32);
  let v = mod(value);
  for (let i = 0; i < 32; i += 1) {
    out[i] = Number(v & 0xffn);
    v >>= 8n;
  }
  return out;
}

function clampScalar(bytes: Uint8Array): Uint8Array {
  const k = new Uint8Array(bytes);
  k[0] &= 248;
  k[31] &= 127;
  k[31] |= 64;
  return k;
}

/** RFC 7748 §5 X25519(k, u). */
export function x25519(scalarBytes: Uint8Array, uBytes: Uint8Array): Uint8Array {
  if (scalarBytes.length !== 32 || uBytes.length !== 32) {
    throw new Error('X25519 inputs must be 32 bytes');
  }
  const k = decodeLittleEndian(clampScalar(scalarBytes));
  const uMasked = new Uint8Array(uBytes);
  uMasked[31] &= 127;
  const x1 = mod(decodeLittleEndian(uMasked));

  let x2 = 1n;
  let z2 = 0n;
  let x3 = x1;
  let z3 = 1n;
  let swap = 0n;

  for (let t = 254n; t >= 0n; t -= 1n) {
    const kt = (k >> t) & 1n;
    swap ^= kt;
    if (swap === 1n) {
      [x2, x3] = [x3, x2];
      [z2, z3] = [z3, z2];
    }
    swap = kt;

    const A = mod(x2 + z2);
    const AA = mod(A * A);
    const B = mod(x2 - z2);
    const BB = mod(B * B);
    const E = mod(AA - BB);
    const C = mod(x3 + z3);
    const D = mod(x3 - z3);
    const DA = mod(D * A);
    const CB = mod(C * B);
    const x3Next = mod((DA + CB) * (DA + CB));
    const z3Next = mod(x1 * mod((DA - CB) * (DA - CB)));
    const x2Next = mod(AA * BB);
    const z2Next = mod(E * mod(AA + mod(A24 * E)));

    x2 = x2Next;
    z2 = z2Next;
    x3 = x3Next;
    z3 = z3Next;
  }

  if (swap === 1n) {
    [x2, x3] = [x3, x2];
    [z2, z3] = [z3, z2];
  }

  const res = mod(x2 * modPow(z2, P - 2n));
  return encodeLittleEndian(res);
}

const BASEPOINT = new Uint8Array(32);
BASEPOINT[0] = 9;

function bytesToBase64(bytes: Uint8Array): string {
  if (typeof Buffer !== 'undefined') {
    return Buffer.from(bytes).toString('base64');
  }
  let binary = '';
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary);
}

function base64ToBytes(encoded: string): Uint8Array | null {
  const trimmed = encoded.trim();
  if (!trimmed || trimmed.length !== 44 || !trimmed.endsWith('=')) return null;
  try {
    if (typeof Buffer !== 'undefined') {
      const buf = Buffer.from(trimmed, 'base64');
      if (buf.length !== 32 || buf.toString('base64') !== trimmed) return null;
      return new Uint8Array(buf);
    }
    const binary = atob(trimmed);
    if (binary.length !== 32) return null;
    const out = new Uint8Array(32);
    for (let i = 0; i < 32; i += 1) out[i] = binary.charCodeAt(i);
    return bytesToBase64(out) === trimmed ? out : null;
  } catch {
    return null;
  }
}

export function deriveWireGuardPublicKey(privateKeyBase64: string): string | null {
  const priv = base64ToBytes(privateKeyBase64);
  if (!priv) return null;
  return bytesToBase64(x25519(priv, BASEPOINT));
}

export function generateWireGuardKeypair(): { privateKey: string; publicKey: string } {
  const raw = new Uint8Array(32);
  crypto.getRandomValues(raw);
  const clamped = clampScalar(raw);
  const privateKey = bytesToBase64(clamped);
  const publicKey = bytesToBase64(x25519(clamped, BASEPOINT));
  return { privateKey, publicKey };
}

export function generateWireGuardPresharedKey(): string {
  const raw = new Uint8Array(32);
  crypto.getRandomValues(raw);
  return bytesToBase64(raw);
}
