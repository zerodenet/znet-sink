/**
 * Zero-dependency pure TypeScript ISO/IEC 18004 QR Code decoder.
 *
 * Pipeline:
 * 1. Grayscale conversion + Hybrid local adaptive binarization (with Otsu & inverted fallbacks)
 * 2. 1:1:3:1:1 finder pattern detection, cross-check refinement, and 3-corner geometry selection
 * 3. Module-size & dimension estimation + bottom-right alignment pattern refinement
 * 4. 3x3 projective homography (perspective transform) sampling
 * 5. 15-bit BCH Format Info & 18-bit BCH Version Info decoding + all 8 mask patterns
 * 6. Full Version 1-40 (L/M/Q/H) de-interleaving + GF(256) Reed-Solomon error correction
 * 7. Numeric, Alphanumeric, Byte (UTF-8 / ECI), Kanji, Structured Append, and FNC1 segment decoding
 */

export interface QrImageDataLike {
	data: Uint8ClampedArray | Uint8Array;
	width: number;
	height: number;
}

interface Point {
	x: number;
	y: number;
}

interface FinderCenter {
	x: number;
	y: number;
	moduleSize: number;
	count: number;
}

// ISO/IEC 18004 EC level index: 0=M(00), 1=L(01), 2=H(10), 3=Q(11) matching 2-bit format bits.
type EcLevelIndex = 0 | 1 | 2 | 3;

// Alignment pattern center coordinates for versions 1..40 (index 0 unused).
const ALIGNMENT_CENTERS: readonly (readonly number[])[] = [
	[],
	[],
	[6, 18],
	[6, 22],
	[6, 26],
	[6, 30],
	[6, 34],
	[6, 22, 38],
	[6, 24, 42],
	[6, 26, 46],
	[6, 28, 50],
	[6, 30, 54],
	[6, 32, 58],
	[6, 34, 62],
	[6, 26, 46, 66],
	[6, 26, 48, 70],
	[6, 26, 50, 74],
	[6, 30, 54, 78],
	[6, 30, 56, 82],
	[6, 30, 58, 86],
	[6, 34, 62, 90],
	[6, 28, 50, 72, 94],
	[6, 26, 50, 74, 98],
	[6, 30, 54, 78, 102],
	[6, 28, 54, 80, 106],
	[6, 32, 58, 84, 110],
	[6, 30, 58, 86, 114],
	[6, 34, 62, 90, 118],
	[6, 26, 50, 74, 98, 122],
	[6, 30, 54, 78, 102, 126],
	[6, 26, 52, 78, 104, 130],
	[6, 30, 56, 82, 108, 134],
	[6, 34, 60, 86, 112, 138],
	[6, 30, 58, 86, 114, 142],
	[6, 34, 62, 90, 118, 146],
	[6, 30, 54, 78, 102, 126, 150],
	[6, 24, 50, 76, 102, 128, 154],
	[6, 28, 54, 80, 106, 132, 158],
	[6, 32, 58, 84, 110, 136, 162],
	[6, 26, 54, 82, 110, 138, 166],
	[6, 30, 58, 86, 114, 142, 170],
];

// ISO/IEC 18004 Table 9: [ecCodewordsPerBlock, g1Blocks, g1DataCodewords, g2Blocks, g2DataCodewords]
// Indexed by [version - 1][ecLevel] where ecLevel order is [L, M, Q, H].
type EcSpec = readonly [number, number, number, number, number];
const EC_TABLE_LMQH: readonly (readonly [EcSpec, EcSpec, EcSpec, EcSpec])[] = [
	// V1
	[[7, 1, 19, 0, 0], [10, 1, 16, 0, 0], [13, 1, 13, 0, 0], [17, 1, 9, 0, 0]],
	// V2
	[[10, 1, 34, 0, 0], [16, 1, 28, 0, 0], [22, 1, 22, 0, 0], [28, 1, 16, 0, 0]],
	// V3
	[[15, 1, 55, 0, 0], [26, 1, 44, 0, 0], [18, 2, 17, 0, 0], [22, 2, 13, 0, 0]],
	// V4
	[[20, 1, 80, 0, 0], [18, 2, 32, 0, 0], [26, 2, 24, 0, 0], [16, 4, 9, 0, 0]],
	// V5
	[[26, 1, 108, 0, 0], [24, 2, 43, 0, 0], [18, 2, 15, 2, 16], [22, 2, 11, 2, 12]],
	// V6
	[[18, 2, 68, 0, 0], [16, 4, 27, 0, 0], [24, 4, 19, 0, 0], [28, 4, 15, 0, 0]],
	// V7
	[[20, 2, 78, 0, 0], [18, 4, 31, 0, 0], [18, 2, 14, 4, 15], [26, 4, 13, 1, 14]],
	// V8
	[[24, 2, 97, 0, 0], [22, 2, 38, 2, 39], [22, 4, 18, 2, 19], [26, 4, 14, 2, 15]],
	// V9
	[[30, 2, 116, 0, 0], [22, 3, 36, 2, 37], [20, 4, 16, 4, 17], [24, 4, 12, 4, 13]],
	// V10
	[[18, 2, 68, 2, 69], [26, 4, 43, 1, 44], [24, 6, 19, 2, 20], [28, 6, 15, 2, 16]],
	// V11
	[[20, 4, 81, 0, 0], [30, 1, 50, 4, 51], [28, 4, 22, 4, 23], [24, 3, 12, 8, 13]],
	// V12
	[[24, 2, 92, 2, 93], [22, 6, 36, 2, 37], [26, 4, 20, 6, 21], [28, 7, 14, 4, 15]],
	// V13
	[[26, 4, 107, 0, 0], [22, 8, 37, 1, 38], [24, 8, 20, 4, 21], [22, 12, 11, 4, 12]],
	// V14
	[[30, 3, 115, 1, 116], [24, 4, 40, 5, 41], [20, 11, 16, 5, 17], [24, 11, 12, 5, 13]],
	// V15
	[[22, 5, 87, 1, 88], [24, 5, 41, 5, 42], [30, 5, 24, 7, 25], [24, 11, 12, 7, 13]],
	// V16
	[[24, 5, 98, 1, 99], [28, 7, 45, 3, 46], [24, 15, 19, 2, 20], [30, 3, 15, 13, 16]],
	// V17
	[[28, 1, 107, 5, 108], [28, 10, 46, 1, 47], [28, 1, 22, 15, 23], [28, 2, 14, 17, 15]],
	// V18
	[[30, 5, 120, 1, 121], [26, 9, 43, 4, 44], [28, 17, 22, 1, 23], [28, 2, 14, 19, 15]],
	// V19
	[[28, 3, 113, 4, 114], [26, 3, 44, 11, 45], [26, 17, 21, 4, 22], [26, 9, 13, 16, 14]],
	// V20
	[[28, 3, 107, 5, 108], [26, 3, 41, 13, 42], [30, 15, 24, 5, 25], [28, 15, 15, 10, 16]],
	// V21
	[[28, 4, 116, 4, 117], [26, 17, 42, 0, 0], [28, 17, 22, 6, 23], [30, 19, 16, 6, 17]],
	// V22
	[[28, 2, 111, 7, 112], [28, 17, 46, 0, 0], [30, 7, 24, 16, 25], [24, 34, 13, 0, 0]],
	// V23
	[[30, 4, 121, 5, 122], [28, 4, 47, 14, 48], [30, 11, 24, 14, 25], [30, 16, 15, 14, 16]],
	// V24
	[[30, 6, 117, 4, 118], [28, 6, 45, 14, 46], [30, 11, 24, 16, 25], [30, 30, 16, 2, 17]],
	// V25
	[[26, 8, 106, 4, 107], [28, 8, 47, 13, 48], [30, 7, 24, 22, 25], [30, 22, 15, 13, 16]],
	// V26
	[[28, 10, 114, 2, 115], [28, 19, 46, 4, 47], [28, 28, 22, 6, 23], [30, 33, 16, 4, 17]],
	// V27
	[[30, 8, 122, 4, 123], [28, 22, 45, 3, 46], [30, 8, 23, 26, 24], [30, 12, 15, 28, 16]],
	// V28
	[[30, 3, 117, 10, 118], [28, 3, 45, 23, 46], [30, 4, 24, 31, 25], [30, 11, 15, 31, 16]],
	// V29
	[[30, 7, 116, 7, 117], [28, 21, 45, 7, 46], [30, 1, 23, 37, 24], [30, 19, 15, 26, 16]],
	// V30
	[[30, 5, 115, 10, 116], [28, 19, 47, 10, 48], [30, 15, 24, 25, 25], [30, 23, 15, 25, 16]],
	// V31
	[[30, 13, 115, 3, 116], [28, 2, 46, 29, 47], [30, 42, 24, 1, 25], [30, 23, 15, 28, 16]],
	// V32
	[[30, 17, 115, 0, 0], [28, 10, 46, 23, 47], [30, 10, 24, 35, 25], [30, 19, 15, 35, 16]],
	// V33
	[[30, 17, 115, 1, 116], [28, 14, 46, 21, 47], [30, 29, 24, 19, 25], [30, 11, 15, 46, 16]],
	// V34
	[[30, 13, 115, 6, 116], [28, 14, 46, 23, 47], [30, 44, 24, 7, 25], [30, 59, 16, 1, 17]],
	// V35
	[[30, 12, 121, 7, 122], [28, 12, 47, 26, 48], [30, 39, 24, 14, 25], [30, 22, 15, 41, 16]],
	// V36
	[[30, 6, 121, 14, 122], [28, 6, 47, 34, 48], [30, 46, 24, 10, 25], [30, 2, 15, 64, 16]],
	// V37
	[[30, 17, 122, 4, 123], [28, 29, 46, 14, 47], [30, 49, 24, 10, 25], [30, 24, 15, 46, 16]],
	// V38
	[[30, 4, 122, 18, 123], [28, 13, 46, 32, 47], [30, 48, 24, 14, 25], [30, 42, 15, 32, 16]],
	// V39
	[[30, 20, 117, 4, 118], [28, 40, 47, 7, 48], [30, 43, 24, 22, 25], [30, 10, 15, 67, 16]],
	// V40
	[[30, 19, 118, 6, 119], [28, 18, 47, 31, 48], [30, 34, 24, 34, 25], [30, 20, 15, 61, 16]],
];

