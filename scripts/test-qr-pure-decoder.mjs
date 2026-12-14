import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
	__qrInternals,
	decodeQrFromImageData,
	decodeQrMatrix,
} from '../src/lib/features/mobile-v2/qr-pure-decoder.ts';

// ── Minimal ISO/IEC 18004 QR Encoder (Test Harness Only) ──

const GF_EXP = new Uint8Array(512);
const GF_LOG = new Uint8Array(256);
{
	let x = 1;
	for (let i = 0; i < 255; i += 1) {
		GF_EXP[i] = x;
		GF_LOG[x] = i;
		x <<= 1;
		if (x & 0x100) x ^= 0x11d;
	}
	for (let i = 255; i < 512; i += 1) GF_EXP[i] = GF_EXP[i - 255];
}

function gfMul(a, b) {
	return a === 0 || b === 0 ? 0 : GF_EXP[GF_LOG[a] + GF_LOG[b]];
}

function rsEncode(data, ecCount) {
	// Generator polynomial: prod_{i=0}^{ecCount-1} (x - alpha^i)
	let gen = [1];
	for (let i = 0; i < ecCount; i += 1) {
		const next = new Array(gen.length + 1).fill(0);
		for (let j = 0; j < gen.length; j += 1) {
			next[j] ^= gen[j];
			next[j + 1] ^= gfMul(gen[j], GF_EXP[i]);
		}
		gen = next;
	}
	const rem = new Uint8Array(ecCount);
	for (let i = 0; i < data.length; i += 1) {
		const factor = data[i] ^ rem[0];
		for (let j = 0; j < ecCount - 1; j += 1) rem[j] = rem[j + 1];
		rem[ecCount - 1] = 0;
		for (let j = 0; j < ecCount; j += 1) {
			rem[j] ^= gfMul(gen[j + 1], factor);
		}
	}
	return rem;
}

function formatBitsFor(ecLevelIndex, mask) {
	// ecLevelIndex: 0=L(01), 1=M(00), 2=Q(11), 3=H(10)
	const ecBits = [1, 0, 3, 2][ecLevelIndex];
	const data = (ecBits << 3) | mask;
	let d = data << 10;
	for (let i = 4; i >= 0; i -= 1) {
		if (d & (1 << (i + 10))) d ^= 0x537 << i;
	}
	return ((data << 10) | d) ^ 0x5412;
}

function versionBitsFor(version) {
	let d = version << 12;
	for (let i = 5; i >= 0; i -= 1) {
		if (d & (1 << (i + 12))) d ^= 0x1f25 << i;
	}
	return (version << 12) | d;
}

function isMasked(mask, r, c) {
	switch (mask) {
		case 0: return ((r + c) & 1) === 0;
		case 1: return (r & 1) === 0;
		case 2: return c % 3 === 0;
		case 3: return (r + c) % 3 === 0;
		case 4: return (((r >> 1) + Math.floor(c / 3)) & 1) === 0;
		case 5: return ((r * c) & 1) + ((r * c) % 3) === 0;
		case 6: return ((((r * c) & 1) + ((r * c) % 3)) & 1) === 0;
		case 7: return ((((r + c) & 1) + ((r * c) % 3)) & 1) === 0;
		default: return false;
	}
}

