import { decodeQrFromImageData } from '$lib/features/mobile-v2/qr-pure-decoder';

export const MAX_QR_IMAGE_BYTES = 15 * 1024 * 1024;
export const MAX_QR_TEXT_BYTES = 256 * 1024;
const MAX_CANVAS_SCAN_DIMENSION = 640;
const MAX_CANVAS_GALLERY_DIMENSION = 1280;
const CAMERA_FRAME_TIMEOUT_MS = 8_000;

export type QrDecodeResult =
	| { ok: true; text: string }
	| { ok: false; error: string };

export interface BarcodeDetectorHit {
	rawValue?: string;
}

export interface BarcodeDetectorLike {
	detect: (source: ImageBitmapSource) => Promise<BarcodeDetectorHit[]>;
}

interface BarcodeDetectorConstructorLike {
	new (options?: { formats?: string[] }): BarcodeDetectorLike;
	getSupportedFormats?: () => Promise<string[]>;
}

export interface NativeQrScannerBridge {
	scanQrCode: () => Promise<string | null | undefined>;
}

export interface DetectedImportSourceFormat {
	kind: 'url' | 'yaml' | 'singbox' | 'surge' | 'json' | 'uri' | 'base64' | 'unknown';
	label: string;
	valid: boolean;
}

const NODE_URI_LINE_RE = /^(vless|vmess|trojan|ss|hysteria2|hy2):\/\//i;
const NODE_URI_ANY_RE = /(vless|vmess|trojan|ss|hysteria2|hy2):\/\//i;

export function isUnsafeAndroidWebViewBarcodeDetector(
	userAgent?: string,
	options?: { hasTauriInternals?: boolean },
): boolean {
	const ua =
		typeof userAgent === 'string'
			? userAgent
			: typeof navigator !== 'undefined' && typeof navigator.userAgent === 'string'
				? navigator.userAgent
				: '';
	if (!/Android/i.test(ua)) return false;
	const hasTauriInternals =
		options?.hasTauriInternals ??
		(typeof globalThis !== 'undefined' && '__TAURI_INTERNALS__' in globalThis);
	return hasTauriInternals || /(?:;\s*wv\)|Version\/\d+)/i.test(ua);
}

function getBarcodeDetectorCtor(): BarcodeDetectorConstructorLike | null {
	if (typeof globalThis === 'undefined') return null;
	// Android SystemWebView's ShapeDetection BarcodeDetector calls GMS Vision on Chrome_InProcGpuThread
	// and crashes the process with GooglePlayServicesMissingManifestValueException when GMS metadata
	// is absent; never touch window.BarcodeDetector inside Android WebView.
	if (isUnsafeAndroidWebViewBarcodeDetector()) return null;
	const candidate = (globalThis as { BarcodeDetector?: unknown }).BarcodeDetector;
	if (typeof candidate !== 'function') return null;
	return candidate as BarcodeDetectorConstructorLike;
}

function canUseCanvasPureQrDetector(): boolean {
	if (typeof document !== 'undefined' && typeof document.createElement === 'function') {
		return true;
	}
	return typeof OffscreenCanvas === 'function';
}

function resolveImageSourceDimensions(
	source: ImageBitmapSource,
): { width: number; height: number } | null {
	if (typeof HTMLVideoElement !== 'undefined' && source instanceof HTMLVideoElement) {
		return source.videoWidth > 0 && source.videoHeight > 0
			? { width: source.videoWidth, height: source.videoHeight }
			: null;
	}
	if (typeof HTMLImageElement !== 'undefined' && source instanceof HTMLImageElement) {
		const width = source.naturalWidth || source.width;
		const height = source.naturalHeight || source.height;
		return width > 0 && height > 0 ? { width, height } : null;
	}
	const candidate = source as {
		width?: number;
		height?: number;
		videoWidth?: number;
		videoHeight?: number;
		naturalWidth?: number;
		naturalHeight?: number;
	};
	const width = candidate.videoWidth ?? candidate.naturalWidth ?? candidate.width ?? 0;
	const height = candidate.videoHeight ?? candidate.naturalHeight ?? candidate.height ?? 0;
	return width > 0 && height > 0 ? { width, height } : null;
}