const ALPHANUMERIC_CHARS = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ $%*+-./:';

// ── GF(256) with primitive polynomial 0x11D (x^8 + x^4 + x^3 + x^2 + 1) ──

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
	for (let i = 255; i < 512; i += 1) {
		GF_EXP[i] = GF_EXP[i - 255];
	}
}

function gfMul(a: number, b: number): number {
	if (a === 0 || b === 0) return 0;
	return GF_EXP[GF_LOG[a] + GF_LOG[b]];
}

function gfInv(a: number): number {
	if (a === 0) throw new Error('GF(256) division by zero');
	return GF_EXP[255 - GF_LOG[a]];
}

function polyTrim(p: Uint8Array): Uint8Array {
	let i = 0;
	while (i < p.length - 1 && p[i] === 0) i += 1;
	return i === 0 ? p : p.subarray(i);
}

function polyAdd(a: Uint8Array, b: Uint8Array): Uint8Array {
	const len = Math.max(a.length, b.length);
	const out = new Uint8Array(len);
	for (let i = 0; i < a.length; i += 1) out[len - a.length + i] ^= a[i];
	for (let i = 0; i < b.length; i += 1) out[len - b.length + i] ^= b[i];
	return polyTrim(out);
}

function polyScale(p: Uint8Array, scalar: number): Uint8Array {
	if (scalar === 0) return new Uint8Array([0]);
	const out = new Uint8Array(p.length);
	for (let i = 0; i < p.length; i += 1) out[i] = gfMul(p[i], scalar);
	return polyTrim(out);
}

function polyMulMonomial(p: Uint8Array, degree: number, coeff: number): Uint8Array {
	if (coeff === 0) return new Uint8Array([0]);
	const out = new Uint8Array(p.length + degree);
	for (let i = 0; i < p.length; i += 1) out[i] = gfMul(p[i], coeff);
	return polyTrim(out);
}

function polyMul(a: Uint8Array, b: Uint8Array): Uint8Array {
	const out = new Uint8Array(a.length + b.length - 1);
	for (let i = 0; i < a.length; i += 1) {
		if (a[i] === 0) continue;
		for (let j = 0; j < b.length; j += 1) {
			if (b[j] === 0) continue;
			out[i + j] ^= gfMul(a[i], b[j]);
		}
	}
	return polyTrim(out);
}

function polyEval(p: Uint8Array, x: number): number {
	if (x === 0) return p[p.length - 1];
	let acc = 0;
	for (let i = 0; i < p.length; i += 1) {
		acc = gfMul(acc, x) ^ p[i];
	}
	return acc;
}

function polyDegree(p: Uint8Array): number {
	return p.length - 1;
}

function polyIsZero(p: Uint8Array): boolean {
	return p.length === 1 && p[0] === 0;
}

function reedSolomonDecode(received: Uint8Array, ecCount: number): boolean {
	// Compute syndromes S_0..S_{ecCount-1} at alpha^0..alpha^{ecCount-1}
	const syndrome = new Uint8Array(ecCount);
	let hasError = false;
	for (let i = 0; i < ecCount; i += 1) {
		const s = polyEval(received, GF_EXP[i]);
		syndrome[ecCount - 1 - i] = s;
		if (s !== 0) hasError = true;
	}
	if (!hasError) return true;

	// Extended Euclidean Algorithm to find sigma (error locator) and omega (error evaluator)
	const xToEc = new Uint8Array(ecCount + 1);
	xToEc[0] = 1;
	let rLast: Uint8Array = xToEc;
	let r: Uint8Array = polyTrim(syndrome);
	let tLast: Uint8Array = new Uint8Array([0]);
	let t: Uint8Array = new Uint8Array([1]);

	const halfEc = ecCount >> 1;
	while (polyDegree(r) >= halfEc) {
		const rLastLast = rLast;
		const tLastLast = tLast;
		rLast = r;
		tLast = t;
		if (polyIsZero(rLast)) return false;

		r = rLastLast;
		let q: Uint8Array = new Uint8Array([0]);
		const dltInverse = gfInv(rLast[0]);
		while (polyDegree(r) >= polyDegree(rLast) && !polyIsZero(r)) {
			const degreeDiff = polyDegree(r) - polyDegree(rLast);
			const scale = gfMul(r[0], dltInverse);
			const mono = new Uint8Array(degreeDiff + 1);
			mono[0] = scale;
			q = polyAdd(q, mono);
			r = polyAdd(r, polyMulMonomial(rLast, degreeDiff, scale));
		}
		t = polyAdd(polyMul(q, tLast), tLastLast);
		if (polyDegree(r) >= polyDegree(rLast)) return false;
	}

	const sigmaTildeAtZero = t[t.length - 1];
	if (sigmaTildeAtZero === 0) return false;
	const inv = gfInv(sigmaTildeAtZero);
	const sigma = polyScale(t, inv);
	const omega = polyScale(r, inv);

	const numErrors = polyDegree(sigma);
	if (numErrors === 0 || numErrors > halfEc) return false;

	// Chien search for error locations
	const errorLocations: number[] = [];
	for (let i = 1; i < 256 && errorLocations.length < numErrors; i += 1) {
		if (polyEval(sigma, i) === 0) {
			errorLocations.push(gfInv(i));
		}
	}
	if (errorLocations.length !== numErrors) return false;

	// Forney's algorithm for error magnitudes
	for (let i = 0; i < numErrors; i += 1) {
		const xiInv = gfInv(errorLocations[i]);
		let denom = 1;
		for (let j = 0; j < numErrors; j += 1) {
			if (i !== j) {
				const term = gfMul(errorLocations[j], xiInv);
				denom = gfMul(denom, term ^ 1);
			}
		}
		if (denom === 0) return false;
		const magnitude = gfMul(polyEval(omega, xiInv), gfInv(denom));
		const position = received.length - 1 - GF_LOG[errorLocations[i]];
		if (position < 0 || position >= received.length) return false;
		received[position] ^= magnitude;
	}

	// Re-verify all syndromes are zero
	for (let i = 0; i < ecCount; i += 1) {
		if (polyEval(received, GF_EXP[i]) !== 0) return false;
	}
	return true;
}