function encodeQrMatrix(text, options = {}) {
	const ecLevelIndex = options.ecLevel ?? 1; // 0=L, 1=M, 2=Q, 3=H
	const mask = options.mask ?? 2;
	const mode = options.mode ?? 'byte';
	const utf8Bytes = new TextEncoder().encode(text);

	// Choose smallest version fitting payload
	let version = options.version ?? 1;
	for (let v = version; v <= 40; v += 1) {
		const [, g1Count, g1Data, g2Count, g2Data] = __qrInternals.EC_TABLE_LMQH[v - 1][ecLevelIndex];
		const capacityBytes = g1Count * g1Data + g2Count * g2Data;
		const countBits = mode === 'numeric' ? (v <= 9 ? 10 : 12) : mode === 'alphanumeric' ? (v <= 9 ? 9 : 11) : (v <= 9 ? 8 : 16);
		const payloadBits =
			mode === 'numeric'
				? Math.floor(text.length / 3) * 10 + (text.length % 3 === 2 ? 7 : text.length % 3 === 1 ? 4 : 0)
				: mode === 'alphanumeric'
					? Math.floor(text.length / 2) * 11 + (text.length % 2 === 1 ? 6 : 0)
					: utf8Bytes.length * 8;
		if (4 + countBits + payloadBits <= capacityBytes * 8) {
			version = v;
			break;
		}
	}

	const [ecPerBlock, g1Count, g1Data, g2Count, g2Data] =
		__qrInternals.EC_TABLE_LMQH[version - 1][ecLevelIndex];
	const totalDataBytes = g1Count * g1Data + g2Count * g2Data;

	const bits = [];
	const pushBits = (val, len) => {
		for (let i = len - 1; i >= 0; i -= 1) bits.push((val >>> i) & 1);
	};

	if (mode === 'numeric') {
		pushBits(1, 4);
		pushBits(text.length, version <= 9 ? 10 : version <= 26 ? 12 : 14);
		for (let i = 0; i < text.length; i += 3) {
			const chunk = text.slice(i, i + 3);
			pushBits(Number.parseInt(chunk, 10), chunk.length === 3 ? 10 : chunk.length === 2 ? 7 : 4);
		}
	} else if (mode === 'alphanumeric') {
		const TABLE = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:';
		pushBits(2, 4);
		pushBits(text.length, version <= 9 ? 9 : version <= 26 ? 11 : 13);
		for (let i = 0; i < text.length; i += 2) {
			if (i + 1 < text.length) {
				pushBits(TABLE.indexOf(text[i]) * 45 + TABLE.indexOf(text[i + 1]), 11);
			} else {
				pushBits(TABLE.indexOf(text[i]), 6);
			}
		}
	} else {
		if (options.withEciUtf8) {
			pushBits(7, 4);
			pushBits(26, 8);
		}
		pushBits(4, 4);
		pushBits(utf8Bytes.length, version <= 9 ? 8 : 16);
		for (const b of utf8Bytes) pushBits(b, 8);
	}

	// Terminator + pad to byte boundary + 0xEC / 0x11 pad bytes
	const terminatorLen = Math.min(4, totalDataBytes * 8 - bits.length);
	pushBits(0, terminatorLen);
	while (bits.length % 8 !== 0) bits.push(0);
	const dataBytes = new Uint8Array(totalDataBytes);
	for (let i = 0; i < bits.length / 8; i += 1) {
		let b = 0;
		for (let j = 0; j < 8; j += 1) b = (b << 1) | bits[i * 8 + j];
		dataBytes[i] = b;
	}
	let padToggle = 0;
	for (let i = bits.length / 8; i < totalDataBytes; i += 1) {
		dataBytes[i] = padToggle === 0 ? 0xec : 0x11;
		padToggle ^= 1;
	}

	// Split into blocks + compute RS EC + interleave
	const blocks = [];
	let offset = 0;
	for (let i = 0; i < g1Count; i += 1) {
		const d = dataBytes.slice(offset, offset + g1Data);
		offset += g1Data;
		blocks.push({ data: d, ec: rsEncode(d, ecPerBlock) });
	}
	for (let i = 0; i < g2Count; i += 1) {
		const d = dataBytes.slice(offset, offset + g2Data);
		offset += g2Data;
		blocks.push({ data: d, ec: rsEncode(d, ecPerBlock) });
	}

	const interleaved = [];
	const maxData = Math.max(g1Data, g2Data);
	for (let i = 0; i < maxData; i += 1) {
		for (const block of blocks) {
			if (i < block.data.length) interleaved.push(block.data[i]);
		}
	}
	for (let i = 0; i < ecPerBlock; i += 1) {
		for (const block of blocks) {
			interleaved.push(block.ec[i]);
		}
	}

	const dim = version * 4 + 17;
	const matrix = new Uint8Array(dim * dim);
	const funcMask = __qrInternals.buildFunctionMask(version, dim);

	const setFinder = (x0, y0) => {
		for (let dy = -1; dy <= 7; dy += 1) {
			for (let dx = -1; dx <= 7; dx += 1) {
				const x = x0 + dx;
				const y = y0 + dy;
				if (x < 0 || x >= dim || y < 0 || y >= dim) continue;
				const dark =
					dx >= 0 && dx <= 6 && dy >= 0 && dy <= 6 &&
					(dx === 0 || dx === 6 || dy === 0 || dy === 6 || (dx >= 2 && dx <= 4 && dy >= 2 && dy <= 4));
				matrix[y * dim + x] = dark ? 1 : 0;
			}
		}
	};
	setFinder(0, 0);
	setFinder(dim - 7, 0);
	setFinder(0, dim - 7);

	// Timing patterns
	for (let i = 8; i < dim - 8; i += 1) {
		const bit = (i & 1) === 0 ? 1 : 0;
		matrix[6 * dim + i] = bit;
		matrix[i * dim + 6] = bit;
	}
	// Dark module
	matrix[(dim - 8) * dim + 8] = 1;

	// Alignment patterns
	const centers = __qrInternals.ALIGNMENT_CENTERS[version];
	for (let i = 0; i < centers.length; i += 1) {
		for (let j = 0; j < centers.length; j += 1) {
			if (
				(i === 0 && j === 0) ||
				(i === 0 && j === centers.length - 1) ||
				(i === centers.length - 1 && j === 0)
			) {
				continue;
			}
			const cy = centers[i];
			const cx = centers[j];
			for (let dy = -2; dy <= 2; dy += 1) {
				for (let dx = -2; dx <= 2; dx += 1) {
					const dark = Math.max(Math.abs(dx), Math.abs(dy)) !== 1;
					matrix[(cy + dy) * dim + (cx + dx)] = dark ? 1 : 0;
				}
			}
		}
	}

	// Format info
	const fBits = formatBitsFor(ecLevelIndex, mask);
	for (let i = 0; i <= 5; i += 1) matrix[i * dim + 8] = (fBits >>> (14 - i)) & 1;
	matrix[7 * dim + 8] = (fBits >>> 8) & 1;
	matrix[8 * dim + 8] = (fBits >>> 7) & 1;
	matrix[8 * dim + 7] = (fBits >>> 6) & 1;
	for (let i = 0; i <= 5; i += 1) matrix[8 * dim + (5 - i)] = (fBits >>> (5 - i)) & 1;

	for (let i = 0; i < 8; i += 1) matrix[8 * dim + (dim - 1 - i)] = (fBits >>> (14 - i)) & 1;
	for (let i = 0; i < 7; i += 1) matrix[(dim - 7 + i) * dim + 8] = (fBits >>> (6 - i)) & 1;

	// Version info for v >= 7
	if (version >= 7) {
		const vBits = versionBitsFor(version);
		let k = 17;
		for (let y = 5; y >= 0; y -= 1) {
			for (let x = dim - 9; x >= dim - 11; x -= 1) {
				const bit = (vBits >>> k) & 1;
				matrix[y * dim + x] = bit;
				matrix[x * dim + y] = bit;
				k -= 1;
			}
		}
	}

	// Place interleaved data + EC bits in zigzag order with mask
	let bitIdx = 0;
	let goingUp = true;
	for (let right = dim - 1; right >= 1; right -= 2) {
		if (right === 6) right = 5;
		for (let step = 0; step < dim; step += 1) {
			const row = goingUp ? dim - 1 - step : step;
			for (let colOff = 0; colOff < 2; colOff += 1) {
				const col = right - colOff;
				const idx = row * dim + col;
				if (funcMask[idx] === 1) continue;
				const rawBit =
					bitIdx < interleaved.length * 8
						? (interleaved[bitIdx >> 3] >>> (7 - (bitIdx & 7))) & 1
						: 0;
				bitIdx += 1;
				matrix[idx] = isMasked(mask, row, col) ? rawBit ^ 1 : rawBit;
			}
		}
		goingUp = !goingUp;
	}

	return { matrix, dim, version };
}

