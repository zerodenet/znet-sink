<script lang="ts">
	import { detectKernelVersion } from '$lib/services/kernel-version';
	import { inspectAndroidKernel, kernelProbeLabel, type AndroidKernelProbe } from '$lib/features/mobile/android-kernel';
	import { onMount } from 'svelte';
	import { getVersion } from '@tauri-apps/api/app';
	import { listen, type UnlistenFn } from '@tauri-apps/api/event';
	import { CheckCircle2, ChevronDown, Download, ExternalLink, Sparkles } from '@lucide/svelte';
	import { Button } from '$lib/components/ui/button';
	import { Card } from '$lib/components/ui/card';
	import * as Select from '$lib/components/ui/select';
	import { Switch } from '$lib/components/ui/switch';
	import { getMobilePlatformSnapshot, type MobilePlatformSnapshot } from '$lib/features/mobile/runtime';
	import {
		AndroidUpdateController,
		type AndroidUpdateView,
	} from '$lib/features/mobile/android-update';
	import {
		MobileReleaseBrowser,
		releaseComparison,
		type ReleaseBrowserState,
	} from '$lib/features/mobile/release-browser';
	import {
		MobileReleasePreferences,
		type ReleasePreferenceState,
	} from '$lib/features/mobile/release-preferences';
	import {
		MobileReleaseSchedule,
		type ReleaseScheduleState,
	} from '$lib/features/mobile/release-schedule';
	import { androidDownloadOffer, type AndroidDownloadOffer } from '$lib/features/mobile-v2/android-download-review';
	import { formatMobileBytes } from '$lib/features/mobile-v2/helpers';
	import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
	import {
		buildReleaseNotesView,
		type ReleaseNoteBlock,
		type ReleaseNoteInline,
	} from '$lib/features/mobile-v2/release-notes';
	import { androidUpdateGateway, mobileReleaseGateway } from '$lib/services/mobile-release';
	import { resolveInstallPermissionReturnOutcome } from '$lib/services/mobile-permissions';
	import { openExternalUrl } from '$lib/services/platform';
	import type {
		AndroidUpdateState,
		MobileRelease,
		MobileReleaseChannel,
		ReleasePreferences,
	} from '$lib/types/mobile-release';
	import MobileSubHeader from '../shared/MobileSubHeader.svelte';
	import AndroidUpdateDialog from './AndroidUpdateDialog.svelte';

	const RELEASES_URL = 'https://github.com/zerodenet/znet-sink/releases';
	const CORE_RELEASES_URL = 'https://github.com/zerodenet/core/releases';
	const ALLOWED_RELEASE_URL_RE = /^https:\/\/github\.com\/zerodenet\/(?:znet-sink|core)\/releases(?:\/|$)/;
	const SELECT_TRIGGER_CLASS =
		'flex h-11 w-auto min-w-0 max-w-[64%] items-center justify-end gap-1.5 rounded-[10px] border-0 bg-transparent px-1 text-right text-[16px] leading-[22px] font-normal text-m-blue-text shadow-none focus-visible:ring-0 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue [&_svg]:size-4 [&_svg]:stroke-[2] [&_svg]:text-m-dim';
	// Menu surface, rows and selected state come from the shared mobile select variant.
	const SELECT_ITEM_CLASS = 'font-num tnum';
	const CHANNELS: ReadonlyArray<{ value: MobileReleaseChannel; label: string }> = [
		{ value: 'stable', label: '稳定版' },
		{ value: 'preview', label: '测试版' },
		{ value: 'test', label: '开发版' },
	];

	const isTauriRuntime =
		typeof window !== 'undefined' &&
		Boolean((window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__);

	const browser = new MobileReleaseBrowser(
		mobileReleaseGateway,
		(value) => {
			catalogState = value;
		},
		'client',
	);
	let catalogState = $state<ReleaseBrowserState>(browser.state);

	let kernelManualCheckRequested = $state(false);

	const kernelBrowser = new MobileReleaseBrowser(
		mobileReleaseGateway,
		(value) => {
			kernelCatalogState = value;
			if (value.phase !== 'checking') {
				kernelManualCheckRequested = false;
			}
		},
		'kernel',
	);
	let kernelCatalogState = $state<ReleaseBrowserState>(kernelBrowser.state);
	let selectedKernelTag = $state('');
	let kernelVersionRow = $state<HTMLDivElement | null>(null);

	const preferences = new MobileReleasePreferences(mobileReleaseGateway, (value) => {
		preferenceState = value;
	});
	let preferenceState = $state<ReleasePreferenceState>(preferences.state);

	const schedule = new MobileReleaseSchedule(mobileReleaseGateway, (value) => {
		scheduleState = value;
	});
	let scheduleState = $state<ReleaseScheduleState>(schedule.state);

	const androidOwner = new AndroidUpdateController(androidUpdateGateway, (value) => {
		androidView = value;
	});
	let androidView = $state<AndroidUpdateView>(androidOwner.state);

	let runtimeVersion = $state<string | null>(null);
	let platform = $state<MobilePlatformSnapshot | null>(null);
	let fallbackChannel = $state<MobileReleaseChannel>('stable');
	let fallbackAutoCheck = $state(false);
	let awaitingInstallPermissionReturn = $state(false);
	let installPermissionDeniedHint = $state<string | null>(null);
	let downloadReview = $state.raw<AndroidDownloadOffer | null>(null);
	let manualClientCheck = $state(false);
	let confirmingDownload = $state(false);
	let checkButton: HTMLButtonElement;
	let reviewTrigger: HTMLButtonElement | null = null;
	let initialHostRead: Promise<unknown> | undefined;
	let reviewEpoch = 0;
	let destroyed = false;

	const currentVersionRaw = $derived((runtimeVersion ?? mobileApp.appVersion ?? '').trim() || null);
	const appVersionDisplay = $derived.by(() => {
		if (!currentVersionRaw) return null;
		const stripped = currentVersionRaw.replace(/^v/i, '').trim();
		return stripped || null;
	});
	let kernelProbe = $state<AndroidKernelProbe | null>(null);
	let probing = $state(false);
	let clientSummary: HTMLDivElement;
	let platformFailed = $state(false);

	async function readPlatform() {
		platformFailed = false;
		try {
			const snapshot = await getMobilePlatformSnapshot();
			if (destroyed) return;
			platform = snapshot;
			if (snapshot.platform === 'android') {
				void androidOwner.read();
				void probeKernel();
			}
		} catch {
			if (!destroyed) platformFailed = true;
		}
	}

	async function probeKernel() {
		if (probing || !isAndroid) return;
		probing = true;
		const result = await inspectAndroidKernel(detectKernelVersion);
		if (destroyed) return;
		kernelProbe = result;
		probing = false;
	}

	function checkBundledUpdate() {
		clientSummary.scrollIntoView({ block: 'start' });
		if (!androidActive) void handleCheckUpdates(checkButton);
	}

	const activeChannel = $derived<MobileReleaseChannel>(
		isTauriRuntime ? preferenceState.draft.clientChannel : fallbackChannel,
	);
	const activeKernelChannel = $derived<MobileReleaseChannel>(
		isTauriRuntime ? preferenceState.draft.kernelChannel : fallbackChannel,
	);
	const autoCheckEnabled = $derived(
		isTauriRuntime ? preferenceState.draft.clientAutoCheck : fallbackAutoCheck,
	);
	const preferenceBusy = $derived(
		isTauriRuntime &&
			(preferenceState.phase === 'loading' ||
				preferenceState.phase === 'saving' ||
				preferenceState.phase === 'confirming' ||
				preferenceState.phase === 'checking'),
	);
	const canConfirmPreferenceReceipt = $derived(
		isTauriRuntime &&
			preferenceState.phase === 'unknown' &&
			!preferenceState.confirmAttempted &&
			preferenceState.operation?.state === 'saved-awaiting-confirm' &&
			Boolean(preferenceState.operation?.reviewBinding),
	);

	const checking = $derived(manualClientCheck || catalogState.phase === 'checking');
	const kernelChecking = $derived(kernelCatalogState.phase === 'checking');
	const kernelRefreshAnimating = $derived(kernelChecking && kernelManualCheckRequested);
	const kernelCatalog = $derived(kernelCatalogState.catalog);
	const kernelReleases = $derived(kernelCatalog?.releases ?? []);
	const latestKernelRelease = $derived(kernelReleases[0] ?? null);
	const latestKernelVersionLabel = $derived.by(() => {
		if (kernelChecking && !latestKernelRelease) return '获取中…';
		const raw = latestKernelRelease?.version?.trim() || latestKernelRelease?.tagName?.trim();
		if (!raw) return kernelCatalogState.phase === 'error' ? '获取失败' : '暂无';
		return raw.startsWith('v') ? raw : `v${raw}`;
	});
	const activeChannelLabel = $derived(
		CHANNELS.find((item) => item.value === activeChannel)?.label ?? '稳定版',
	);
	const selectedKernelRelease = $derived(
		kernelReleases.find((release) => release.tagName === selectedKernelTag) ?? null,
	);
	const selectedKernelTriggerLabel = $derived.by(() => {
		if (kernelChecking) return '检查中…';
		if (selectedKernelRelease) {
			const idx = kernelReleases.findIndex((r) => r.tagName === selectedKernelRelease.tagName);
			return formatKernelOptionLabel(selectedKernelRelease, idx >= 0 ? idx : 0);
		}
		return '暂无版本';
	});
	const selectedKernelReleaseUrl = $derived.by(() => {
		const trimmed = selectedKernelRelease?.releaseUrl?.trim();
		if (trimmed && ALLOWED_RELEASE_URL_RE.test(trimmed)) return trimmed;
		return null;
	});
	const comparison = $derived(releaseComparison(catalogState.catalog, currentVersionRaw));
	const latestRelease = $derived(catalogState.catalog?.releases[0] ?? null);
	const latestVersionLabel = $derived.by(() => {
		const raw = latestRelease?.version?.trim();
		if (!raw) return null;
		return raw.startsWith('v') ? raw : `v${raw}`;
	});
	const publishedDateLabel = $derived.by(() => {
		const raw = latestRelease?.publishedAt?.trim();
		if (!raw) return null;
		const parsed = Date.parse(raw);
		if (!Number.isFinite(parsed)) return null;
		const d = new Date(parsed);
		const pad = (n: number) => String(n).padStart(2, '0');
		return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
	});

	const releaseNotes = $derived(buildReleaseNotesView(latestRelease?.notes, latestRelease?.version));
	let releaseNotesExpanded = $state(false);
	let releaseNotesCard = $state<HTMLElement | null>(null);
	const releaseNotesBlocks = $derived(
		releaseNotesExpanded || !releaseNotes.hasMore ? releaseNotes.blocks : releaseNotes.preview,
	);
	$effect(() => {
		// A different release starts collapsed again.
		void latestRelease?.tagName;
		releaseNotesExpanded = false;
	});
	function toggleReleaseNotes() {
		const collapsing = releaseNotesExpanded;
		releaseNotesExpanded = !releaseNotesExpanded;
		if (collapsing && releaseNotesCard && releaseNotesCard.getBoundingClientRect().top < 0) {
			releaseNotesCard.scrollIntoView({ block: 'start' });
		}
	}

	const isAndroid = $derived(platform?.platform === 'android');
	const kernelFootnote = $derived.by(() => {
		if (kernelCatalogState.phase === 'error') {
			return { isError: true, text: '上游发布记录获取失败，请检查网络后重试' };
		}
		if (kernelCatalogState.phase === 'ready' && kernelReleases.length === 0) {
			return {
				isError: false,
				text:
					isAndroid || kernelCatalog?.targetStatus === 'bundled-via-client'
						? '当前渠道暂无上游发布记录'
						: '当前渠道暂无可用内核版本',
			};
		}
		if (isAndroid || kernelCatalog?.targetStatus === 'bundled-via-client') {
			return { isError: false, text: '发布记录仅供查阅，选择后不会更换内核' };
		}
		if (selectedKernelRelease) {
			return { isError: false, text: '点击右侧「发布页」可查看内核变更说明' };
		}
		return null;
	});
	const androidSnapshot = $derived(isAndroid ? androidView.snapshot : null);
	const androidReady = $derived(androidView.phase === 'ready');
	const androidActive = $derived(
		Boolean(
			androidSnapshot &&
				!['idle', 'cancelled', 'failed', 'installed-confirmed', 'store-managed'].includes(
					androidSnapshot.state,
				),
		),
	);
	const downloadOffer = $derived(currentDownloadOffer());
	const reviewOpen = $derived(downloadReview !== null && downloadReview.key === downloadOffer?.key);
	const downloadProgress = $derived.by(() => {
		if (!androidSnapshot?.sizeBytes) return null;
		const total = Number(androidSnapshot.sizeBytes);
		const done = Number(androidSnapshot.downloadedBytes);
		if (!Number.isFinite(total) || total <= 0 || !Number.isFinite(done)) return null;
		const pct = Math.max(0, Math.min(100, Math.round((done / total) * 100)));
		return {
			pct,
			label: `${formatMobileBytes(done)} / ${formatMobileBytes(total)}`,
		};
	});

	const androidStatusText = $derived.by(() => {
		if (!androidSnapshot) return null;
		const labels: Record<AndroidUpdateState, string | null> = {
			idle: null,
			queued: '正在准备下载…',
			downloading: '正在下载新版本…',
			paused: '下载已暂停，等待网络恢复',
			verifying: '正在校验安装包…',
			ready: '安装包已就绪，点击安装',
			'preparing-install': '正在启动系统安装…',
			'awaiting-user': '请在系统弹窗中确认安装',
			installing: '正在安装更新…',
			'installed-confirmed': '更新已安装完成',
			cancelled: '已取消下载',
			failed: humanizeAndroidError(androidSnapshot.reason),
			unknown: '更新状态待刷新，请重新检查',
			'store-managed': '当前版本由应用商店管理更新',
		};
		return labels[androidSnapshot.state];
	});

	const statusSummary = $derived.by(() => {
		if (checking) return { tone: 'muted' as const, text: '正在检查更新…' };
		if (confirmingDownload) {
			return { tone: 'muted' as const, text: '正在请求下载…' };
		}
		if (isAndroid && (androidView.phase === 'unknown' || androidView.phase === 'error')) {
			return { tone: 'error' as const, text: '暂无法确认更新状态，请重新检查' };
		}
		if (androidStatusText && androidSnapshot?.state !== 'idle' && androidSnapshot?.state !== 'cancelled') {
			const tone =
				androidSnapshot?.state === 'failed'
					? ('error' as const)
					: androidSnapshot?.state === 'installed-confirmed'
						? ('success' as const)
						: ('accent' as const);
			return { tone, text: androidStatusText };
		}
		if (catalogState.phase === 'error') {
			return { tone: 'error' as const, text: '检查更新失败，请检查网络后重试' };
		}
		if (catalogState.phase === 'ready' && catalogState.catalogCurrent) {
			if (downloadOffer) return { tone: 'accent' as const, text: `发现新版本 v${downloadOffer.version}` };
			if (comparison === 'available' && latestVersionLabel) {
				return { tone: 'accent' as const, text: `发现新版本 ${latestVersionLabel}` };
			}
			if (comparison === 'no-update') {
				return { tone: 'success' as const, text: '当前已是最新版本' };
			}
			if (comparison === 'no-release') {
				return { tone: 'muted' as const, text: '当前渠道暂无新版本' };
			}
		}
		return { tone: 'muted' as const, text: '点击下方「检查更新」获取最新版本' };
	});

	const hasConditionalPrimaryAction = $derived(
		androidSnapshot?.state === 'ready' ||
			androidSnapshot?.state === 'awaiting-user' ||
			androidSnapshot?.state === 'store-managed' ||
			androidActive ||
			Boolean(downloadOffer) ||
			(comparison === 'available' && Boolean(latestRelease)),
	);

	function humanizeAndroidError(reason: string | null): string {
		if (!reason) return '下载或安装失败，请重试';
		const map: Record<string, string> = {
			'package-mismatch': '安装包与当前应用不匹配',
			'version-not-newer': '安装包版本不高于当前版本',
			'sdk-incompatible': '安装包不支持当前系统版本',
			'abi-incompatible': '安装包不兼容当前设备架构',
			'signer-mismatch': '安装包签名不一致，已取消安装',
			'digest-mismatch': '安装包校验失败，请重新下载',
			'unknown-source-permission-required': '请先在系统设置中允许安装应用',
			'system-user-cancelled-or-verification-aborted': '已取消安装',
			'system-install-blocked': '系统阻止了此次安装',
			'system-storage-unavailable': '设备存储空间不足',
			'storage-budget-unavailable': '设备存储空间不足',
			'download-network-interrupted': '网络中断，请稍后重试',
		};
		return map[reason] ?? '下载或安装失败，请重试';
	}

	function createOperationId(): string {
		if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
			return crypto.randomUUID();
		}
		const bytes = crypto.getRandomValues(new Uint8Array(16));
		bytes[6] = (bytes[6] & 15) | 64;
		bytes[8] = (bytes[8] & 63) | 128;
		const hex = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
		return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
	}

	function formatKernelOptionLabel(release: MobileRelease, index: number): string {
		const raw = release.version.trim();
		const normalized = raw.startsWith('v') ? raw : /^\d/.test(raw) ? `v${raw}` : raw;
		return index === 0 ? `${normalized} · 最新` : normalized;
	}

	function safeReleaseUrl(url: string | null | undefined, fallback: string): string {
		const trimmed = url?.trim();
		if (trimmed && ALLOWED_RELEASE_URL_RE.test(trimmed)) return trimmed;
		return fallback;
	}

	$effect(() => {
		browser.select('client', activeChannel);
		reviewEpoch++;
	});

	$effect(() => {
		kernelBrowser.select('kernel', activeKernelChannel);
	});

	$effect(() => {
		if (kernelReleases.length === 0) {
			selectedKernelTag = '';
			return;
		}
		if (!selectedKernelTag || !kernelReleases.some((r) => r.tagName === selectedKernelTag)) {
			selectedKernelTag = kernelReleases[0].tagName;
		}
	});

	$effect(() => {
		const saved = scheduleState.snapshot;
		if (scheduleState.phase === 'ready' && saved && saved.clientChannel === activeChannel) {
			browser.acceptCached(saved.cachedCatalog, saved.cacheCurrent);
		}
	});

	function currentDownloadOffer() {
		if (!isAndroid || preferenceState.phase !== 'ready' || !preferenceState.snapshot ||
			preferenceState.error ||
			catalogState.phase !== 'ready' || !catalogState.catalogCurrent || !androidReady) return null;
		return androidDownloadOffer(catalogState.catalog, activeChannel, androidSnapshot);
	}

	$effect(() => {
		if (!downloadReview) return;
		if (!reviewOpen || !downloadOffer) {
			downloadReview = null;
			return;
		}
		const timeout = setTimeout(() => { downloadReview = null; }, Math.max(0, downloadOffer.expiresAt - Date.now()));
		return () => clearTimeout(timeout);
	});

	function reviewDownload(trigger: HTMLButtonElement, expected?: AndroidDownloadOffer | null) {
		if (downloadReview || confirmingDownload) return;
		const offer = currentDownloadOffer();
		if (!offer || (expected !== undefined && offer.key !== expected?.key)) {
			if (expected === undefined) mobileApp.showToast('更新信息已变化，请重新检查');
			return;
		}
		reviewTrigger = trigger;
		downloadReview = offer;
	}

	async function handleCheckUpdates(trigger: HTMLButtonElement) {
		if (checking || confirmingDownload || downloadReview) return;
		if (!isTauriRuntime) {
			mobileApp.showToast('当前为浏览器预览，请在客户端内检查更新');
			return;
		}
		manualClientCheck = true;
		try {
			await initialHostRead;
			if (destroyed || document.visibilityState === 'hidden') return;
			const epoch = reviewEpoch;
			const channel = activeChannel;
			browser.select('client', channel);
			const checked = await browser.check();
			if (destroyed) return;
			void schedule.read();
			if (!isAndroid) return;
			await androidOwner.read();
			if (destroyed || epoch !== reviewEpoch || !checked) return;
			// A scheduler/cache wake is never permission to open a new review.
			reviewDownload(trigger, androidDownloadOffer(checked, channel, androidSnapshot));
		} finally {
			manualClientCheck = false;
		}
	}

	async function handleCheckKernelUpdates() {
		if (!isTauriRuntime) {
			mobileApp.showToast('请在客户端内检查内核版本');
			return;
		}
		if (kernelChecking) {
			kernelManualCheckRequested = true;
			return;
		}
		kernelManualCheckRequested = true;
		try {
			await kernelBrowser.check();
		} finally {
			if (kernelCatalogState.phase !== 'checking') {
				kernelManualCheckRequested = false;
			}
		}
	}

	async function persistPreference(
		patch: Partial<Pick<ReleasePreferences, 'clientChannel' | 'kernelChannel' | 'clientAutoCheck'>>,
	) {
		if (preferenceBusy) return;
		if (!isTauriRuntime) {
			if (patch.clientChannel) fallbackChannel = patch.clientChannel;
			if (typeof patch.clientAutoCheck === 'boolean') fallbackAutoCheck = patch.clientAutoCheck;
			return;
		}
		if (preferenceState.phase !== 'ready' || !preferenceState.snapshot) {
			mobileApp.showToast('正在加载更新设置，请稍后再试');
			return;
		}
		const prev = preferenceState.snapshot.preferences;
		const next: ReleasePreferences = { ...prev, ...patch };
		if (
			next.clientChannel === prev.clientChannel &&
			next.kernelChannel === prev.kernelChannel &&
			next.clientAutoCheck === prev.clientAutoCheck
		) {
			return;
		}
		preferences.edit(next);
		await preferences.save();
		if (destroyed) return;
		if (preferenceState.phase === 'ready' && !preferenceState.error) {
			if (patch.clientChannel) {
				browser.select('client', patch.clientChannel);
			}
			if (patch.kernelChannel) {
				kernelBrowser.select('kernel', patch.kernelChannel);
				selectedKernelTag = '';
			}
			void schedule.read();
			mobileApp.showToast('更新设置已保存');
		} else {
			if (preferenceState.phase === 'ready') {
				preferences.discardDraft();
			}
			mobileApp.showToast('保存设置失败，请稍后重试');
		}
	}

	function handleChannelChange(value: string) {
		if (value !== 'stable' && value !== 'preview' && value !== 'test') return;
		void persistPreference({ clientChannel: value, kernelChannel: value });
	}

	function handleAutoCheckChange(checked: boolean) {
		void persistPreference({ clientAutoCheck: checked });
	}

	async function handleConfirmPreferenceReceipt() {
		if (!canConfirmPreferenceReceipt) return;
		await preferences.confirm();
		if (destroyed) return;
		if (preferenceState.phase === 'ready' && !preferenceState.error) {
			browser.select('client', preferenceState.draft.clientChannel);
			kernelBrowser.select('kernel', preferenceState.draft.kernelChannel);
			void schedule.read();
			mobileApp.showToast('更新设置已保存');
		}
	}

	async function confirmDownload() {
		const reviewed = downloadReview;
		// Consume the intent synchronously, before any await or second tap.
		downloadReview = null;
		if (confirmingDownload || !reviewed || reviewed.key !== currentDownloadOffer()?.key) return;
		confirmingDownload = true;
		const epoch = reviewEpoch;
		try {
			await androidOwner.read();
			if (destroyed || epoch !== reviewEpoch || reviewed.key !== currentDownloadOffer()?.key) return;
			await androidOwner.download(reviewed.channel, reviewed.tag, reviewed.asset, createOperationId());
		} finally {
			confirmingDownload = false;
		}
	}

	async function handleRequestInstallPermission() {
		if (!androidReady) return;
		installPermissionDeniedHint = null;
		awaitingInstallPermissionReturn = true;
		await androidOwner.action('settings');
		if (destroyed) return;
		if (androidView.phase === 'unknown' || androidView.phase === 'error') {
			awaitingInstallPermissionReturn = false;
			mobileApp.showToast('无法打开系统安装权限页，请稍后重试');
		}
	}

	async function handleInstallApk() {
		const opId = androidSnapshot?.operationId;
		if (!opId || !androidReady || androidSnapshot?.state !== 'ready') return;
		if (androidSnapshot.installPermission === 'blocked') {
			await handleRequestInstallPermission();
			return;
		}
		installPermissionDeniedHint = null;
		await androidOwner.action('install', opId);
		if (destroyed) return;
		if (
			androidView.snapshot?.state === 'ready' &&
			androidView.snapshot.installPermission === 'blocked'
		) {
			awaitingInstallPermissionReturn = true;
		}
	}

	async function handleOpenReleasePage(
		url = latestRelease?.releaseUrl || RELEASES_URL,
		fallback = RELEASES_URL,
	) {
		const target = safeReleaseUrl(url, fallback);
		try {
			await openExternalUrl(target);
		} catch {
			mobileApp.showToast('无法打开外部链接，请在浏览器中访问');
		}
	}

	onMount(() => {
		let unlisten: UnlistenFn | null = null;
		let pollTimer: ReturnType<typeof setInterval> | null = null;

		if (isTauriRuntime) {
			const platformRead = Promise.allSettled([getVersion(), readPlatform()]).then(([verRes]) => {
				if (!destroyed && verRes.status === 'fulfilled' && verRes.value.trim()) {
					runtimeVersion = verRes.value.trim();
				}
			});
			initialHostRead = Promise.all([platformRead, preferences.read()]);
			void schedule.read();
			void kernelBrowser.check();

			void listen('mobile-release:schedule-updated', async () => {
				if (destroyed) return;
				await schedule.read();
				if (!destroyed && scheduleState.phase === 'ready' && scheduleState.snapshot?.clientChannel !== activeChannel) {
					reviewEpoch++;
					downloadReview = null;
					void preferences.read();
				}
			})
				.then((stop) => {
					if (destroyed) stop();
					else unlisten = stop;
				})
				.catch(() => {});

			pollTimer = setInterval(() => {
				if (
					!destroyed &&
					document.visibilityState === 'visible' &&
					isAndroid &&
					androidView.phase === 'ready' &&
					androidActive
				) {
					void androidOwner.read();
				}
			}, 2000);
		}

		const handleReturnToForeground = () => {
			if (destroyed || !isTauriRuntime) return;
			if (document.visibilityState === 'hidden') {
				reviewEpoch++;
				downloadReview = null;
				return;
			}
			void schedule.read();
			void preferences.read();
			if (isAndroid) {
				const wasAwaitingInstallPerm = awaitingInstallPermissionReturn;
				void androidOwner.read().then(() => {
					if (destroyed) return;
					if (!wasAwaitingInstallPerm) {
						if (androidView.snapshot?.installPermission !== 'blocked') {
							installPermissionDeniedHint = null;
						}
						return;
					}
					awaitingInstallPermissionReturn = false;
					const outcome = resolveInstallPermissionReturnOutcome(androidView.snapshot);
					if (outcome.status === 'still_blocked') {
						installPermissionDeniedHint = outcome.message;
					} else if (outcome.status === 'granted') {
						installPermissionDeniedHint = null;
						mobileApp.showToast(outcome.message);
					}
				});
			}
		};
		document.addEventListener('visibilitychange', handleReturnToForeground);
		window.addEventListener('focus', handleReturnToForeground);

		return () => {
			destroyed = true;
			if (pollTimer !== null) clearInterval(pollTimer);
			document.removeEventListener('visibilitychange', handleReturnToForeground);
			window.removeEventListener('focus', handleReturnToForeground);
			unlisten?.();
			browser.destroy();
			kernelBrowser.destroy();
			preferences.destroy();
			schedule.destroy();
			androidOwner.destroy();
		};
	});