// ── BCH Format Info (15,5) & Version Info (18,6) Lookup Tables ──

function popcount32(v: number): number {
	let x = v >>> 0;
	x = x - ((x >>> 1) & 0x55555555);
	x = (x & 0x33333333) + ((x >>> 2) & 0x33333333);
	return (((x + (x >>> 4)) & 0x0f0f0f0f) * 0x01010101) >>> 24;
}

const FORMAT_MASK = 0x5412;
const FORMAT_CODEWORDS = new Uint16Array(32);
for (let data = 0; data < 32; data += 1) {
	let d = data << 10;
	for (let i = 4; i >= 0; i -= 1) {
		if (d & (1 << (i + 10))) {
			d ^= 0x537 << i;
		}
	}
	FORMAT_CODEWORDS[data] = ((data << 10) | d) ^ FORMAT_MASK;
}

const VERSION_CODEWORDS = new Uint32Array(41);
for (let v = 7; v <= 40; v += 1) {
	let d = v << 12;
	for (let i = 5; i >= 0; i -= 1) {
		if (d & (1 << (i + 12))) {
			d ^= 0x1f25 << i;
		}
	}
	VERSION_CODEWORDS[v] = (v << 12) | d;
}

function decodeFormatInfo(bits1: number, bits2: number): { ecLevel: EcLevelIndex; mask: number } | null {
	let bestDiff = 4; // allow at most 3 bit errors
	let bestData = -1;
	for (let data = 0; data < 32; data += 1) {
		const target = FORMAT_CODEWORDS[data];
		const d1 = popcount32(bits1 ^ target);
		if (d1 < bestDiff) {
			bestDiff = d1;
			bestData = data;
		}
		const d2 = popcount32(bits2 ^ target);
		if (d2 < bestDiff) {
			bestDiff = d2;
			bestData = data;
		}
		if (bestDiff === 0) break;
	}
	if (bestData < 0) return null;
	return {
		ecLevel: ((bestData >>> 3) & 0x03) as EcLevelIndex,
		mask: bestData & 0x07,
	};
}

function decodeVersionInfo(bits1: number, bits2: number): number | null {
	let bestDiff = 4;
	let bestVersion = -1;
	for (let v = 7; v <= 40; v += 1) {
		const target = VERSION_CODEWORDS[v];
		const d1 = popcount32(bits1 ^ target);
		if (d1 < bestDiff) {
			bestDiff = d1;
			bestVersion = v;
		}
		const d2 = popcount32(bits2 ^ target);
		if (d2 < bestDiff) {
			bestDiff = d2;
			bestVersion = v;
		}
		if (bestDiff === 0) break;
	}
	return bestVersion > 0 ? bestVersion : null;
}

// ── Binarization ──

function toGrayscale(imageData: QrImageDataLike): Uint8Array {
	const { data, width, height } = imageData;
	const n = width * height;
	const gray = new Uint8Array(n);
	for (let i = 0, p = 0; i < n; i += 1, p += 4) {
		gray[i] = (77 * data[p] + 150 * data[p + 1] + 29 * data[p + 2]) >> 8;
	}
	return gray;
}

/**
 * ZXing-style Hybrid local block binarizer (8x8 blocks with 5x5 neighborhood averaging).
 * Robust against uneven lighting, shadows, glare, and solid dark finder cores.
 */
function binarizeHybrid(gray: Uint8Array, width: number, height: number, invert = false): Uint8Array {
	const blockSize = 8;
	const subWidth = Math.ceil(width / blockSize);
	const subHeight = Math.ceil(height / blockSize);
	const blackPoints = new Uint8Array(subWidth * subHeight);
	const minDynamicRange = 24;

	for (let by = 0; by < subHeight; by += 1) {
		const yStart = Math.min(by * blockSize, Math.max(0, height - blockSize));
		const yEnd = Math.min(height, yStart + blockSize);
		for (let bx = 0; bx < subWidth; bx += 1) {
			const xStart = Math.min(bx * blockSize, Math.max(0, width - blockSize));
			const xEnd = Math.min(width, xStart + blockSize);
			let sum = 0;
			let min = 255;
			let max = 0;
			let count = 0;
			for (let y = yStart; y < yEnd; y += 1) {
				const row = y * width;
				for (let x = xStart; x < xEnd; x += 1) {
					const v = gray[row + x];
					sum += v;
					if (v < min) min = v;
					if (v > max) max = v;
					count += 1;
				}
			}
			let avg = count > 0 ? Math.floor(sum / count) : 128;
			if (max - min <= minDynamicRange) {
				avg = min >> 1;
				if (by > 0 && bx > 0) {
					const neighborAvg =
						(blackPoints[(by - 1) * subWidth + bx] +
							2 * blackPoints[by * subWidth + (bx - 1)] +
							blackPoints[(by - 1) * subWidth + (bx - 1)]) >>
						2;
					if (min < neighborAvg) {
						avg = neighborAvg;
					}
				}
			}
			blackPoints[by * subWidth + bx] = avg;
		}
	}

	const bits = new Uint8Array(width * height);
	for (let by = 0; by < subHeight; by += 1) {
		const y0 = Math.max(0, Math.min(subHeight - 5, by - 2));
		const y1 = Math.min(subHeight - 1, y0 + 4);
		const pyStart = by * blockSize;
		const pyEnd = Math.min(height, pyStart + blockSize);
		for (let bx = 0; bx < subWidth; bx += 1) {
			const x0 = Math.max(0, Math.min(subWidth - 5, bx - 2));
			const x1 = Math.min(subWidth - 1, x0 + 4);
			let sum = 0;
			let cnt = 0;
			for (let ny = y0; ny <= y1; ny += 1) {
				const row = ny * subWidth;
				for (let nx = x0; nx <= x1; nx += 1) {
					sum += blackPoints[row + nx];
					cnt += 1;
				}
			}
			const threshold = cnt > 0 ? Math.floor(sum / cnt) : 128;
			const pxStart = bx * blockSize;
			const pxEnd = Math.min(width, pxStart + blockSize);
			for (let y = pyStart; y < pyEnd; y += 1) {
				const row = y * width;
				for (let x = pxStart; x < pxEnd; x += 1) {
					const dark = gray[row + x] <= threshold;
					bits[row + x] = (invert ? !dark : dark) ? 1 : 0;
				}
			}
		}
	}
	return bits;
}

function binarizeOtsu(gray: Uint8Array, width: number, height: number, invert = false): Uint8Array {
	const hist = new Uint32Array(256);
	const total = width * height;
	for (let i = 0; i < total; i += 1) hist[gray[i]] += 1;

	let sumAll = 0;
	for (let i = 0; i < 256; i += 1) sumAll += i * hist[i];

	let sumB = 0;
	let wB = 0;
	let maxVar = -1;
	let threshold = 128;
	for (let t = 0; t < 256; t += 1) {
		wB += hist[t];
		if (wB === 0) continue;
		const wF = total - wB;
		if (wF === 0) break;
		sumB += t * hist[t];
		const mB = sumB / wB;
		const mF = (sumAll - sumB) / wF;
		const diff = mB - mF;
		const betweenVar = wB * wF * diff * diff;
		if (betweenVar > maxVar) {
			maxVar = betweenVar;
			threshold = t;
		}
	}

	const bits = new Uint8Array(total);
	for (let i = 0; i < total; i += 1) {
		const dark = gray[i] <= threshold;
		bits[i] = (invert ? !dark : dark) ? 1 : 0;
	}
	return bits;
}

// ── Finder Pattern Detection ──