function renderQrToRgba(matrix, dim, options = {}) {
	const scale = options.scale ?? 6;
	const quiet = options.quiet ?? 4;
	const angleDeg = options.angleDeg ?? 0;
	const skewX = options.skewX ?? 0;
	const gradient = options.gradient ?? false;
	const invert = options.invert ?? false;

	const baseSize = (dim + quiet * 2) * scale;
	const pad = angleDeg !== 0 || skewX !== 0 ? Math.ceil(baseSize * 0.25) : 0;
	const width = baseSize + pad * 2;
	const height = baseSize + pad * 2;
	const data = new Uint8ClampedArray(width * height * 4);

	const rad = (angleDeg * Math.PI) / 180;
	const cos = Math.cos(rad);
	const sin = Math.sin(rad);
	const cx = width / 2;
	const cy = height / 2;

	for (let y = 0; y < height; y += 1) {
		for (let x = 0; x < width; x += 1) {
			const dx = x - cx;
			const dy = y - cy;
			// Inverse transform back into QR coordinate space
			const rx = dx * cos + dy * sin;
			const ry = -dx * sin + dy * cos;
			const perspectiveFactor = 1 + (skewX * ry) / baseSize;
			const ux = rx / perspectiveFactor + baseSize / 2;
			const uy = ry / perspectiveFactor + baseSize / 2;
			const mx = Math.floor(ux / scale) - quiet;
			const my = Math.floor(uy / scale) - quiet;

			let dark = false;
			if (mx >= 0 && mx < dim && my >= 0 && my < dim) {
				dark = matrix[my * dim + mx] === 1;
			}
			if (invert) dark = !dark;

			let lum = dark ? 18 : 242;
			if (gradient) {
				// Simulate uneven indoor camera lighting across the frame
				const shift = Math.round(((x / width) * 90) - 45 + ((y / height) * 50) - 25);
				lum = Math.max(0, Math.min(255, lum + shift));
			}

			const off = (y * width + x) * 4;
			data[off] = lum;
			data[off + 1] = lum;
			data[off + 2] = lum;
			data[off + 3] = 255;
		}
	}

	return { data, width, height };
}