class CanvasPureQrDetector implements BarcodeDetectorLike {
	private canvas: HTMLCanvasElement | OffscreenCanvas | null = null;
	private ctx: CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D | null = null;

	private ensureContext(
		width: number,
		height: number,
	): CanvasRenderingContext2D | OffscreenCanvasRenderingContext2D | null {
		if (!this.canvas) {
			if (typeof document !== 'undefined' && typeof document.createElement === 'function') {
				this.canvas = document.createElement('canvas');
			} else if (typeof OffscreenCanvas === 'function') {
				this.canvas = new OffscreenCanvas(width, height);
			} else {
				return null;
			}
		}
		if (this.canvas.width !== width) this.canvas.width = width;
		if (this.canvas.height !== height) this.canvas.height = height;
		if (!this.ctx) {
			this.ctx = this.canvas.getContext('2d', { willReadFrequently: true }) as
				| CanvasRenderingContext2D
				| OffscreenCanvasRenderingContext2D
				| null;
		}
		return this.ctx;
	}

	private decodeAtMaxDimension(
		source: ImageBitmapSource,
		width: number,
		height: number,
		maxDimension: number,
	): string | null {
		const maxSide = Math.max(width, height);
		const scale = maxSide > maxDimension ? maxDimension / maxSide : 1;
		const targetWidth = Math.max(21, Math.round(width * scale));
		const targetHeight = Math.max(21, Math.round(height * scale));
		const ctx = this.ensureContext(targetWidth, targetHeight);
		if (!ctx) return null;
		ctx.drawImage(source as CanvasImageSource, 0, 0, targetWidth, targetHeight);
		const imageData = ctx.getImageData(0, 0, targetWidth, targetHeight);
		return decodeQrFromImageData(imageData);
	}

	async detect(source: ImageBitmapSource): Promise<BarcodeDetectorHit[]> {
		const dims = resolveImageSourceDimensions(source);
		if (!dims) return [];
		const firstPass = this.decodeAtMaxDimension(
			source,
			dims.width,
			dims.height,
			MAX_CANVAS_SCAN_DIMENSION,
		);
		if (firstPass) {
			return [{ rawValue: firstPass }];
		}
		const isVideo = typeof HTMLVideoElement !== 'undefined' && source instanceof HTMLVideoElement;
		if (!isVideo && Math.max(dims.width, dims.height) > MAX_CANVAS_SCAN_DIMENSION) {
			const highResPass = this.decodeAtMaxDimension(
				source,
				dims.width,
				dims.height,
				MAX_CANVAS_GALLERY_DIMENSION,
			);
			if (highResPass) {
				return [{ rawValue: highResPass }];
			}
		}
		return [];
	}
}

export function isBarcodeDetectorSupported(): boolean {
	return getBarcodeDetectorCtor() !== null;
}

export async function isQrBarcodeDetectorAvailable(): Promise<boolean> {
	const Ctor = getBarcodeDetectorCtor();
	if (Ctor) {
		if (typeof Ctor.getSupportedFormats === 'function') {
			try {
				const formats = await Ctor.getSupportedFormats();
				if (Array.isArray(formats) && formats.includes('qr_code')) {
					return true;
				}
			} catch {
				// Fall through to pure local canvas decoder
			}
		} else {
			return true;
		}
	}
	return canUseCanvasPureQrDetector();
}

export function createQrBarcodeDetector(): BarcodeDetectorLike | null {
	const Ctor = getBarcodeDetectorCtor();
	if (Ctor) {
		try {
			return new Ctor({ formats: ['qr_code'] });
		} catch {
			// Fall through to pure local canvas decoder
		}
	}
	if (canUseCanvasPureQrDetector()) {
		return new CanvasPureQrDetector();
	}
	return null;
}