function foundPatternCross(counts: Int32Array, toleranceFactor = 0.5): boolean {
	let total = 0;
	for (let i = 0; i < 5; i += 1) {
		const c = counts[i];
		if (c <= 0) return false;
		total += c;
	}
	if (total < 7) return false;
	const moduleSize = total / 7;
	const maxVar = moduleSize * toleranceFactor;
	return (
		Math.abs(moduleSize - counts[0]) < maxVar &&
		Math.abs(moduleSize - counts[1]) < maxVar &&
		Math.abs(3 * moduleSize - counts[2]) < 3 * maxVar &&
		Math.abs(moduleSize - counts[3]) < maxVar &&
		Math.abs(moduleSize - counts[4]) < maxVar
	);
}

function centerFromEnd(counts: Int32Array, end: number): number {
	return end - counts[4] - counts[3] - counts[2] / 2;
}

function crossCheckVertical(
	bits: Uint8Array,
	width: number,
	height: number,
	startY: number,
	centerX: number,
	maxCount: number,
	originalTotal: number,
	toleranceFactor: number,
): number {
	const counts = new Int32Array(5);
	const x = Math.round(centerX);
	if (x < 0 || x >= width) return NaN;
	let y = startY;
	while (y >= 0 && bits[y * width + x] === 1) {
		counts[2] += 1;
		y -= 1;
	}
	if (y < 0) return NaN;
	while (y >= 0 && bits[y * width + x] === 0 && counts[1] <= maxCount) {
		counts[1] += 1;
		y -= 1;
	}
	if (y < 0 || counts[1] > maxCount) return NaN;
	while (y >= 0 && bits[y * width + x] === 1 && counts[0] <= maxCount) {
		counts[0] += 1;
		y -= 1;
	}
	if (counts[0] > maxCount) return NaN;

	y = startY + 1;
	while (y < height && bits[y * width + x] === 1) {
		counts[2] += 1;
		y += 1;
	}
	if (y >= height) return NaN;
	while (y < height && bits[y * width + x] === 0 && counts[3] < maxCount) {
		counts[3] += 1;
		y += 1;
	}
	if (y >= height || counts[3] >= maxCount) return NaN;
	while (y < height && bits[y * width + x] === 1 && counts[4] < maxCount) {
		counts[4] += 1;
		y += 1;
	}
	if (counts[4] >= maxCount) return NaN;

	const total = counts[0] + counts[1] + counts[2] + counts[3] + counts[4];
	if (5 * Math.abs(total - originalTotal) >= 2 * originalTotal) return NaN;
	return foundPatternCross(counts, toleranceFactor) ? centerFromEnd(counts, y) : NaN;
}

function crossCheckHorizontal(
	bits: Uint8Array,
	width: number,
	height: number,
	startX: number,
	centerY: number,
	maxCount: number,
	originalTotal: number,
	toleranceFactor: number,
): number {
	const counts = new Int32Array(5);
	const y = Math.round(centerY);
	if (y < 0 || y >= height) return NaN;
	const row = y * width;
	let x = startX;
	while (x >= 0 && bits[row + x] === 1) {
		counts[2] += 1;
		x -= 1;
	}
	if (x < 0) return NaN;
	while (x >= 0 && bits[row + x] === 0 && counts[1] <= maxCount) {
		counts[1] += 1;
		x -= 1;
	}
	if (x < 0 || counts[1] > maxCount) return NaN;
	while (x >= 0 && bits[row + x] === 1 && counts[0] <= maxCount) {
		counts[0] += 1;
		x -= 1;
	}
	if (counts[0] > maxCount) return NaN;

	x = startX + 1;
	while (x < width && bits[row + x] === 1) {
		counts[2] += 1;
		x += 1;
	}
	if (x >= width) return NaN;
	while (x < width && bits[row + x] === 0 && counts[3] < maxCount) {
		counts[3] += 1;
		x += 1;
	}
	if (x >= width || counts[3] >= maxCount) return NaN;
	while (x < width && bits[row + x] === 1 && counts[4] < maxCount) {
		counts[4] += 1;
		x += 1;
	}
	if (counts[4] >= maxCount) return NaN;

	const total = counts[0] + counts[1] + counts[2] + counts[3] + counts[4];
	if (5 * Math.abs(total - originalTotal) >= originalTotal * 2) return NaN;
	return foundPatternCross(counts, toleranceFactor) ? centerFromEnd(counts, x) : NaN;
}

function crossCheckDiagonal(
	bits: Uint8Array,
	width: number,
	height: number,
	centerY: number,
	centerX: number,
	maxCount: number,
): boolean {
	const counts = new Int32Array(5);
	const cy = Math.round(centerY);
	const cx = Math.round(centerX);
	let i = 0;
	while (cy >= i && cx >= i && bits[(cy - i) * width + (cx - i)] === 1) {
		counts[2] += 1;
		i += 1;
	}
	if (counts[2] === 0) return false;
	while (cy >= i && cx >= i && bits[(cy - i) * width + (cx - i)] === 0 && counts[1] <= maxCount) {
		counts[1] += 1;
		i += 1;
	}
	if (counts[1] === 0 || counts[1] > maxCount) return false;
	while (cy >= i && cx >= i && bits[(cy - i) * width + (cx - i)] === 1 && counts[0] <= maxCount) {
		counts[0] += 1;
		i += 1;
	}
	if (counts[0] === 0 || counts[0] > maxCount) return false;

	i = 1;
	while (cy + i < height && cx + i < width && bits[(cy + i) * width + (cx + i)] === 1) {
		counts[2] += 1;
		i += 1;
	}
	while (
		cy + i < height &&
		cx + i < width &&
		bits[(cy + i) * width + (cx + i)] === 0 &&
		counts[3] <= maxCount
	) {
		counts[3] += 1;
		i += 1;
	}
	if (counts[3] === 0 || counts[3] > maxCount) return false;
	while (
		cy + i < height &&
		cx + i < width &&
		bits[(cy + i) * width + (cx + i)] === 1 &&
		counts[4] <= maxCount
	) {
		counts[4] += 1;
		i += 1;
	}
	if (counts[4] === 0 || counts[4] > maxCount) return false;

	return foundPatternCross(counts, 0.75);
}

function findFinderCenters(
	bits: Uint8Array,
	width: number,
	height: number,
	skipRows: number,
	toleranceFactor: number,
): FinderCenter[] {
	const centers: FinderCenter[] = [];
	const counts = new Int32Array(5);

	const handlePossibleCenter = (y: number, endX: number) => {
		const total = counts[0] + counts[1] + counts[2] + counts[3] + counts[4];
		let cx = centerFromEnd(counts, endX);
		const cy = crossCheckVertical(
			bits,
			width,
			height,
			y,
			cx,
			counts[2],
			total,
			toleranceFactor,
		);
		if (Number.isNaN(cy)) return;
		cx = crossCheckHorizontal(
			bits,
			width,
			height,
			Math.round(cx),
			cy,
			counts[2],
			total,
			toleranceFactor,
		);
		if (Number.isNaN(cx)) return;
		if (!crossCheckDiagonal(bits, width, height, cy, cx, Math.ceil(counts[2] * 1.5))) return;

		const moduleSize = total / 7;
		for (let i = 0; i < centers.length; i += 1) {
			const c = centers[i];
			const maxDist = Math.max(moduleSize, c.moduleSize) * 1.5;
			if (
				Math.abs(cy - c.y) <= maxDist &&
				Math.abs(cx - c.x) <= maxDist &&
				Math.abs(moduleSize - c.moduleSize) <= Math.max(1.0, c.moduleSize)
			) {
				const nextCount = c.count + 1;
				c.x = (c.count * c.x + cx) / nextCount;
				c.y = (c.count * c.y + cy) / nextCount;
				c.moduleSize = (c.count * c.moduleSize + moduleSize) / nextCount;
				c.count = nextCount;
				return;
			}
		}
		centers.push({ x: cx, y: cy, moduleSize, count: 1 });
	};

	for (let y = skipRows - 1; y < height; y += skipRows) {
		counts.fill(0);
		let state = 0;
		const row = y * width;
		for (let x = 0; x < width; x += 1) {
			if (bits[row + x] === 1) {
				if ((state & 1) === 1) state += 1;
				counts[state] += 1;
			} else if ((state & 1) === 0) {
				if (state === 4) {
					if (foundPatternCross(counts, toleranceFactor)) {
						handlePossibleCenter(y, x);
						counts.fill(0);
						state = 0;
					} else {
						counts[0] = counts[2];
						counts[1] = counts[3];
						counts[2] = counts[4];
						counts[3] = 1;
						counts[4] = 0;
						state = 3;
					}
				} else {
					state += 1;
					counts[state] += 1;
				}
			} else {
				counts[state] += 1;
			}
		}
		if (foundPatternCross(counts, toleranceFactor)) {
			handlePossibleCenter(y, width);
		}
	}

	return centers;
}