// ── Tests ──

test('ISO/IEC 18004 EC_TABLE_LMQH matches exact geometric matrix capacity for all versions 1..40', () => {
	assert.equal(__qrInternals.EC_TABLE_LMQH.length, 40);
	for (let version = 1; version <= 40; version += 1) {
		const dim = version * 4 + 17;
		const funcMask = __qrInternals.buildFunctionMask(version, dim);
		let dataBits = 0;
		for (let i = 0; i < funcMask.length; i += 1) {
			if (funcMask[i] === 0) dataBits += 1;
		}
		const expectedTotalCodewords = Math.floor(dataBits / 8);
		for (let ec = 0; ec < 4; ec += 1) {
			const [ecPerBlock, g1Count, g1Data, g2Count, g2Data] =
				__qrInternals.EC_TABLE_LMQH[version - 1][ec];
			const actualTotalCodewords =
				g1Count * (g1Data + ecPerBlock) + g2Count * (g2Data + ecPerBlock);
			assert.equal(
				actualTotalCodewords,
				expectedTotalCodewords,
				`Version ${version} EC ${ec} total codewords mismatch`,
			);
		}
	}
});

test('decodeQrFromImageData decodes Byte, UTF-8 Chinese, URLs, and proxy URIs across Versions 1-10 and all EC levels L/M/Q/H', () => {
	const cases = [
		{ text: 'https://sub.example.test/api/v1/client/subscribe?token=demo123', ecLevel: 0, mask: 0, scale: 5 },
		{ text: 'ss://YWVzLTI1Ni1nY206ZGVtbw@node.example.test:8388#%E9%A6%99%E6%B8%AF%E8%8A%82%E7%82%B9-01', ecLevel: 1, mask: 1, scale: 4 },
		{ text: 'vless://00000000-0000-0000-0000-000000000000@edge.example.test:443?encryption=none&security=tls&type=ws#日本高速节点', ecLevel: 2, mask: 3, scale: 4, withEciUtf8: true },
		{ text: 'vmess://eyJ2IjoiMiIsInBzIjoi5paw5Yqg5Z2hIiwib3V0IjoiZGVtbyJ9', ecLevel: 3, mask: 5, scale: 5 },
		{ text: 'https://example.test/' + 'segment-'.repeat(35) + 'end', ecLevel: 1, mask: 7, scale: 3 }, // Version 10+ (tests version info BCH >= 7)
		{ text: '12345678901234567890', ecLevel: 1, mask: 4, mode: 'numeric', scale: 6 },
		{ text: 'HTTPS://SUB.EXAMPLE.TEST/CFG-01', ecLevel: 2, mask: 6, mode: 'alphanumeric', scale: 5 },
	];

	for (const tc of cases) {
		const { matrix, dim, version } = encodeQrMatrix(tc.text, tc);
		assert.equal(decodeQrMatrix(matrix, dim), tc.text, `matrix decode failed (v${version})`);
		const img = renderQrToRgba(matrix, dim, { scale: tc.scale });
		const decoded = decodeQrFromImageData(img);
		assert.equal(decoded, tc.text, `RGBA decode failed for v${version} (${tc.text.slice(0, 30)}...)`);
	}
});