export function getNativeQrScannerBridge(): NativeQrScannerBridge | null {
	if (typeof window === 'undefined') return null;
	const raw = (window as unknown as { __ZERO_NATIVE_QR_SCANNER__?: unknown })
		.__ZERO_NATIVE_QR_SCANNER__;
	if (
		raw &&
		typeof raw === 'object' &&
		typeof (raw as { scanQrCode?: unknown }).scanQrCode === 'function'
	) {
		return raw as NativeQrScannerBridge;
	}
	return null;
}

export function hasNativeQrScannerBridge(): boolean {
	return getNativeQrScannerBridge() !== null;
}

export async function invokeNativeQrScanner(): Promise<QrDecodeResult> {
	const bridge = getNativeQrScannerBridge();
	if (!bridge) {
		return { ok: false, error: '当前环境未接入系统原生扫码桥接。' };
	}
	try {
		const raw = await bridge.scanQrCode();
		if (typeof raw !== 'string') {
			return { ok: false, error: '未获取到二维码内容，请重试。' };
		}
		return sanitizeDecodedQrText(raw);
	} catch {
		return { ok: false, error: '原生扫码调用失败，请改用摄像头或相册识别。' };
	}
}

function utf8ByteLength(text: string): number {
	if (typeof TextEncoder !== 'undefined') {
		return new TextEncoder().encode(text).byteLength;
	}
	return text.length * 2;
}

export function sanitizeDecodedQrText(raw: string): QrDecodeResult {
	const cleaned = raw.replace(/\0/g, '').trim();
	if (!cleaned) {
		return { ok: false, error: '二维码内容为空，请重新扫描或更换图片。' };
	}
	if (utf8ByteLength(cleaned) > MAX_QR_TEXT_BYTES) {
		return {
			ok: false,
			error: '二维码内容超出 256 KiB 限制，请改用订阅链接或文件导入。',
		};
	}
	return { ok: true, text: cleaned };
}

function hasQrVideoFrame(video: HTMLVideoElement): boolean {
	return video.readyState >= HTMLMediaElement.HAVE_CURRENT_DATA && video.videoWidth > 0 && video.videoHeight > 0;
}

// Keep the scanner's own viewfinder visible until the WebView has playable camera pixels.
export async function startQrCameraPreview(video: HTMLVideoElement, signal: AbortSignal): Promise<void> {
	if (signal.aborted) throw signal.reason;
	const frameEvents = ['loadeddata', 'playing', 'resize'] as const;
	let cleanup = () => {};
	try {
		await new Promise<void>((resolve, reject) => {
			let playbackStarted = false;
			const checkFrame = () => {
				if (playbackStarted && hasQrVideoFrame(video)) resolve();
			};
			const abort = () => reject(signal.reason);
			const fail = () => reject(new Error('Camera frame unavailable'));
			const timer = setTimeout(fail, CAMERA_FRAME_TIMEOUT_MS);
			cleanup = () => {
				clearTimeout(timer);
				for (const event of frameEvents) video.removeEventListener(event, checkFrame);
				video.removeEventListener('error', fail);
				signal.removeEventListener('abort', abort);
			};
			for (const event of frameEvents) video.addEventListener(event, checkFrame);
			video.addEventListener('error', fail);
			signal.addEventListener('abort', abort, { once: true });
			Promise.resolve(video.play()).then(() => {
				playbackStarted = true;
				checkFrame();
			}, reject);
		});
	} finally {
		cleanup();
	}
}