function dist(a: Point, b: Point): number {
	return Math.hypot(a.x - b.x, a.y - b.y);
}

interface OrderedFinders {
	topLeft: FinderCenter;
	topRight: FinderCenter;
	bottomLeft: FinderCenter;
	score: number;
}

function selectFinderTriplets(centers: FinderCenter[]): OrderedFinders[] {
	if (centers.length < 3) return [];
	const sorted = [...centers].sort((a, b) => b.count - a.count || b.moduleSize - a.moduleSize);
	const pool = sorted.slice(0, Math.min(sorted.length, 10));
	const triplets: OrderedFinders[] = [];

	for (let i = 0; i < pool.length; i += 1) {
		for (let j = i + 1; j < pool.length; j += 1) {
			for (let k = j + 1; k < pool.length; k += 1) {
				const a = pool[i];
				const b = pool[j];
				const c = pool[k];
				const minMs = Math.min(a.moduleSize, b.moduleSize, c.moduleSize);
				const maxMs = Math.max(a.moduleSize, b.moduleSize, c.moduleSize);
				if (maxMs / minMs > 2.3) continue;

				const dAB = dist(a, b);
				const dBC = dist(b, c);
				const dCA = dist(c, a);
				let topLeft: FinderCenter;
				let p1: FinderCenter;
				let p2: FinderCenter;
				let leg1: number;
				let leg2: number;
				let hyp: number;

				if (dBC >= dAB && dBC >= dCA) {
					topLeft = a;
					p1 = b;
					p2 = c;
					leg1 = dAB;
					leg2 = dCA;
					hyp = dBC;
				} else if (dCA >= dAB && dCA >= dBC) {
					topLeft = b;
					p1 = a;
					p2 = c;
					leg1 = dAB;
					leg2 = dBC;
					hyp = dCA;
				} else {
					topLeft = c;
					p1 = a;
					p2 = b;
					leg1 = dCA;
					leg2 = dBC;
					hyp = dAB;
				}

				const minLeg = Math.min(leg1, leg2);
				const maxLeg = Math.max(leg1, leg2);
				if (minLeg < minMs * 10) continue;
				if (maxLeg / minLeg > 1.85) continue;

				// Check angle near right angle (allow perspective tilt up to ~40 deg)
				const expectedHyp = Math.hypot(leg1, leg2);
				const hypErr = Math.abs(hyp - expectedHyp) / expectedHyp;
				if (hypErr > 0.35) continue;

				// Screen coordinates (+x right, +y down):
				// (topRight - topLeft) x (bottomLeft - topLeft) > 0
				const cross =
					(p1.x - topLeft.x) * (p2.y - topLeft.y) -
					(p1.y - topLeft.y) * (p2.x - topLeft.x);
				if (Math.abs(cross) < 1e-3) continue;
				const topRight = cross > 0 ? p1 : p2;
				const bottomLeft = cross > 0 ? p2 : p1;

				const legRatioErr = Math.abs(leg1 - leg2) / maxLeg;
				const msErr = (maxMs - minMs) / maxMs;
				const countBonus = Math.log1p(a.count + b.count + c.count) * 0.08;
				const score = hypErr * 2.0 + legRatioErr * 1.2 + msErr * 1.5 - countBonus;
				triplets.push({ topLeft, topRight, bottomLeft, score });
			}
		}
	}

	triplets.sort((x, y) => x.score - y.score);
	return triplets.slice(0, 6);
}

// ── Alignment Pattern Search ──

function findAlignmentPattern(
	bits: Uint8Array,
	width: number,
	height: number,
	estX: number,
	estY: number,
	moduleSize: number,
	searchRadiusModules: number,
): Point | null {
	const radius = Math.max(4, Math.round(moduleSize * searchRadiusModules));
	const startX = Math.max(0, Math.floor(estX - radius));
	const endX = Math.min(width - 1, Math.ceil(estX + radius));
	const startY = Math.max(0, Math.floor(estY - radius));
	const endY = Math.min(height - 1, Math.ceil(estY + radius));
	if (endX - startX < 3 || endY - startY < 3) return null;

	const maxVar = moduleSize * 0.65;
	const foundAlign = (c: Int32Array): boolean =>
		c[0] > 0 &&
		c[1] > 0 &&
		c[2] > 0 &&
		Math.abs(c[0] - moduleSize) < maxVar &&
		Math.abs(c[1] - moduleSize) < maxVar &&
		Math.abs(c[2] - moduleSize) < maxVar;

	const checkVertical = (y0: number, x: number, maxC: number, origTotal: number): number => {
		const vc = new Int32Array(3);
		let y = y0;
		while (y >= startY && bits[y * width + x] === 1 && vc[1] <= maxC) {
			vc[1] += 1;
			y -= 1;
		}
		if (y < startY || vc[1] > maxC) return NaN;
		while (y >= startY && bits[y * width + x] === 0 && vc[0] <= maxC) {
			vc[0] += 1;
			y -= 1;
		}
		if (vc[0] > maxC) return NaN;
		y = y0 + 1;
		while (y <= endY && bits[y * width + x] === 1 && vc[1] <= maxC) {
			vc[1] += 1;
			y += 1;
		}
		if (y > endY || vc[1] > maxC) return NaN;
		while (y <= endY && bits[y * width + x] === 0 && vc[2] <= maxC) {
			vc[2] += 1;
			y += 1;
		}
		if (vc[2] > maxC) return NaN;
		const total = vc[0] + vc[1] + vc[2];
		if (5 * Math.abs(total - origTotal) >= 2 * origTotal) return NaN;
		return foundAlign(vc) ? y - vc[2] - vc[1] / 2 : NaN;
	};

	const counts = new Int32Array(3);
	const totalRows = endY - startY + 1;
	const midY = Math.round(estY);

	let best: { x: number; y: number; dist: number } | null = null;
	for (let step = 0; step < totalRows; step += 1) {
		const offset = (step & 1) === 0 ? (step + 1) >> 1 : -((step + 1) >> 1);
		const y = midY + offset;
		if (y < startY || y > endY) continue;
		const row = y * width;
		counts.fill(0);
		let state = 0;
		for (let x = startX; x <= endX; x += 1) {
			if (bits[row + x] === 1) {
				if (state === 0) {
					if (counts[0] > 0) {
						state = 1;
						counts[1] = 1;
					}
				} else if (state === 1) {
					counts[1] += 1;
				} else {
					if (foundAlign(counts)) {
						const cx = x - counts[2] - counts[1] / 2;
						const cy = checkVertical(
							y,
							Math.round(cx),
							Math.ceil(counts[1] * 2),
							counts[0] + counts[1] + counts[2],
						);
						if (!Number.isNaN(cy)) {
							const d = Math.hypot(cx - estX, cy - estY);
							if (!best || d < best.dist) {
								best = { x: cx, y: cy, dist: d };
							}
						}
					}
					counts[0] = counts[2];
					counts[1] = 1;
					counts[2] = 0;
					state = 1;
				}
			} else {
				if (state === 1) {
					state = 2;
					counts[2] = 1;
				} else {
					counts[state] += 1;
				}
			}
		}
		if (best && best.dist < moduleSize * 1.5) break;
	}

	return best ? { x: best.x, y: best.y } : null;
}

// ── 3x3 Projective Perspective Transform (Homography) ──

interface PerspectiveTransform {
	a11: number;
	a12: number;
	a13: number;
	a21: number;
	a22: number;
	a23: number;
	a31: number;
	a32: number;
	a33: number;
}