</script>

{#snippet releaseNoteInlines(inlines: ReleaseNoteInline[])}
	{#each inlines as span, index (index)}
		{#if span.kind === 'strong'}
			<strong class="font-semibold text-m-text">{span.text}</strong>
		{:else if span.kind === 'code'}
			<code class="rounded bg-m-fill px-1 py-px font-mono text-[12.5px] text-m-text">{span.text}</code>
		{:else}
			{span.text}
		{/if}
	{/each}
{/snippet}

{#snippet releaseNoteBlock(block: ReleaseNoteBlock)}
	{#if block.kind === 'heading'}
		<p
			role="heading"
			aria-level={block.level + 2}
			class="{block.level <= 2
				? 'pt-1 text-[15px] leading-[21px] font-semibold text-m-text'
				: 'pt-0.5 text-[14px] leading-[20px] font-semibold text-m-text'}"
		>
			{@render releaseNoteInlines(block.inlines)}
		</p>
	{:else if block.kind === 'paragraph'}
		<p>{@render releaseNoteInlines(block.inlines)}</p>
	{:else if block.kind === 'list'}
		{#if block.ordered}
			<ol class="flex list-decimal flex-col gap-1 pl-5 marker:text-m-muted">
				{#each block.items as item, index (index)}
					<li class={item.depth ? 'ml-4' : ''}>{@render releaseNoteInlines(item.inlines)}</li>
				{/each}
			</ol>
		{:else}
			<ul class="flex flex-col gap-1">
				{#each block.items as item, index (index)}
					<li class="relative pl-4 {item.depth ? 'ml-4' : ''}">
						<span aria-hidden="true" class="absolute top-[9px] left-1 size-1 rounded-full bg-m-muted"></span>
						{@render releaseNoteInlines(item.inlines)}
					</li>
				{/each}
			</ul>
		{/if}
	{:else}
		<pre class="rounded-lg bg-m-fill px-3 py-2 font-mono text-[12.5px] leading-[18px] whitespace-pre-wrap text-m-text">{block.text}</pre>
	{/if}
{/snippet}

<div class="flex min-h-0 flex-1 flex-col overflow-hidden bg-m-bg">
	<MobileSubHeader title="检查更新" />

	<div class="flex min-h-0 flex-1 flex-col overflow-y-auto pb-[max(32px,env(safe-area-inset-bottom,0px))] [&::-webkit-scrollbar]:hidden [scrollbar-width:none]">
		<!-- Card 1: Clean sing-box Style Top Hero -->
		<Card variant="mobile" class="mx-4 mt-2 mb-0 px-5 py-6">
			<div bind:this={clientSummary} class="flex flex-col items-center text-center">
				<img
					src="/app-icon-bg.png"
					alt="ZNet Sink"
					class="size-14 rounded-full object-contain m-dark:ring-1 m-dark:ring-m-edge"
				/>
				<div class="mt-3 text-[22px] leading-[28px] font-semibold tracking-normal text-m-text">
					ZNet Sink
				</div>
				<div class="mt-1 font-num tnum text-[13px] leading-[18px] font-normal text-m-muted">
					{#if appVersionDisplay}
						<div>版本 {appVersionDisplay}</div>
					{:else if !isTauriRuntime}
						<div>版本 未获取</div>
					{/if}
				</div>

				<div
					role="status"
					class="mt-2.5 flex items-center justify-center gap-1.5 text-[14px] leading-[20px] {statusSummary.tone === 'error'
						? 'font-medium text-m-red-text'
						: statusSummary.tone === 'success'
							? 'font-medium text-m-green-text'
							: statusSummary.tone === 'accent'
								? 'font-medium text-m-blue-text'
								: 'font-normal text-m-muted'}"
				>
					{#if statusSummary.tone === 'success'}
						<CheckCircle2 size={16} strokeWidth={1.75} class="flex-none" aria-hidden="true" />
					{:else if statusSummary.tone === 'accent' && !androidActive}
						<Sparkles size={16} strokeWidth={1.75} class="flex-none" aria-hidden="true" />
					{/if}
					<span>{statusSummary.text}</span>
				</div>

				{#if androidActive && downloadProgress}
					<div class="mt-3.5 w-full">
						<div class="h-1.5 w-full overflow-hidden rounded-full bg-m-fill">
							<div
								class="h-full rounded-full bg-m-accent-solid transition-[width] duration-200"
								style="width: {downloadProgress.pct}%"
							></div>
						</div>
						<div class="mt-1.5 flex items-center justify-between font-num tnum text-[12px] leading-[16px] text-m-muted">
							<span>{downloadProgress.label}</span>
							<span>{downloadProgress.pct}%</span>
						</div>
					</div>
				{/if}
			</div>
		</Card>

		<!-- 操作 Section: Standalone 52px Single-Row 检查更新 Card + Conditional Primary Action -->
		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			操作
		</div>
		<Card variant="mobile" class="mx-4 mb-0">
			<button
				bind:this={checkButton}
				data-slot="surface-button"
				type="button"
				disabled={checking || confirmingDownload}
				class="flex min-h-[52px] w-full items-center gap-3 px-4 py-2.5 text-left text-[16px] leading-[22px] font-normal tracking-normal text-m-blue-text transition-colors duration-150 active:bg-m-bg/60 disabled:cursor-not-allowed disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
				onclick={(event) => void handleCheckUpdates(event.currentTarget)}
			>
				<svg
					xmlns="http://www.w3.org/2000/svg"
					viewBox="0 0 24 24"
					width="20"
					height="20"
					fill="none"
					stroke="currentColor"
					stroke-width="2"
					stroke-linecap="round"
					stroke-linejoin="round"
					data-icon="kubai-sync"
					class="size-[20px] flex-none {checking ? 'animate-spin' : ''}"
					aria-hidden="true"
				>
					<path d="M4.279 11.325A7.75 7.75 0 0 1 16.445 5.652" />
					<path d="M15.297 2.345L16.445 5.652L13.139 6.8" />
					<path d="M19.721 12.675A7.75 7.75 0 0 1 7.555 18.348" />
					<path d="M8.703 21.655L7.555 18.348L10.861 17.2" />
				</svg>
				<span>{checking ? '正在检查更新…' : '检查更新'}</span>
			</button>
		</Card>

		{#if hasConditionalPrimaryAction}
			<div class="mx-4 mt-2.5 flex flex-col gap-2">
				{#if androidSnapshot?.state === 'ready'}
					{#if androidSnapshot.installPermission === 'blocked'}
						<button
							data-slot="surface-button"
							type="button"
							disabled={!androidReady}
							class="inline-flex min-h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-accent-solid px-4 text-[16px] leading-[22px] font-semibold text-white transition-opacity duration-150 active:opacity-80 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleRequestInstallPermission()}
						>
							<span>前往系统设置允许安装</span>
						</button>
						{#if installPermissionDeniedHint}
							<p
								role="alert"
								class="rounded-xl bg-m-red-soft px-3.5 py-2.5 text-[12px] leading-[17px] font-medium text-m-red-text"
							>
								{installPermissionDeniedHint}
							</p>
						{/if}
					{:else}
						<button
							data-slot="surface-button"
							type="button"
							disabled={!androidReady || !androidSnapshot.operationId}
							class="inline-flex min-h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-accent-solid px-4 text-[16px] leading-[22px] font-semibold text-white transition-opacity duration-150 active:opacity-80 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleInstallApk()}
						>
							<Download size={18} strokeWidth={1.75} aria-hidden="true" />
							<span>立即安装</span>
						</button>
					{/if}
				{:else if androidSnapshot?.state === 'awaiting-user'}
					<button
						data-slot="surface-button"
						type="button"
						disabled={!androidReady || !androidSnapshot.confirmationAvailable}
						class="inline-flex min-h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-accent-solid px-4 text-[16px] leading-[22px] font-semibold text-white transition-opacity duration-150 active:opacity-80 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => void androidOwner.action('confirm')}
					>
						<span>打开系统安装确认</span>
					</button>
				{:else if androidSnapshot?.state === 'store-managed'}
					<button
						data-slot="surface-button"
						type="button"
						disabled={!androidReady}
						class="inline-flex min-h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-accent-solid px-4 text-[16px] leading-[22px] font-semibold text-white transition-opacity duration-150 active:opacity-80 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => void androidOwner.action('store')}
					>
						<span>前往应用商店更新</span>
					</button>
				{:else if androidActive}
					<button
						data-slot="surface-button"
						type="button"
						disabled={!androidReady}
						class="inline-flex min-h-[50px] w-full items-center justify-center rounded-[var(--m-r-cta)] bg-m-card px-4 text-[16px] leading-[22px] font-normal text-m-red-text shadow-(--m-card-shadow) transition-opacity duration-150 active:opacity-70 disabled:cursor-not-allowed disabled:bg-m-disabled-bg disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() => void androidOwner.action('cancel')}
					>
						取消下载
					</button>
				{:else if downloadOffer || comparison === 'available' && latestRelease}
					{#if downloadOffer}
						<button
							data-slot="surface-button"
							type="button"
							class="inline-flex min-h-[50px] w-full items-center justify-center gap-2 rounded-[var(--m-r-cta)] bg-m-accent-solid px-4 text-[16px] leading-[22px] font-semibold text-white transition-opacity duration-150 active:opacity-80 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							disabled={manualClientCheck || confirmingDownload}
							onclick={(event) => reviewDownload(event.currentTarget)}
						>
							<Download size={18} strokeWidth={1.75} aria-hidden="true" />
							<span>下载更新</span>
						</button>
					{:else if isTauriRuntime && latestRelease}
						<button
							data-slot="surface-button"
							type="button"
							class="inline-flex min-h-[48px] w-full items-center justify-center gap-1.5 rounded-[var(--m-r-cta)] bg-m-blue-soft px-4 text-[15px] leading-[20px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleOpenReleasePage(latestRelease.releaseUrl)}
						>
							<span>前往发布页</span>
							<ExternalLink size={16} strokeWidth={1.75} aria-hidden="true" />
						</button>
					{:else}
						<a
							href={latestRelease?.releaseUrl || RELEASES_URL}
							target="_blank"
							rel="noopener noreferrer"
							class="inline-flex min-h-[48px] w-full items-center justify-center gap-1.5 rounded-[var(--m-r-cta)] bg-m-blue-soft px-4 text-[15px] leading-[20px] font-medium text-m-blue-text transition-opacity duration-150 active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							<span>前往发布页</span>
							<ExternalLink size={16} strokeWidth={1.75} aria-hidden="true" />
						</a>
					{/if}
				{/if}
			</div>
		{/if}

		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			内核管理
		</div>
		<Card variant="mobile" class="m-divider-list mx-4 mb-0">
			{#if isAndroid}
				<div class="m-divider-row m-divider-inset-text flex items-center justify-between gap-3 px-4 py-3">
					<div class="min-w-0" aria-live="polite">
						<p class="text-[16px] text-m-text">Zero Core · {probing || !kernelProbe ? '检测中…' : kernelProbeLabel[kernelProbe.state]}</p>
						{#if kernelProbe?.version && !probing}
							<p class="mt-1 font-num text-[14px] break-all text-m-sub">v{kernelProbe.version}</p>
						{/if}
					</div>
					<button type="button" data-slot="surface-button" disabled={probing}
						class="min-h-11 shrink-0 text-[15px] text-m-blue-text disabled:text-m-disabled-fg"
						onclick={() => void probeKernel()}>重新检测</button>
				</div>
				<div class="m-divider-row m-divider-inset-text px-4 py-3">
					<p class="text-[14px] leading-5 text-m-sub">内核随 Android 客户端安装和更新，无法单独替换。安装新版后，回到这里核对版本。</p>
					{#if androidSnapshot?.packageName.endsWith('.debug')}
						<p class="mt-2 text-[14px] leading-5 text-m-sub">调试版仅查询发布信息。更新需使用同签名的调试安装包。</p>
					{/if}
					{#if !probing && kernelProbe && kernelProbe.state !== 'installed'}
						<p role="alert" class="mt-2 text-[14px] leading-5 text-m-red-text">
							{kernelProbe.state === 'load-failed'
								? '内置库加载失败。请重启应用，若仍失败，请用同签名、适配本机的完整安装包覆盖安装。'
								: '暂时无法读取内核版本。请重新检测，若仍失败，请重启应用后再试。'}
						</p>
					{/if}
					<button type="button" data-slot="surface-button" disabled={checking || confirmingDownload}
						class="mt-1 min-h-11 w-full text-left text-[15px] text-m-blue-text disabled:text-m-disabled-fg"
						onclick={checkBundledUpdate}>
						{androidActive ? '查看客户端更新进度' : '通过客户端检查内核更新'}
					</button>
				</div>
			{:else if isTauriRuntime && !platform}
				<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between px-4">
					<span class="text-m-sub">{platformFailed ? '无法确认平台状态' : '正在读取平台信息…'}</span>
					{#if platformFailed}
						<button type="button" data-slot="surface-button" class="min-h-11 text-m-blue-text" onclick={() => void readPlatform()}>重试</button>
					{/if}
				</div>
			{:else}
				<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4">
					<span class="flex-none text-m-text">当前版本</span>
					<span class="min-w-0 truncate font-num text-m-sub">{mobileApp.coreVersion}</span>
				</div>
			{/if}

			<!-- 第 2 行：最新版本 + 右侧拉取刷新按钮 -->
			<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-2 pr-1.5 pl-4">
				<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
					上游最新版本
				</span>
				<div class="flex min-w-0 items-center gap-0.5">
					<span
						class="min-w-0 truncate text-right font-num tnum text-[15px] leading-[20px] font-normal {kernelCatalogState.phase === 'error'
							? 'text-m-red-text'
							: 'text-m-sub'}"
					>
						{latestKernelVersionLabel}
					</span>
					<button
						data-slot="surface-button"
						type="button"
						disabled={kernelRefreshAnimating}
						aria-label="刷新最新内核版本"
						class="grid size-11 flex-none place-items-center rounded-full text-m-blue-text transition-opacity duration-150 active:bg-m-blue-soft/60 active:opacity-70 disabled:cursor-not-allowed disabled:text-m-disabled-fg focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						onclick={() => void handleCheckKernelUpdates()}
					>
						<svg
							xmlns="http://www.w3.org/2000/svg"
							viewBox="0 0 24 24"
							width="18"
							height="18"
							fill="none"
							aria-hidden="true"
							data-icon="nodes-intake"
							data-animating={kernelRefreshAnimating ? 'true' : 'false'}
							class="m-nodes-intake size-[18px] flex-none overflow-hidden {kernelRefreshAnimating ? 'is-checking' : ''}"
						>
							<defs>
								<clipPath id="m-nodes-intake-clip">
									<rect x="0" y="0" width="24" height="16.8" />
								</clipPath>
							</defs>
							<g clip-path="url(#m-nodes-intake-clip)">
								<circle
									data-part="node-left"
									class="m-nodes-intake-dot m-nodes-intake-dot-left"
									cx="6.1"
									cy="6.2"
									r="2.15"
									fill="#B9D2FF"
								/>
								<circle
									data-part="node-center"
									class="m-nodes-intake-dot m-nodes-intake-dot-center"
									cx="12"
									cy="4.7"
									r="2.15"
									fill="#7EAEFF"
								/>
								<circle
									data-part="node-right"
									class="m-nodes-intake-dot m-nodes-intake-dot-right"
									cx="17.9"
									cy="6.2"
									r="2.15"
									fill="#B9D2FF"
								/>
								<g data-part="arrow" class="m-nodes-intake-arrow">
									<path d="M12 8.4v5.3" stroke="#0A66FF" stroke-width="2.1" stroke-linecap="round" />
									<path
										d="M9.15 11.15 12 14.05 14.85 11.15"
										stroke="#0A66FF"
										stroke-width="2.1"
										stroke-linecap="round"
										stroke-linejoin="round"
									/>
								</g>
							</g>
							<g data-part="tray" class="m-nodes-intake-tray">
								<path
									d="M4.1 16.3c0 2.3 1.5 3.7 3.6 3.7h8.6c2.1 0 3.6-1.4 3.6-3.7"
									stroke="#0A66FF"
									stroke-width="2.1"
									stroke-linecap="round"
								/>
								<path
									d="M5.4 16.6h13.2v2.2c0 1.2-.8 1.9-2 1.9H7.4c-1.2 0-2-.7-2-1.9v-2.2Z"
									fill="#D7E6FF"
								/>
							</g>
						</svg>
					</button>
				</div>
			</div>

			<!-- 第 3 行：发布记录（无框透明内联 Select） -->
			<div
				bind:this={kernelVersionRow}
				class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4"
			>
				<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
					发布记录
				</span>
				<Select.Root
					type="single"
					bind:value={selectedKernelTag}
					onOpenChange={(open) => {
						if (open && !kernelCatalog && !kernelChecking && isTauriRuntime) {
							void kernelBrowser.check();
						}
					}}
				>
					<Select.Trigger aria-label="发布记录" class={SELECT_TRIGGER_CLASS}>
						<span class="truncate font-num tnum {selectedKernelRelease ? '' : 'text-m-sub'}">
							{selectedKernelTriggerLabel}
						</span>
					</Select.Trigger>
					<Select.Content
						variant="mobile"
						customAnchor={kernelVersionRow}
						side="top"
						align="start"
						collisionPadding={16}
						class="w-(--bits-floating-anchor-width)"
						viewportClass="min-w-0 max-h-none"
					>
						{#if kernelReleases.length > 0}
							{#each kernelReleases as release, index (release.tagName)}
								<Select.Item
									value={release.tagName}
									label={formatKernelOptionLabel(release, index)}
									variant="mobile"
									class={SELECT_ITEM_CLASS}
								/>
							{/each}
						{:else}
							<Select.Item
								value="__empty"
								disabled
								label={kernelChecking
									? '正在获取内核版本…'
									: kernelCatalogState.phase === 'error'
										? '获取失败，请点上方刷新重试'
										: '暂无可选内核版本'}
								variant="mobile"
								class="text-[13px] leading-[18px] text-m-muted"
							/>
						{/if}
					</Select.Content>
				</Select.Root>
			</div>
		</Card>
		{#if kernelFootnote || selectedKernelReleaseUrl}
			<div class="flex shrink-0 items-center justify-between gap-3 px-8 pt-1.5">
				<p
					role={kernelFootnote?.isError ? 'alert' : undefined}
					class="min-w-0 flex-1 text-[13px] leading-[18px] font-normal {kernelFootnote?.isError
						? 'text-m-red-text'
						: 'text-m-muted'}"
				>
					{kernelFootnote?.text ?? '发布记录仅供查阅，选择后不会更换内核'}
				</p>
				{#if selectedKernelReleaseUrl}
					{#if isTauriRuntime}
						<button
							data-slot="surface-button"
							type="button"
							class="inline-flex min-h-[32px] flex-none items-center gap-1 rounded-[8px] px-1 text-[13px] leading-[18px] font-normal text-m-blue-text transition-opacity duration-150 active:opacity-65 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleOpenReleasePage(selectedKernelReleaseUrl, CORE_RELEASES_URL)}
						>
							<span>发布页</span>
							<ExternalLink size={14} strokeWidth={1.75} aria-hidden="true" />
						</button>
					{:else}
						<a
							href={safeReleaseUrl(selectedKernelReleaseUrl, CORE_RELEASES_URL)}
							target="_blank"
							rel="noopener noreferrer"
							class="inline-flex min-h-[32px] flex-none items-center gap-1 rounded-[8px] px-1 text-[13px] leading-[18px] font-normal text-m-blue-text transition-opacity duration-150 active:opacity-65 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							<span>发布页</span>
							<ExternalLink size={14} strokeWidth={1.75} aria-hidden="true" />
						</a>
					{/if}
				{/if}
			</div>
		{/if}

		<!-- Card 3: Clean 更新偏好 (2 simple rows) -->
		<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
			更新偏好
		</div>
		<Card variant="mobile" class="m-divider-list mx-4 mb-0">
			<div class="m-divider-row m-divider-inset-text flex min-h-[52px] items-center justify-between gap-3 px-4">
				<span class="flex-none text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
					更新渠道
				</span>
				<Select.Root
					type="single"
					value={activeChannel}
					disabled={preferenceBusy}
					onValueChange={(next) => {
						if (next) handleChannelChange(next);
					}}
				>
					<Select.Trigger aria-label="更新渠道" class={SELECT_TRIGGER_CLASS}>
						<span class="truncate">
							{preferenceBusy ? '同步中…' : activeChannelLabel}
						</span>
					</Select.Trigger>
					<Select.Content variant="mobile" align="end">
						{#each CHANNELS as item (item.value)}
							<Select.Item variant="mobile" value={item.value} label={item.label} />
						{/each}
					</Select.Content>
				</Select.Root>
			</div>

			<div class="m-divider-row m-divider-inset-text flex min-h-[56px] items-center justify-between gap-3 px-4 py-2.5">
				<div class="min-w-0 flex-1">
					<div class="text-[16px] leading-[22px] font-normal tracking-normal text-m-text">
						自动检查更新
					</div>
					<div class="mt-0.5 truncate text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
						打开应用时自动检查新版本
					</div>
				</div>
				<Switch
					size="ios"
					aria-label="自动检查更新"
					disabled={preferenceBusy}
					checked={autoCheckEnabled}
					onCheckedChange={handleAutoCheckChange}
				/>
			</div>
		</Card>

		{#if isTauriRuntime && (preferenceState.phase === 'error' || preferenceState.phase === 'unknown')}
			{#if canConfirmPreferenceReceipt}
				<div class="mx-4 mt-2.5 flex items-center justify-between gap-2 rounded-xl bg-m-blue-soft px-3.5 py-2">
					<span class="min-w-0 flex-1 text-[13px] leading-[18px] font-normal text-m-blue-text">
						更新设置已写入，请确认生效
					</span>
					<div class="flex flex-none items-center gap-1">
						<button
							data-slot="surface-button"
							type="button"
							class="inline-flex min-h-[44px] min-w-[44px] items-center justify-center rounded-[8px] px-2.5 text-[13px] font-medium text-m-blue-text active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void handleConfirmPreferenceReceipt()}
						>
							确认
						</button>
						<button
							data-slot="surface-button"
							type="button"
							class="inline-flex min-h-[44px] min-w-[44px] items-center justify-center rounded-[8px] px-2.5 text-[13px] font-normal text-m-sub active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
							onclick={() => void preferences.checkOperation()}
						>
							核对
						</button>
					</div>
				</div>
			{:else}
				<div class="mx-4 mt-2.5 flex items-center justify-between gap-3 rounded-xl bg-m-red-soft px-3.5 py-2">
					<span class="text-[13px] leading-[18px] font-normal text-m-red-text">
						{preferenceState.phase === 'unknown' ? '更新设置状态未确认' : '更新设置读取失败'}
					</span>
					<button
						data-slot="surface-button"
						type="button"
						class="inline-flex min-h-[44px] min-w-[44px] flex-none items-center justify-center rounded-[8px] px-2.5 text-[13px] font-medium text-m-red-text active:opacity-70 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						onclick={() =>
							void (preferenceState.phase === 'unknown'
								? preferences.checkOperation()
								: preferences.read())}
					>
						刷新
					</button>
				</div>
			{/if}
		{/if}

		<!-- Card 3: Release notes (ONLY shown when a release is found) -->
		{#if latestRelease}
			<div class="shrink-0 px-8 pt-6 pb-2 text-[13px] leading-[18px] font-normal tracking-normal text-m-muted">
				版本说明
			</div>
			<Card variant="mobile" class="m-divider-list mx-4 mb-0 scroll-mt-4" bind:ref={releaseNotesCard}>
				<div class="m-divider-row m-divider-inset-text flex flex-col px-4 py-3">
					<div class="flex items-center justify-between gap-2">
						<span class="font-num tnum text-[15px] leading-[20px] font-semibold text-m-text">
							{latestVersionLabel}
						</span>
						{#if publishedDateLabel}
							<span class="font-num tnum text-[12px] leading-[16px] font-normal text-m-muted">
								{publishedDateLabel}
							</span>
						{/if}
					</div>
					{#if releaseNotes.blocks.length}
						<div
							id="client-release-notes"
							data-release-notes={releaseNotesExpanded ? 'expanded' : 'preview'}
							class="mt-2 flex flex-col gap-2 text-[14px] leading-[21px] font-normal text-m-body [overflow-wrap:anywhere]"
						>
							{#each releaseNotesBlocks as block, index (index)}
								{@render releaseNoteBlock(block)}
							{/each}
						</div>
						{#if releaseNotes.hasMore}
							<Button
								variant="link"
								class="-mx-2 mt-1 h-auto min-h-11 gap-1 self-start rounded-lg px-2 text-[14px] leading-[20px] text-m-blue-text transition-colors duration-150 hover:no-underline active:bg-m-bg/60 focus-visible:border-transparent focus-visible:ring-0 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
								aria-expanded={releaseNotesExpanded}
								aria-controls="client-release-notes"
								onclick={toggleReleaseNotes}
							>
								{releaseNotesExpanded ? '收起' : '展开全部说明'}
								<ChevronDown
									size={16}
									strokeWidth={1.75}
									aria-hidden="true"
									class="flex-none transition-transform duration-150 motion-reduce:transition-none {releaseNotesExpanded ? 'rotate-180' : ''}"
								/>
							</Button>
						{/if}
						{#if latestRelease.notesTruncated && (releaseNotesExpanded || !releaseNotes.hasMore)}
							<p class="mt-2 text-[12px] leading-[18px] font-normal text-m-muted">
								说明过长，此处只显示前一部分，完整内容请查看更新日志。
							</p>
						{/if}
					{:else}
						<p class="mt-1 text-[13px] leading-[18px] font-normal text-m-muted">此版本未提供说明</p>
					{/if}
				</div>

				{#if isTauriRuntime}
					<button
						data-slot="surface-button"
						type="button"
						class="m-divider-row m-divider-inset-text flex min-h-[48px] w-full items-center justify-between gap-2 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
						onclick={() => void handleOpenReleasePage(latestRelease.releaseUrl || RELEASES_URL)}
					>
						<span class="text-[15px] leading-[20px] font-normal text-m-blue-text">查看更新日志</span>
						<ExternalLink size={16} strokeWidth={1.75} class="flex-none text-m-blue-text" aria-hidden="true" />
					</button>
				{:else}
					<a
						href={latestRelease.releaseUrl || RELEASES_URL}
						target="_blank"
						rel="noopener noreferrer"
						class="m-divider-row m-divider-inset-text flex min-h-[48px] w-full items-center justify-between gap-2 px-4 py-2.5 text-left transition-colors duration-150 active:bg-m-bg/60 focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-m-blue"
					>
						<span class="text-[15px] leading-[20px] font-normal text-m-blue-text">查看更新日志</span>
						<ExternalLink size={16} strokeWidth={1.75} class="flex-none text-m-blue-text" aria-hidden="true" />
					</a>
				{/if}
			</Card>
		{/if}
	</div>
</div>

<AndroidUpdateDialog
	offer={reviewOpen ? downloadReview : null}
	cancel={() => { downloadReview = null; }}
	confirm={() => void confirmDownload()}
	restoreFocus={() => {
		const trigger = reviewTrigger;
		if (trigger?.isConnected && !trigger.disabled) trigger.focus();
		else checkButton?.focus();
	}}
/>
