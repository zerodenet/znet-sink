<script lang="ts">
	import { onDestroy, tick, untrack } from 'svelte';
	import { Camera, Image as ImageIcon, RotateCw, ScanLine, Settings, ShieldAlert } from '@lucide/svelte';
	import { Input } from '$lib/components/ui/input';
	import * as Sheet from '$lib/components/ui/sheet';
	import {
		createQrBarcodeDetector,
		decodeQrFromImageFile,
		decodeQrFromVideoFrame,
		hasNativeQrScannerBridge,
		invokeNativeQrScanner,
		isQrBarcodeDetectorAvailable,
		startQrCameraPreview,
		type BarcodeDetectorLike,
	} from '$lib/features/mobile-v2/qr-scanner';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import {
		checkRuntimePermission,
		openAppSettings,
		requestRuntimePermission,
		resolveCameraPermissionOutcome,
	} from '$lib/services/mobile-permissions';

	type CameraState =
		| 'idle'
		| 'starting'
		| 'active'
		| 'permission-denied'
		| 'permission-permanently-denied'
		| 'no-camera'
		| 'unsupported'
		| 'error';

	let {
		open = $bindable(false),
		onOpenChange,
		onDetected,
		onFallbackAction,
		fallbackActionLabel = '返回粘贴链接或配置',
	}: {
		open?: boolean;
		onOpenChange?: (next: boolean) => void;
		onDetected?: (text: string) => void;
		onFallbackAction?: () => void;
		fallbackActionLabel?: string;
	} = $props();

	// Non-reactive DOM ref so mounting/unmounting <video> never re-triggers $effect.
	let videoEl: HTMLVideoElement | null = null;

	function registerVideoEl(node: HTMLVideoElement) {
		videoEl = node;
		return {
			destroy() {
				if (videoEl === node) {
					try {
						node.pause();
						node.srcObject = null;
					} catch {
						// Ignore video element teardown errors
					}
					videoEl = null;
				}
			},
		};
	}
	let fileInputRef = $state<HTMLElement | null>(null);
	let cameraState = $state<CameraState>('idle');
	let previewAttached = $state(false);
	let cameraMessage = $state<string | null>(null);
	let imageError = $state<string | null>(null);
	let decodingImage = $state(false);
	let nativeScanning = $state(false);
	let localDecoderAvailable = $state<boolean | null>(null);
	let awaitingCameraSettingsReturn = $state(false);

	let mounted = true;
	let activeStream: MediaStream | null = null;
	let previewStart: AbortController | null = null;
	let activeDetector: BarcodeDetectorLike | null = null;
	let rafId: number | null = null;
	let scanTimerId: ReturnType<typeof setTimeout> | null = null;
	let sheetSessionId = 0;
	let cameraSessionId = 0;
	let galleryTaskId = 0;
	let nativeTaskId = 0;
	let detectInFlight = false;

	const nativeBridgeAvailable = $derived(open ? hasNativeQrScannerBridge() : false);
	const canUseGalleryDecode = $derived(localDecoderAvailable === true);
	const showCameraFallbackPrimary = $derived(
		cameraState === 'permission-denied' ||
			cameraState === 'permission-permanently-denied' ||
			cameraState === 'no-camera' ||
			cameraState === 'error',
	);

	function isSheetSessionActive(session: number): boolean {
		return mounted && open && session === sheetSessionId;
	}

	function isCameraSessionActive(sheetSession: number, camSession: number): boolean {
		return isSheetSessionActive(sheetSession) && camSession === cameraSessionId;
	}

	function stopMediaStream(stream: MediaStream | null) {
		if (!stream) return;
		for (const track of stream.getTracks()) {
			try {
				track.stop();
			} catch {
				// Ignore track stop failures during teardown
			}
		}
	}

	function stopCameraResources(invalidateCameraSession = true) {
		if (invalidateCameraSession) {
			cameraSessionId += 1;
		}
		previewStart?.abort();
		previewStart = null;
		previewAttached = false;
		if (rafId !== null && typeof cancelAnimationFrame === 'function') {
			cancelAnimationFrame(rafId);
			rafId = null;
		}
		if (scanTimerId !== null) {
			clearTimeout(scanTimerId);
			scanTimerId = null;
		}
		if (activeStream) {
			stopMediaStream(activeStream);
			activeStream = null;
		}
		if (videoEl) {
			try {
				videoEl.pause();
				videoEl.srcObject = null;
			} catch {
				// Ignore video element teardown errors
			}
		}
		activeDetector = null;
		detectInFlight = false;
	}

	function invalidateSheetSession() {
		sheetSessionId += 1;
		galleryTaskId += 1;
		nativeTaskId += 1;
		stopCameraResources(true);
		decodingImage = false;
		nativeScanning = false;
	}

	function closeSheet() {
		invalidateSheetSession();
		open = false;
		onOpenChange?.(false);
	}

	function handleScanSuccess(text: string, sheetSession: number) {
		if (!isSheetSessionActive(sheetSession)) return;
		invalidateSheetSession();
		open = false;
		onOpenChange?.(false);
		onDetected?.(text);
		mobileApp.showToast('已识别二维码内容');
	}

	function scheduleNextScanFrame(sheetSession: number, camSession: number) {
		if (!isCameraSessionActive(sheetSession, camSession)) return;
		scanTimerId = setTimeout(() => {
			scanTimerId = null;
			if (!isCameraSessionActive(sheetSession, camSession)) return;
			if (typeof requestAnimationFrame === 'function') {
				rafId = requestAnimationFrame(() => {
					rafId = null;
					void runSingleScanTick(sheetSession, camSession);
				});
			} else {
				void runSingleScanTick(sheetSession, camSession);
			}
		}, 200);
	}

	async function runSingleScanTick(sheetSession: number, camSession: number) {
		if (!isCameraSessionActive(sheetSession, camSession)) return;
		if (detectInFlight || !videoEl || !activeDetector) {
			scheduleNextScanFrame(sheetSession, camSession);
			return;
		}
		detectInFlight = true;
		try {
			const hit = await decodeQrFromVideoFrame(videoEl, activeDetector);
			if (!isCameraSessionActive(sheetSession, camSession)) return;
			if (hit) {
				if (hit.ok) {
					handleScanSuccess(hit.text, sheetSession);
					return;
				}
				imageError = hit.error;
			}
		} catch {
			// Ignore transient single-frame detection errors and keep scanning
		} finally {
			detectInFlight = false;
		}
		scheduleNextScanFrame(sheetSession, camSession);
	}

	async function attachStreamAndPlay(
		stream: MediaStream,
		detector: BarcodeDetectorLike,
		sheetSession: number,
		camSession: number,
	): Promise<boolean> {
		activeStream = stream;
		activeDetector = detector;
		previewAttached = true;

		// Do not mount the WebView video element before a camera source is available.
		await tick();
		if (!isCameraSessionActive(sheetSession, camSession)) {
			return false;
		}
		if (!videoEl) {
			stopCameraResources(false);
			cameraState = 'error';
			cameraMessage = '摄像头预览组件初始化失败，请重试或从相册识别二维码。';
			return false;
		}

		const startup = new AbortController();
		previewStart = startup;
		try {
			videoEl.srcObject = stream;
			await startQrCameraPreview(videoEl, startup.signal);
		} catch {
			if (!isCameraSessionActive(sheetSession, camSession)) return false;
			stopCameraResources(false);
			cameraState = 'error';
			cameraMessage = '未能获取摄像头画面，请重试或从相册识别二维码。';
			return false;
		} finally {
			if (previewStart === startup) previewStart = null;
		}

		if (!isCameraSessionActive(sheetSession, camSession)) return false;

		cameraState = 'active';
		scheduleNextScanFrame(sheetSession, camSession);
		return true;
	}

	async function startCameraScan(existingSheetSession?: number, existingCamSession?: number) {
		const sheetSession = existingSheetSession ?? sheetSessionId;
		const camSession =
			existingCamSession !== undefined
				? (stopCameraResources(false), existingCamSession)
				: (stopCameraResources(true), cameraSessionId);
		cameraMessage = null;
		imageError = null;
		if (existingSheetSession !== undefined) {
			localDecoderAvailable = null;
		}

		try {
			cameraState = 'starting';
			// Always request runtime camera permission FIRST before checking WebView camera/decoder capabilities,
			// so Android displays the native camera permission prompt immediately when ungranted.
			const permResult = await requestRuntimePermission('camera');
			if (!isCameraSessionActive(sheetSession, camSession)) return;
			const permOutcome = resolveCameraPermissionOutcome(permResult);

			const detectorAvailable = await isQrBarcodeDetectorAvailable();
			if (!isCameraSessionActive(sheetSession, camSession)) return;
			const detector = detectorAvailable ? createQrBarcodeDetector() : null;
			localDecoderAvailable = Boolean(detector);

			if (permOutcome.action === 'denied') {
				cameraState = 'permission-denied';
				cameraMessage = permOutcome.message;
				return;
			}
			if (permOutcome.action === 'permanently_denied') {
				cameraState = 'permission-permanently-denied';
				cameraMessage = permOutcome.message;
				return;
			}

			if (!detector) {
				cameraState = 'unsupported';
				cameraMessage = hasNativeQrScannerBridge()
					? '当前系统不支持本地识别二维码，可使用下方系统扫码，或返回粘贴订阅链接 / 配置文件导入。'
					: '当前系统不支持本地识别二维码，请直接粘贴订阅链接或导入配置文件。';
				return;
			}

			if (
				typeof navigator === 'undefined' ||
				!navigator.mediaDevices ||
				typeof navigator.mediaDevices.getUserMedia !== 'function'
			) {
				cameraState = 'no-camera';
				cameraMessage = '当前设备未提供摄像头访问接口，请直接从相册选择二维码图片识别。';
				return;
			}

			let stream: MediaStream;
			try {
				stream = await navigator.mediaDevices.getUserMedia({
					video: { facingMode: { ideal: 'environment' } },
					audio: false,
				});
			} catch (primaryErr) {
				const primaryName = primaryErr instanceof Error ? primaryErr.name : '';
				if (
					primaryName === 'NotAllowedError' ||
					primaryName === 'PermissionDeniedError' ||
					primaryName === 'SecurityError'
				) {
					throw primaryErr;
				}
				stream = await navigator.mediaDevices.getUserMedia({
					video: true,
					audio: false,
				});
			}

			if (!isCameraSessionActive(sheetSession, camSession)) {
				stopMediaStream(stream);
				return;
			}

			await attachStreamAndPlay(stream, detector, sheetSession, camSession);
		} catch (err) {
			if (!isCameraSessionActive(sheetSession, camSession)) return;
			const errorName = err instanceof Error ? err.name : '';
			if (import.meta.env.DEV) {
				console.debug('[qr-scan] camera init failed', errorName || 'unknown');
			}
			if (
				errorName === 'NotAllowedError' ||
				errorName === 'PermissionDeniedError' ||
				errorName === 'SecurityError'
			) {
				cameraState = 'permission-denied';
				cameraMessage = '相机权限被拒绝，请重新授权或从相册选择二维码。';
			} else if (
				errorName === 'NotFoundError' ||
				errorName === 'DevicesNotFoundError' ||
				errorName === 'OverconstrainedError'
			) {
				cameraState = 'no-camera';
				cameraMessage = '未检测到可用后置或前置摄像头，请从相册选择二维码图片识别。';
			} else {
				cameraState = 'error';
				cameraMessage = '启动摄像头失败，请重试或改用相册选择二维码图片。';
			}
		}
	}

	async function handleOpenCameraSettings() {
		try {
			const res = await openAppSettings('app_details');
			if (res.opened) {
				awaitingCameraSettingsReturn = true;
			} else {
				mobileApp.showToast('请前往系统设置开启相机权限');
			}
		} catch {
			mobileApp.showToast('无法打开系统设置，请手动前往应用权限管理开启相机权限');
		}
	}

	async function handleImageFileChange(event: Event) {
		const input = event.currentTarget as HTMLInputElement | null;
		const file = input?.files?.[0];
		if (!file) return;
		if (!mounted || !open || !canUseGalleryDecode || decodingImage) {
			if (input) input.value = '';
			return;
		}
		const sheetSession = sheetSessionId;
		const taskId = ++galleryTaskId;
		imageError = null;
		decodingImage = true;
		try {
			const result = await decodeQrFromImageFile(file);
			if (!isSheetSessionActive(sheetSession) || taskId !== galleryTaskId) return;
			if (result.ok) {
				handleScanSuccess(result.text, sheetSession);
			} else {
				imageError = result.error;
			}
		} catch (err) {
			if (import.meta.env.DEV) {
				console.debug('[qr-scan] gallery decode error', err instanceof Error ? err.name : 'unknown');
			}
			if (isSheetSessionActive(sheetSession) && taskId === galleryTaskId) {
				imageError = '读取或解码二维码图片失败，请更换清晰的二维码图片重试。';
			}
		} finally {
			if (taskId === galleryTaskId) {
				decodingImage = false;
			}
			if (input) input.value = '';
		}
	}

	async function handleNativeBridgeScan() {
		if (nativeScanning || !mounted || !open) return;
		const sheetSession = sheetSessionId;
		const taskId = ++nativeTaskId;
		imageError = null;
		nativeScanning = true;
		try {
			const permResult = await requestRuntimePermission('camera');
			if (!isSheetSessionActive(sheetSession) || taskId !== nativeTaskId) return;
			const permOutcome = resolveCameraPermissionOutcome(permResult);
			if (permOutcome.action === 'denied') {
				cameraState = 'permission-denied';
				cameraMessage = permOutcome.message;
				return;
			}
			if (permOutcome.action === 'permanently_denied') {
				cameraState = 'permission-permanently-denied';
				cameraMessage = permOutcome.message;
				return;
			}
			const res = await invokeNativeQrScanner();
			if (!isSheetSessionActive(sheetSession) || taskId !== nativeTaskId) return;
			if (res.ok) {
				handleScanSuccess(res.text, sheetSession);
			} else {
				imageError = res.error;
			}
		} catch (err) {
			if (import.meta.env.DEV) {
				console.debug('[qr-scan] native bridge error', err instanceof Error ? err.name : 'unknown');
			}
			if (isSheetSessionActive(sheetSession) && taskId === nativeTaskId) {
				imageError = '系统扫码调用失败，请改用摄像头或粘贴链接导入。';
			}
		} finally {
			if (taskId === nativeTaskId) {
				nativeScanning = false;
			}
		}
	}

	$effect(() => {
		const isOpen = open;
		if (!isOpen) {
			untrack(() => {
				invalidateSheetSession();
				localDecoderAvailable = null;
				awaitingCameraSettingsReturn = false;
				cameraState = 'idle';
				cameraMessage = null;
				imageError = null;
			});
			return;
		}

		const nextSheetSession = untrack(() => {
			invalidateSheetSession();
			const activeSheetSession = sheetSessionId;
			const activeCamSession = cameraSessionId;
			void startCameraScan(activeSheetSession, activeCamSession);
			return activeSheetSession;
		});

		const onCaptureAndroidBack = (event: Event) => {
			event.preventDefault();
			event.stopImmediatePropagation();
			closeSheet();
		};
		const onReturnFromSettings = () => {
			if (!awaitingCameraSettingsReturn || !isSheetSessionActive(nextSheetSession)) return;
			if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
			awaitingCameraSettingsReturn = false;
			void checkRuntimePermission('camera')
				.then((res) => {
					if (!isSheetSessionActive(nextSheetSession)) return;
					if (res.status === 'granted') {
						void startCameraScan();
					}
				})
				.catch((err) => {
					if (import.meta.env.DEV) {
						console.debug('[qr-scan] permission recheck failed', err instanceof Error ? err.name : 'unknown');
					}
				});
		};
		window.addEventListener('mobile:back', onCaptureAndroidBack, true);
		window.addEventListener('focus', onReturnFromSettings);
		document.addEventListener('visibilitychange', onReturnFromSettings);

		return () => {
			window.removeEventListener('mobile:back', onCaptureAndroidBack, true);
			window.removeEventListener('focus', onReturnFromSettings);
			document.removeEventListener('visibilitychange', onReturnFromSettings);
			untrack(() => {
				if (sheetSessionId === nextSheetSession) {
					invalidateSheetSession();
				} else {
					stopCameraResources(false);
				}
			});
		};
	});

	onDestroy(() => {
		mounted = false;
		invalidateSheetSession();
	});