function squareToQuadrilateral(
	x0: number,
	y0: number,
	x1: number,
	y1: number,
	x2: number,
	y2: number,
	x3: number,
	y3: number,
): PerspectiveTransform {
	const dx3 = x0 - x1 + x2 - x3;
	const dy3 = y0 - y1 + y2 - y3;
	if (Math.abs(dx3) < 1e-9 && Math.abs(dy3) < 1e-9) {
		return {
			a11: x1 - x0,
			a21: x2 - x1,
			a31: x0,
			a12: y1 - y0,
			a22: y2 - y1,
			a32: y0,
			a13: 0,
			a23: 0,
			a33: 1,
		};
	}
	const dx1 = x1 - x2;
	const dx2 = x3 - x2;
	const dy1 = y1 - y2;
	const dy2 = y3 - y2;
	const denominator = dx1 * dy2 - dx2 * dy1;
	const a13 = (dx3 * dy2 - dx2 * dy3) / denominator;
	const a23 = (dx1 * dy3 - dx3 * dy1) / denominator;
	return {
		a11: x1 - x0 + a13 * x1,
		a21: x3 - x0 + a23 * x3,
		a31: x0,
		a12: y1 - y0 + a13 * y1,
		a22: y3 - y0 + a23 * y3,
		a32: y0,
		a13,
		a23,
		a33: 1,
	};
}

function buildAdjoint(t: PerspectiveTransform): PerspectiveTransform {
	return {
		a11: t.a22 * t.a33 - t.a23 * t.a32,
		a21: t.a23 * t.a31 - t.a21 * t.a33,
		a31: t.a21 * t.a32 - t.a22 * t.a31,
		a12: t.a13 * t.a32 - t.a12 * t.a33,
		a22: t.a11 * t.a33 - t.a13 * t.a31,
		a32: t.a12 * t.a31 - t.a11 * t.a32,
		a13: t.a12 * t.a23 - t.a13 * t.a22,
		a23: t.a13 * t.a21 - t.a11 * t.a23,
		a33: t.a11 * t.a22 - t.a12 * t.a21,
	};
}

function multiplyTransforms(a: PerspectiveTransform, b: PerspectiveTransform): PerspectiveTransform {
	return {
		a11: a.a11 * b.a11 + a.a21 * b.a12 + a.a31 * b.a13,
		a21: a.a11 * b.a21 + a.a21 * b.a22 + a.a31 * b.a23,
		a31: a.a11 * b.a31 + a.a21 * b.a32 + a.a31 * b.a33,
		a12: a.a12 * b.a11 + a.a22 * b.a12 + a.a32 * b.a13,
		a22: a.a12 * b.a21 + a.a22 * b.a22 + a.a32 * b.a23,
		a32: a.a12 * b.a31 + a.a22 * b.a32 + a.a32 * b.a33,
		a13: a.a13 * b.a11 + a.a23 * b.a12 + a.a33 * b.a13,
		a23: a.a13 * b.a21 + a.a23 * b.a22 + a.a33 * b.a23,
		a33: a.a13 * b.a31 + a.a23 * b.a32 + a.a33 * b.a33,
	};
}

function quadToQuad(
	x0: number,
	y0: number,
	x1: number,
	y1: number,
	x2: number,
	y2: number,
	x3: number,
	y3: number,
	x0p: number,
	y0p: number,
	x1p: number,
	y1p: number,
	x2p: number,
	y2p: number,
	x3p: number,
	y3p: number,
): PerspectiveTransform {
	const qToS = buildAdjoint(squareToQuadrilateral(x0, y0, x1, y1, x2, y2, x3, y3));
	const sToQ = squareToQuadrilateral(x0p, y0p, x1p, y1p, x2p, y2p, x3p, y3p);
	return multiplyTransforms(sToQ, qToS);
}

function sampleGrid(
	bits: Uint8Array,
	width: number,
	height: number,
	dimension: number,
	transform: PerspectiveTransform,
): Uint8Array | null {
	const matrix = new Uint8Array(dimension * dimension);
	const { a11, a12, a13, a21, a22, a23, a31, a32, a33 } = transform;
	for (let y = 0; y < dimension; y += 1) {
		const gy = y + 0.5;
		const rowOff = y * dimension;
		for (let x = 0; x < dimension; x += 1) {
			const gx = x + 0.5;
			const denom = a13 * gx + a23 * gy + a33;
			if (Math.abs(denom) < 1e-9) return null;
			const ix = Math.floor((a11 * gx + a21 * gy + a31) / denom);
			const iy = Math.floor((a12 * gx + a22 * gy + a32) / denom);
			if (ix < 0 || ix >= width || iy < 0 || iy >= height) {
				// Allow slight border clipping up to 1 pixel by clamping
				const cx = Math.max(0, Math.min(width - 1, ix));
				const cy = Math.max(0, Math.min(height - 1, iy));
				if (Math.abs(cx - ix) > 2 || Math.abs(cy - iy) > 2) return null;
				matrix[rowOff + x] = bits[cy * width + cx];
			} else {
				matrix[rowOff + x] = bits[iy * width + ix];
			}
		}
	}
	return matrix;
}

// ── QR Matrix Decoding ──

function buildFunctionMask(version: number, dim: number): Uint8Array {
	const mask = new Uint8Array(dim * dim);
	const markRect = (x0: number, y0: number, w: number, h: number) => {
		for (let y = y0; y < y0 + h && y < dim; y += 1) {
			if (y < 0) continue;
			const row = y * dim;
			for (let x = x0; x < x0 + w && x < dim; x += 1) {
				if (x >= 0) mask[row + x] = 1;
			}
		}
	};

	// Top-left finder + separator + format
	markRect(0, 0, 9, 9);
	// Top-right finder + separator + format
	markRect(dim - 8, 0, 8, 9);
	// Bottom-left finder + separator + format + dark module
	markRect(0, dim - 8, 9, 8);

	// Timing patterns
	markRect(6, 9, 1, dim - 17);
	markRect(9, 6, dim - 17, 1);

	// Alignment patterns
	const centers = ALIGNMENT_CENTERS[version];
	for (let i = 0; i < centers.length; i += 1) {
		const cy = centers[i];
		for (let j = 0; j < centers.length; j += 1) {
			const cx = centers[j];
			// Skip alignment patterns overlapping the three finders
			if (
				(i === 0 && j === 0) ||
				(i === 0 && j === centers.length - 1) ||
				(i === centers.length - 1 && j === 0)
			) {
				continue;
			}
			markRect(cx - 2, cy - 2, 5, 5);
		}
	}

	// Version info blocks for version >= 7
	if (version >= 7) {
		markRect(dim - 11, 0, 3, 6);
		markRect(0, dim - 11, 6, 3);
	}

	return mask;
}

function isDataMasked(maskPattern: number, row: number, col: number): boolean {
	switch (maskPattern) {
		case 0:
			return ((row + col) & 1) === 0;
		case 1:
			return (row & 1) === 0;
		case 2:
			return col % 3 === 0;
		case 3:
			return (row + col) % 3 === 0;
		case 4:
			return (((row >> 1) + Math.floor(col / 3)) & 1) === 0;
		case 5:
			return ((row * col) & 1) + ((row * col) % 3) === 0;
		case 6:
			return ((((row * col) & 1) + ((row * col) % 3)) & 1) === 0;
		case 7:
			return (((row + col) & 1) + ((row * col) % 3) & 1) === 0;
		default:
			return false;
	}
}

function readFormatBits(matrix: Uint8Array, dim: number): [number, number] {
	// Copy 1: around top-left finder
	let bits1 = 0;
	for (let i = 0; i <= 5; i += 1) bits1 = (bits1 << 1) | matrix[i * dim + 8];
	bits1 = (bits1 << 1) | matrix[7 * dim + 8];
	bits1 = (bits1 << 1) | matrix[8 * dim + 8];
	bits1 = (bits1 << 1) | matrix[8 * dim + 7];
	for (let i = 5; i >= 0; i -= 1) bits1 = (bits1 << 1) | matrix[8 * dim + i];

	// Copy 2: top-right horizontal + bottom-left vertical
	let bits2 = 0;
	for (let j = dim - 1; j >= dim - 8; j -= 1) bits2 = (bits2 << 1) | matrix[8 * dim + j];
	for (let i = dim - 7; i < dim; i += 1) bits2 = (bits2 << 1) | matrix[i * dim + 8];

	return [bits1, bits2];
}