export async function decodeQrFromVideoFrame(
	video: HTMLVideoElement,
	detector: BarcodeDetectorLike,
): Promise<QrDecodeResult | null> {
	if (!hasQrVideoFrame(video)) {
		return null;
	}
	const hits = await detector.detect(video);
	for (const hit of hits) {
		if (typeof hit.rawValue === 'string' && hit.rawValue.trim()) {
			return sanitizeDecodedQrText(hit.rawValue);
		}
	}
	return null;
}

function loadHtmlImageFromObjectUrl(objectUrl: string): Promise<HTMLImageElement> {
	return new Promise((resolve, reject) => {
		const img = new Image();
		img.decoding = 'async';
		img.onload = () => resolve(img);
		img.onerror = () => reject(new Error('无法解码图片文件'));
		img.src = objectUrl;
	});
}

export async function decodeQrFromImageFile(file: File): Promise<QrDecodeResult> {
	if (!file || file.size <= 0) {
		return { ok: false, error: '所选图片文件为空，请重新选择。' };
	}
	if (file.size > MAX_QR_IMAGE_BYTES) {
		return { ok: false, error: '图片体积超过 15 MB 限制，请选择更小的二维码图片。' };
	}
	if (file.type && !file.type.toLowerCase().startsWith('image/')) {
		return { ok: false, error: '请选择 PNG、JPEG 或 WEBP 等常见图片格式。' };
	}

	const supported = await isQrBarcodeDetectorAvailable();
	const detector = supported ? createQrBarcodeDetector() : null;
	if (!detector) {
		return {
			ok: false,
			error: '当前环境不支持本地二维码解码，请复制链接后粘贴。',
		};
	}

	let bitmap: ImageBitmap | null = null;
	let objectUrl: string | null = null;

	try {
		let source: ImageBitmapSource;
		if (typeof createImageBitmap === 'function') {
			bitmap = await createImageBitmap(file);
			source = bitmap;
		} else if (typeof URL !== 'undefined' && typeof URL.createObjectURL === 'function' && typeof Image !== 'undefined') {
			objectUrl = URL.createObjectURL(file);
			source = await loadHtmlImageFromObjectUrl(objectUrl);
		} else {
			return {
				ok: false,
				error: '当前环境不支持读取图片内容，请复制链接后粘贴。',
			};
		}

		const hits = await detector.detect(source);
		for (const hit of hits) {
			if (typeof hit.rawValue === 'string' && hit.rawValue.trim()) {
				return sanitizeDecodedQrText(hit.rawValue);
			}
		}
		return {
			ok: false,
			error: '未在图片中识别到有效二维码，请确认二维码清晰完整后重试。',
		};
	} catch {
		return {
			ok: false,
			error: '读取或解码二维码图片失败，请更换清晰的二维码图片重试。',
		};
	} finally {
		if (bitmap) {
			try {
				bitmap.close();
			} catch {
				// Ignore bitmap close errors
			}
		}
		if (objectUrl && typeof URL !== 'undefined' && typeof URL.revokeObjectURL === 'function') {
			try {
				URL.revokeObjectURL(objectUrl);
			} catch {
				// Ignore revoke errors
			}
		}
	}
}

function isZeroNativeOutbound(item: unknown): boolean {
	if (!item || typeof item !== 'object') return false;
	const proto = (item as Record<string, unknown>).protocol;
	return proto !== null && typeof proto === 'object';
}

function countSurgeProxyEntries(content: string): { hasProxySection: boolean; proxyCount: number } {
	let inProxySection = false;
	let hasProxySection = false;
	let proxyCount = 0;

	for (const rawLine of content.split(/\r?\n/)) {
		const line = rawLine.trim();
		if (!line || line.startsWith('#') || line.startsWith(';') || line.startsWith('//')) {
			continue;
		}
		const sectionMatch = /^\[([^\]]+)\]$/.exec(line);
		if (sectionMatch) {
			inProxySection = sectionMatch[1].trim().toLowerCase() === 'proxy';
			if (inProxySection) hasProxySection = true;
			continue;
		}
		if (inProxySection && line.includes('=')) {
			proxyCount += 1;
		}
	}

	return { hasProxySection, proxyCount };
}