</script>

<Sheet.Root
	{open}
	onOpenChange={(next) => {
		if (!next) {
			closeSheet();
			return;
		}
		open = true;
		onOpenChange?.(true);
	}}
>
	<Sheet.Content variant="mobile" title="扫码添加订阅" class="flex max-h-[88dvh] flex-col overflow-hidden">
		<div class="min-h-0 flex-1 overflow-y-auto pb-2">
			<!-- Mode 1: Camera Live Viewfinder or Honest Fallback -->
			{#if cameraState === 'active' || cameraState === 'starting'}
				<div class="relative mb-3 aspect-[4/3] w-full overflow-hidden rounded-2xl border border-m-edge bg-m-fill">
					{#if previewAttached}
						<video
							use:registerVideoEl
							muted
							playsinline
							autoplay
							aria-hidden={cameraState !== 'active'}
							aria-label="二维码实时扫码取景画面"
							class="pointer-events-none absolute inset-0 h-full w-full object-cover"
							class:opacity-0={cameraState !== 'active'}
						></video>
					{/if}

					<!-- Viewfinder framing overlay -->
					<div class="pointer-events-none absolute inset-0 flex flex-col items-center justify-center p-6">
						<div class="relative size-44 rounded-2xl border-2 border-m-blue/80 shadow-[0_0_0_9999px_rgba(0,0,0,0.34)]">
							<span class="absolute -top-0.5 -left-0.5 h-5 w-5 rounded-tl-xl border-t-[3px] border-l-[3px] border-m-blue"></span>
							<span class="absolute -top-0.5 -right-0.5 h-5 w-5 rounded-tr-xl border-t-[3px] border-r-[3px] border-m-blue"></span>
							<span class="absolute -bottom-0.5 -left-0.5 h-5 w-5 rounded-bl-xl border-b-[3px] border-l-[3px] border-m-blue"></span>
							<span class="absolute -bottom-0.5 -right-0.5 h-5 w-5 rounded-br-xl border-b-[3px] border-r-[3px] border-m-blue"></span>
						</div>
						<span role="status" class="mt-3 rounded-full bg-m-elev/90 px-3 py-1 text-[12px] leading-[16px] font-medium text-m-text shadow-sm">
							{cameraState === 'starting' ? '正在打开摄像头…' : '将订阅或节点二维码置于框内'}
						</span>
					</div>
				</div>
			{:else}
				<div class="mb-3 rounded-2xl bg-m-card px-5 py-6 text-center shadow-(--m-card-shadow)">
					<span
						class="mx-auto mb-3 grid size-12 place-items-center rounded-2xl {cameraState === 'permission-denied' || cameraState === 'permission-permanently-denied'
							? 'bg-m-red-soft text-m-red'
							: 'bg-m-blue-soft text-m-blue'}"
						aria-hidden="true"
					>
						{#if cameraState === 'permission-denied' || cameraState === 'permission-permanently-denied'}
							<ShieldAlert size={22} strokeWidth={1.75} />
						{:else}
							<Camera size={22} strokeWidth={1.75} />
						{/if}
					</span>
					<div class="text-[16px] leading-[22px] font-medium text-m-text">
						{cameraState === 'permission-permanently-denied'
							? '相机权限已被系统禁止'
							: cameraState === 'permission-denied'
								? '相机权限被拒绝'
								: cameraState === 'no-camera'
									? '未检测到可用摄像头'
									: cameraState === 'unsupported'
										? '当前系统不支持本地识别二维码'
										: cameraState === 'idle'
											? '正在检测扫码能力…'
											: '摄像头预览不可用'}
					</div>
					<p class="mt-1.5 text-[13px] leading-[18px] font-normal text-m-muted">
						{cameraMessage ||
							(cameraState === 'unsupported'
								? '当前系统不支持本地识别二维码，请直接粘贴订阅链接或导入配置文件。'
								: '请从相册选择二维码图片识别，或返回粘贴订阅链接。')}
					</p>
				</div>
			{/if}

			{#if imageError}
				<p
					role="alert"
					class="mb-3 rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-red-text"
				>
					{imageError}
				</p>
			{/if}

			<!-- Mode 2: Gallery Image Decode (only mounted when local BarcodeDetector is available) -->
			<div class="flex flex-col gap-2.5">
				{#if canUseGalleryDecode}
					<!-- Hidden file picker (shared Input primitive to satisfy UI control contract) -->
					<Input
						bind:ref={fileInputRef}
						type="file"
						accept="image/*"
						aria-label="从相册选择二维码图片"
						onchange={handleImageFileChange}
						class="sr-only"
					/>
					<button
						data-slot="surface-button"
						type="button"
						disabled={decodingImage || !canUseGalleryDecode}
						class="flex min-h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] px-4 text-[16px] leading-[22px] font-semibold transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {showCameraFallbackPrimary
							? 'bg-m-accent-solid text-white'
							: 'bg-m-blue-soft text-m-blue-text'}"
						onclick={() => fileInputRef?.click()}
					>
						{#if decodingImage}
							<RotateCw size={18} strokeWidth={1.75} class="animate-spin" aria-hidden="true" />
							<span>正在识别图片二维码…</span>
						{:else}
							<ImageIcon size={18} strokeWidth={1.75} aria-hidden="true" />
							<span>从相册识别二维码</span>
						{/if}
					</button>
				{/if}

				{#if nativeBridgeAvailable}
					<button
						data-slot="surface-button"
						type="button"
						disabled={nativeScanning}
						class="flex min-h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] px-4 text-[16px] leading-[22px] font-semibold transition-transform duration-150 active:scale-[0.98] disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {cameraState === 'unsupported'
							? 'bg-m-accent-solid text-white'
							: 'bg-m-card text-m-blue-text shadow-(--m-card-shadow)'}"
						onclick={() => void handleNativeBridgeScan()}
					>
						<ScanLine size={18} strokeWidth={1.75} aria-hidden="true" />
						<span>{nativeScanning ? '正在调用系统扫码…' : '使用系统扫码'}</span>
					</button>
				{/if}

				{#if cameraState === 'unsupported' && !nativeBridgeAvailable}
					<button
						data-slot="surface-button"
						type="button"
						class="flex min-h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-accent-solid px-4 text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => {
							closeSheet();
							onFallbackAction?.();
						}}
					>
						{fallbackActionLabel}
					</button>
				{/if}

				{#if cameraState === 'permission-permanently-denied'}
					<button
						data-slot="surface-button"
						type="button"
						class="flex min-h-[50px] w-full items-center justify-center gap-1.5 rounded-[var(--m-r-cta)] bg-m-accent-solid px-4 text-[16px] leading-[22px] font-semibold text-white transition-transform duration-150 active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => void handleOpenCameraSettings()}
					>
						<Settings size={17} strokeWidth={1.75} aria-hidden="true" />
						<span>前往系统设置</span>
					</button>
				{:else if cameraState === 'permission-denied'}
					<button
						data-slot="surface-button"
						type="button"
						class="flex min-h-[48px] w-full items-center justify-center gap-1.5 rounded-[var(--m-r-cta)] bg-m-card px-4 text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-opacity duration-150 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => void startCameraScan()}
					>
						<RotateCw size={16} strokeWidth={2} aria-hidden="true" />
						<span>重新申请权限</span>
					</button>
				{:else if cameraState === 'error'}
					<button
						data-slot="surface-button"
						type="button"
						class="flex min-h-[48px] w-full items-center justify-center gap-1.5 rounded-[var(--m-r-cta)] bg-m-card px-4 text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-opacity duration-150 active:opacity-75 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => void startCameraScan()}
					>
						<RotateCw size={16} strokeWidth={2} aria-hidden="true" />
						<span>重试开启摄像头</span>
					</button>
				{/if}

				<button
					data-slot="surface-button"
					type="button"
					class="flex min-h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-card px-4 text-[16px] leading-[22px] font-medium text-m-blue-text shadow-(--m-card-shadow) transition-transform duration-150 active:scale-[0.98] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					onclick={closeSheet}
				>
					取消
				</button>
			</div>

			<p class="mt-3 px-1 text-center text-[12px] leading-[17px] text-m-muted">
				支持订阅链接、单条或多条节点链接、Clash YAML、sing-box、Surge 与 Base64 二维码。
			</p>
		</div>
	</Sheet.Content>
</Sheet.Root>