function readVersionBits(matrix: Uint8Array, dim: number): [number, number] {
	// Top-right 3x6
	let bits1 = 0;
	for (let y = 5; y >= 0; y -= 1) {
		for (let x = dim - 9; x >= dim - 11; x -= 1) {
			bits1 = (bits1 << 1) | matrix[y * dim + x];
		}
	}
	// Bottom-left 6x3
	let bits2 = 0;
	for (let x = 5; x >= 0; x -= 1) {
		for (let y = dim - 9; y >= dim - 11; y -= 1) {
			bits2 = (bits2 << 1) | matrix[y * dim + x];
		}
	}
	return [bits1, bits2];
}

function ecLevelBitsToLmqhIndex(ecLevelBits: EcLevelIndex): number {
	// Format bits: 01=L(0), 00=M(1), 11=Q(2), 10=H(3)
	switch (ecLevelBits) {
		case 1:
			return 0; // L
		case 0:
			return 1; // M
		case 3:
			return 2; // Q
		case 2:
			return 3; // H
	}
}

class BitReader {
	private readonly bytes: Uint8Array;
	private byteOffset = 0;
	private bitOffset = 0;

	constructor(bytes: Uint8Array) {
		this.bytes = bytes;
	}

	available(): number {
		return (this.bytes.length - this.byteOffset) * 8 - this.bitOffset;
	}

	readBits(count: number): number {
		if (count < 0 || count > 32 || count > this.available()) {
			throw new Error('BitReader out of bounds');
		}
		let result = 0;
		let remaining = count;
		while (remaining > 0) {
			const take = Math.min(remaining, 8 - this.bitOffset);
			const shift = 8 - this.bitOffset - take;
			const mask = (1 << take) - 1;
			const chunk = (this.bytes[this.byteOffset] >>> shift) & mask;
			result = (result << take) | chunk;
			this.bitOffset += take;
			if (this.bitOffset === 8) {
				this.bitOffset = 0;
				this.byteOffset += 1;
			}
			remaining -= take;
		}
		return result;
	}
}

function charCountBits(mode: number, version: number): number {
	const tier = version <= 9 ? 0 : version <= 26 ? 1 : 2;
	switch (mode) {
		case 1: // Numeric
			return [10, 12, 14][tier];
		case 2: // Alphanumeric
			return [9, 11, 13][tier];
		case 4: // Byte
			return [8, 16, 16][tier];
		case 8: // Kanji
			return [8, 10, 12][tier];
		default:
			return 0;
	}
}

function decodeByteSegment(raw: Uint8Array, eci: number): string {
	// Prefer UTF-8 unless ECI explicitly mandates ISO-8859-1 and UTF-8 fails
	if (eci === 3) {
		try {
			return new TextDecoder('utf-8', { fatal: true }).decode(raw);
		} catch {
			let out = '';
			for (let i = 0; i < raw.length; i += 1) out += String.fromCharCode(raw[i]);
			return out;
		}
	}
	if (eci === 20) {
		try {
			return new TextDecoder('shift-jis', { fatal: false }).decode(raw);
		} catch {
			// Fall back to UTF-8
		}
	}
	return new TextDecoder('utf-8', { fatal: false }).decode(raw);
}

function decodeDataCodewords(data: Uint8Array, version: number): string | null {
	const reader = new BitReader(data);
	let output = '';
	let currentEci = 26; // Default UTF-8 for modern QR codes

	try {
		while (reader.available() >= 4) {
			const mode = reader.readBits(4);
			if (mode === 0) break; // Terminator

			if (mode === 7) {
				// ECI assignment number
				const first = reader.readBits(8);
				if ((first & 0x80) === 0) {
					currentEci = first & 0x7f;
				} else if ((first & 0xc0) === 0x80) {
					const second = reader.readBits(8);
					currentEci = ((first & 0x3f) << 8) | second;
				} else if ((first & 0xe0) === 0xc0) {
					const secondThird = reader.readBits(16);
					currentEci = ((first & 0x1f) << 16) | secondThird;
				} else {
					return null;
				}
				continue;
			}

			if (mode === 5 || mode === 9) {
				// FNC1 first / second position
				continue;
			}

			if (mode === 3) {
				// Structured append: skip 16 bits (sequence + parity)
				if (reader.available() < 16) return null;
				reader.readBits(16);
				continue;
			}

			const countBits = charCountBits(mode, version);
			if (countBits === 0 || reader.available() < countBits) return null;
			const count = reader.readBits(countBits);

			if (mode === 1) {
				// Numeric
				let remaining = count;
				while (remaining >= 3) {
					const val = reader.readBits(10);
					if (val >= 1000) return null;
					output += String(val).padStart(3, '0');
					remaining -= 3;
				}
				if (remaining === 2) {
					const val = reader.readBits(7);
					if (val >= 100) return null;
					output += String(val).padStart(2, '0');
				} else if (remaining === 1) {
					const val = reader.readBits(4);
					if (val >= 10) return null;
					output += String(val);
				}
			} else if (mode === 2) {
				// Alphanumeric
				let remaining = count;
				while (remaining >= 2) {
					const val = reader.readBits(11);
					const c1 = Math.floor(val / 45);
					const c2 = val % 45;
					if (c1 >= ALPHANUMERIC_CHARS.length) return null;
					output += ALPHANUMERIC_CHARS[c1] + ALPHANUMERIC_CHARS[c2];
					remaining -= 2;
				}
				if (remaining === 1) {
					const val = reader.readBits(6);
					if (val >= ALPHANUMERIC_CHARS.length) return null;
					output += ALPHANUMERIC_CHARS[val];
				}
			} else if (mode === 4) {
				// Byte
				if (reader.available() < count * 8) return null;
				const bytes = new Uint8Array(count);
				for (let i = 0; i < count; i += 1) {
					bytes[i] = reader.readBits(8);
				}
				output += decodeByteSegment(bytes, currentEci);
			} else if (mode === 8) {
				// Kanji (13 bits per character -> Shift_JIS)
				if (reader.available() < count * 13) return null;
				const sjis = new Uint8Array(count * 2);
				for (let i = 0; i < count; i += 1) {
					const v = reader.readBits(13);
					const assembled = (Math.floor(v / 0xc0) << 8) | (v % 0xc0);
					const code = assembled < 0x1f00 ? assembled + 0x8140 : assembled + 0xc140;
					sjis[i * 2] = (code >> 8) & 0xff;
					sjis[i * 2 + 1] = code & 0xff;
				}
				try {
					output += new TextDecoder('shift-jis', { fatal: false }).decode(sjis);
				} catch {
					return null;
				}
			} else {
				return null;
			}
		}
	} catch {
		return null;
	}

	return output;
}