test('decodeQrFromImageData survives rotation, perspective skew, uneven lighting gradient, inverted polarity, and bit errors', () => {
	const payload = 'https://sub.example.test/clash?profile=hk-01&name=香港直连';
	const { matrix, dim } = encodeQrMatrix(payload, { ecLevel: 2, mask: 2 });

	// 1. Rotated 12 degrees + uneven lighting gradient
	const rotatedImg = renderQrToRgba(matrix, dim, { scale: 6, angleDeg: 12, gradient: true });
	assert.equal(decodeQrFromImageData(rotatedImg), payload, 'rotated + gradient QR failed');

	// 2. Rotated 90 / 180 / 270 degrees
	for (const deg of [90, 180, 270]) {
		const rot = renderQrToRgba(matrix, dim, { scale: 5, angleDeg: deg });
		assert.equal(decodeQrFromImageData(rot), payload, `rotated ${deg} deg QR failed`);
	}

	// 3. Projective perspective skew + rotation + uneven brightness
	const skewedImg = renderQrToRgba(matrix, dim, { scale: 6, angleDeg: -8, skewX: 0.22, gradient: true });
	assert.equal(decodeQrFromImageData(skewedImg), payload, 'perspective skewed QR failed');

	// 4. Inverted dark-mode QR (white modules on black background)
	const invertedImg = renderQrToRgba(matrix, dim, { scale: 5, invert: true });
	assert.equal(decodeQrFromImageData(invertedImg), payload, 'inverted QR failed');

	// 5. Reed-Solomon error correction: flip 5 data modules inside the matrix and verify exact recovery
	const corrupted = new Uint8Array(matrix);
	for (let k = 0; k < 5; k += 1) {
		const x = dim - 2 - k * 2;
		const y = dim - 2 - k;
		corrupted[y * dim + x] ^= 1;
	}
	assert.equal(decodeQrMatrix(corrupted, dim), payload, 'RS error correction failed');
	const corruptedImg = renderQrToRgba(corrupted, dim, { scale: 5 });
	assert.equal(decodeQrFromImageData(corruptedImg), payload, 'RS error correction on RGBA failed');
});

test('decodeQrFromImageData cleanly returns null on blank/noise images without throwing', () => {
	const blank = { data: new Uint8ClampedArray(200 * 200 * 4).fill(255), width: 200, height: 200 };
	assert.equal(decodeQrFromImageData(blank), null);
	const tiny = { data: new Uint8ClampedArray(10 * 10 * 4), width: 10, height: 10 };
	assert.equal(decodeQrFromImageData(tiny), null);
});