function decodeBase64Utf8(raw: string): string | null {
	const compact = raw.replace(/\s+/g, '');
	if (compact.length < 16 || !/^[A-Za-z0-9+/=_-]+$/.test(compact)) {
		return null;
	}
	let normalized = compact.replace(/-/g, '+').replace(/_/g, '/');
	const remainder = normalized.length % 4;
	if (remainder === 1) return null;
	if (remainder > 0) {
		normalized += '='.repeat(4 - remainder);
	}
	try {
		const binary = atob(normalized);
		const bytes = new Uint8Array(binary.length);
		for (let i = 0; i < binary.length; i += 1) {
			bytes[i] = binary.charCodeAt(i);
		}
		return new TextDecoder('utf-8', { fatal: true }).decode(bytes);
	} catch {
		return null;
	}
}

function countClashYamlProxies(content: string): number {
	const lines = content.split(/\r?\n/);
	let inProxiesSection = false;
	let sectionIndent = 0;
	let itemIndent: number | null = null;
	let count = 0;

	for (const rawLine of lines) {
		const trimmed = rawLine.trim();
		if (!trimmed || trimmed.startsWith('#')) {
			continue;
		}
		const indent = rawLine.length - rawLine.trimStart().length;
		const body = rawLine.trimStart();

		if (!inProxiesSection) {
			if (indent === 0) {
				const keyMatch = /^proxies\s*:\s*(.*)$/.exec(body);
				if (keyMatch) {
					const rest = keyMatch[1].replace(/\s+#.*$/, '').trim();
					if (rest.startsWith('[')) {
						// Inline flow sequence on the `proxies:` line itself, e.g. `proxies: [{ name: A }, { name: B }]`
						const inlineMaps = rest.match(/\{[^}]*\bname\s*:/g);
						return inlineMaps ? inlineMaps.length : 0;
					}
					if (rest && rest !== '|' && rest !== '>') {
						// e.g. `proxies: null` or scalar
						return 0;
					}
					inProxiesSection = true;
					sectionIndent = indent;
					itemIndent = null;
				}
			}
			continue;
		}

		// Stop as soon as the next top-level (non-sequence) YAML key begins (e.g. `proxy-groups:`, `rules:`, `rule-providers:`).
		if (indent <= sectionIndent && !body.startsWith('-')) {
			inProxiesSection = false;
			continue;
		}

		// Match sequence item entries directly inside `proxies:` (supports both indented and flush-left `- ...` items,
		// block mappings like `- name: ...` or `- type: ...`, and flow mappings like `- { name: ..., type: ... }`).
		if (/^-(?:\s+|$)/.test(body)) {
			if (itemIndent === null) {
				itemIndent = indent;
			}
			if (indent === itemIndent) {
				const itemRest = body.slice(1).trim();
				if (
					itemRest === '' ||
					itemRest.startsWith('{') ||
					/^[A-Za-z0-9_"'$-]+\s*:/.test(itemRest)
				) {
					count += 1;
				}
			}
		}
	}

	return count;
}

function detectPlaintextImportSourceFormat(
	trimmed: string,
	options: { reportMalformedJson: boolean },
): DetectedImportSourceFormat | null {
	if (!trimmed) return null;

	if (trimmed.startsWith('{') && trimmed.endsWith('}')) {
		try {
			const obj = JSON.parse(trimmed) as Record<string, unknown>;
			if (obj && typeof obj === 'object' && !Array.isArray(obj)) {
				const hasOutboundsArray = Array.isArray(obj.outbounds);
				const isZeroNative =
					'outbound_groups' in obj ||
					(hasOutboundsArray && (obj.outbounds as unknown[]).some(isZeroNativeOutbound));

				if (hasOutboundsArray && !isZeroNative) {
					const count = (obj.outbounds as unknown[]).length;
					return {
						kind: 'singbox',
						label: count > 0 ? `sing-box JSON · ${count} 个出站` : 'sing-box JSON 配置',
						valid: true,
					};
				}

				const outbounds = hasOutboundsArray
					? (obj.outbounds as unknown[]).length
					: Array.isArray(obj.proxies)
						? obj.proxies.length
						: 0;
				return {
					kind: 'json',
					label: outbounds > 0 ? `Zero JSON · ${outbounds} 个节点` : 'Zero JSON 配置',
					valid: true,
				};
			}
		} catch {
			if (options.reportMalformedJson) {
				return { kind: 'unknown', label: 'JSON 格式不完整，请检查内容', valid: false };
			}
			return null;
		}
	}

	const surgeInfo = countSurgeProxyEntries(trimmed);
	if (surgeInfo.hasProxySection) {
		return {
			kind: 'surge',
			label:
				surgeInfo.proxyCount > 0
					? `Surge 配置 · ${surgeInfo.proxyCount} 个节点`
					: 'Surge 配置内容',
			valid: true,
		};
	}

	if (/(^|\n)\s*(proxies|outbounds|proxy-groups)\s*:/m.test(trimmed)) {
		const count = countClashYamlProxies(trimmed);
		return {
			kind: 'yaml',
			label: count > 0 ? `Clash YAML · ${count} 个节点` : 'Clash YAML 配置',
			valid: true,
		};
	}

	const uriLines = trimmed
		.split(/\r?\n/)
		.map((l) => l.trim())
		.filter((l) => NODE_URI_LINE_RE.test(l));
	if (uriLines.length > 0) {
		return {
			kind: 'uri',
			label: `节点链接 · ${uriLines.length} 个节点`,
			valid: true,
		};
	}

	return null;
}

export function detectMobileImportSourceFormat(raw: string): DetectedImportSourceFormat | null {
	const trimmed = raw.replace(/^\uFEFF/, '').trim();
	if (!trimmed) return null;

	if (/^https?:\/\/\S+$/i.test(trimmed)) {
		try {
			new URL(trimmed);
			return { kind: 'url', label: '远程订阅链接', valid: true };
		} catch {
			return { kind: 'unknown', label: '链接格式有误，请检查地址', valid: false };
		}
	}

	const plaintext = detectPlaintextImportSourceFormat(trimmed, { reportMalformedJson: true });
	if (plaintext) {
		return plaintext;
	}

	const decoded = decodeBase64Utf8(trimmed);
	if (decoded !== null) {
		const decodedTrimmed = decoded.replace(/^\uFEFF/, '').trim();
		const inner = detectPlaintextImportSourceFormat(decodedTrimmed, {
			reportMalformedJson: false,
		});
		if (inner?.valid) {
			if (inner.kind === 'uri') {
				const count = decodedTrimmed
					.split(/\r?\n/)
					.filter((l) => NODE_URI_LINE_RE.test(l.trim())).length;
				return {
					kind: 'base64',
					label: count > 0 ? `Base64 订阅 · ${count} 个节点` : 'Base64 订阅内容',
					valid: true,
				};
			}
			return {
				kind: inner.kind,
				label: `Base64 · ${inner.label}`,
				valid: true,
			};
		}
		if (NODE_URI_ANY_RE.test(decodedTrimmed)) {
			const count = decodedTrimmed
				.split(/\r?\n/)
				.filter((l) => NODE_URI_LINE_RE.test(l.trim())).length;
			return {
				kind: 'base64',
				label: count > 0 ? `Base64 订阅 · ${count} 个节点` : 'Base64 订阅内容',
				valid: true,
			};
		}
	}

	return {
		kind: 'unknown',
		label: '未识别格式，请输入订阅链接、Clash YAML、sing-box、Surge、节点链接或 Base64',
		valid: false,
	};
}