export function decodeQrMatrix(matrix: Uint8Array, dim: number): string | null {
	if (dim < 21 || dim > 177 || (dim - 17) % 4 !== 0) return null;
	const version = (dim - 17) / 4;
	if (version < 1 || version > 40) return null;

	if (version >= 7) {
		const [vBits1, vBits2] = readVersionBits(matrix, dim);
		const decodedVersion = decodeVersionInfo(vBits1, vBits2);
		if (decodedVersion !== null && decodedVersion !== version) {
			// Dimension mismatch with embedded version info
			return null;
		}
	}

	const [fBits1, fBits2] = readFormatBits(matrix, dim);
	const format = decodeFormatInfo(fBits1, fBits2);
	if (!format) return null;

	const ecSpec = EC_TABLE_LMQH[version - 1][ecLevelBitsToLmqhIndex(format.ecLevel)];
	const [ecPerBlock, g1Count, g1Data, g2Count, g2Data] = ecSpec;
	const totalBlocks = g1Count + g2Count;
	const totalCodewords =
		g1Count * (g1Data + ecPerBlock) + g2Count * (g2Data + ecPerBlock);

	const funcMask = buildFunctionMask(version, dim);
	const rawCodewords = new Uint8Array(totalCodewords);
	let byteIdx = 0;
	let currentByte = 0;
	let bitCount = 0;
	let readingUp = true;

	for (let right = dim - 1; right >= 1; right -= 2) {
		if (right === 6) right = 5; // Skip vertical timing pattern column
		for (let step = 0; step < dim; step += 1) {
			const row = readingUp ? dim - 1 - step : step;
			for (let colOffset = 0; colOffset < 2; colOffset += 1) {
				const col = right - colOffset;
				const idx = row * dim + col;
				if (funcMask[idx] === 1) continue;
				let bit = matrix[idx];
				if (isDataMasked(format.mask, row, col)) bit ^= 1;
				currentByte = (currentByte << 1) | bit;
				bitCount += 1;
				if (bitCount === 8) {
					if (byteIdx < totalCodewords) {
						rawCodewords[byteIdx] = currentByte;
					}
					byteIdx += 1;
					bitCount = 0;
					currentByte = 0;
				}
			}
		}
		readingUp = !readingUp;
	}
	if (byteIdx !== totalCodewords) return null;

	// De-interleave into RS blocks
	const blocks: { dataLen: number; codewords: Uint8Array }[] = [];
	for (let i = 0; i < g1Count; i += 1) {
		blocks.push({ dataLen: g1Data, codewords: new Uint8Array(g1Data + ecPerBlock) });
	}
	for (let i = 0; i < g2Count; i += 1) {
		blocks.push({ dataLen: g2Data, codewords: new Uint8Array(g2Data + ecPerBlock) });
	}

	let rawPos = 0;
	const maxDataLen = g2Count > 0 ? g2Data : g1Data;
	for (let i = 0; i < maxDataLen; i += 1) {
		for (let b = 0; b < totalBlocks; b += 1) {
			if (i < blocks[b].dataLen) {
				blocks[b].codewords[i] = rawCodewords[rawPos];
				rawPos += 1;
			}
		}
	}
	for (let i = 0; i < ecPerBlock; i += 1) {
		for (let b = 0; b < totalBlocks; b += 1) {
			blocks[b].codewords[blocks[b].dataLen + i] = rawCodewords[rawPos];
			rawPos += 1;
		}
	}

	// Reed-Solomon error correction per block
	const totalDataBytes = g1Count * g1Data + g2Count * g2Data;
	const decodedData = new Uint8Array(totalDataBytes);
	let outPos = 0;
	for (let b = 0; b < totalBlocks; b += 1) {
		if (!reedSolomonDecode(blocks[b].codewords, ecPerBlock)) {
			return null;
		}
		decodedData.set(blocks[b].codewords.subarray(0, blocks[b].dataLen), outPos);
		outPos += blocks[b].dataLen;
	}

	return decodeDataCodewords(decodedData, version);
}

// ── End-to-end Pipeline from Binary Image ──

function tryDecodeFromTriplet(
	bits: Uint8Array,
	width: number,
	height: number,
	triplet: OrderedFinders,
): string | null {
	const { topLeft, topRight, bottomLeft } = triplet;
	const avgMs = (topLeft.moduleSize + topRight.moduleSize + bottomLeft.moduleSize) / 3;
	const dTop = dist(topLeft, topRight);
	const dLeft = dist(topLeft, bottomLeft);
	const rawDim = Math.round((dTop + dLeft) / (2 * avgMs)) + 7;

	// Snap to valid QR dimension 4*v + 17
	let baseDim = rawDim;
	const rem = (baseDim - 17) % 4;
	if (rem === 1) baseDim -= 1;
	else if (rem === 2) baseDim -= 2;
	else if (rem === 3) baseDim += 1;
	baseDim = Math.max(21, Math.min(177, baseDim));

	const candidateDims = [baseDim];
	if (baseDim - 4 >= 21) candidateDims.push(baseDim - 4);
	if (baseDim + 4 <= 177) candidateDims.push(baseDim + 4);

	for (const dim of candidateDims) {
		const estModuleSize = (dTop + dLeft) / (2 * (dim - 7));
		let alignment: Point | null = null;
		if (dim >= 25) {
			const corr = (dim - 10) / (dim - 7);
			const estX = topLeft.x + (topRight.x - topLeft.x + bottomLeft.x - topLeft.x) * corr;
			const estY = topLeft.y + (topRight.y - topLeft.y + bottomLeft.y - topLeft.y) * corr;
			alignment =
				findAlignmentPattern(bits, width, height, estX, estY, estModuleSize, 4) ??
				findAlignmentPattern(bits, width, height, estX, estY, estModuleSize, 8);
		}

		// Try with detected alignment pattern (4-point projective homography) first
		if (alignment) {
			const transform = quadToQuad(
				3.5,
				3.5,
				dim - 3.5,
				3.5,
				dim - 6.5,
				dim - 6.5,
				3.5,
				dim - 3.5,
				topLeft.x,
				topLeft.y,
				topRight.x,
				topRight.y,
				alignment.x,
				alignment.y,
				bottomLeft.x,
				bottomLeft.y,
			);
			const matrix = sampleGrid(bits, width, height, dim, transform);
			if (matrix) {
				const text = decodeQrMatrix(matrix, dim);
				if (text !== null) return text;
			}
		}

		// Affine fallback using 3 finder corners
		const brX = topRight.x - topLeft.x + bottomLeft.x;
		const brY = topRight.y - topLeft.y + bottomLeft.y;
		const affine = quadToQuad(
			3.5,
			3.5,
			dim - 3.5,
			3.5,
			dim - 3.5,
			dim - 3.5,
			3.5,
			dim - 3.5,
			topLeft.x,
			topLeft.y,
			topRight.x,
			topRight.y,
			brX,
			brY,
			bottomLeft.x,
			bottomLeft.y,
		);
		const matrix = sampleGrid(bits, width, height, dim, affine);
		if (matrix) {
			const text = decodeQrMatrix(matrix, dim);
			if (text !== null) return text;
		}
	}

	return null;
}

function decodeFromBinary(bits: Uint8Array, width: number, height: number): string | null {
	const minDim = Math.min(width, height);
	const coarseSkip = Math.max(1, Math.min(4, Math.floor(minDim / 96)));

	const attempts: [number, number][] = [
		[coarseSkip, 0.52],
		[1, 0.65],
	];

	for (const [skip, tol] of attempts) {
		const centers = findFinderCenters(bits, width, height, skip, tol);
		const triplets = selectFinderTriplets(centers);
		for (const triplet of triplets) {
			const decoded = tryDecodeFromTriplet(bits, width, height, triplet);
			if (decoded !== null) return decoded;
		}
	}

	return null;
}

/**
 * Decode a QR Code from an RGBA ImageData buffer without any external dependencies.
 * Returns the decoded UTF-8 string, or `null` if no valid QR Code was found.
 */
export function decodeQrFromImageData(imageData: QrImageDataLike): string | null {
	if (
		!imageData ||
		!imageData.data ||
		imageData.width < 21 ||
		imageData.height < 21 ||
		imageData.data.length < imageData.width * imageData.height * 4
	) {
		return null;
	}

	const { width, height } = imageData;
	const gray = toGrayscale(imageData);

	// 1. Local adaptive Hybrid binarization (handles uneven lighting, shadows, gradients)
	const hybrid = binarizeHybrid(gray, width, height, false);
	const hitHybrid = decodeFromBinary(hybrid, width, height);
	if (hitHybrid !== null) return hitHybrid;

	// 2. Global Otsu binarization (fast fallback for crisp / high-contrast QR codes)
	const otsu = binarizeOtsu(gray, width, height, false);
	const hitOtsu = decodeFromBinary(otsu, width, height);
	if (hitOtsu !== null) return hitOtsu;

	// 3. Inverted polarity (white modules on dark background)
	const hybridInv = binarizeHybrid(gray, width, height, true);
	const hitHybridInv = decodeFromBinary(hybridInv, width, height);
	if (hitHybridInv !== null) return hitHybridInv;

	return null;
}

// Exported for internal verification tests only.
export const __qrInternals = {
	ALIGNMENT_CENTERS,
	EC_TABLE_LMQH,
	buildFunctionMask,
	decodeQrMatrix,
};
