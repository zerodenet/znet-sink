<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { guiState } from '$lib/services/gui-state.svelte';
	import { createMobileHistorySync } from '$lib/features/mobile-v2/history-sync';
	import { clearPendingImportDrafts } from '$lib/features/mobile-v2/import-draft';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import {
		mobileApp,
		resolveMobileLivePollingScope,
		resolveMobileToastIconTone,
		type MobileToastIconTone,
	} from '$lib/features/mobile-v2/state.svelte';
	import { mobileOnboarding } from '$lib/features/mobile-v2/onboarding.svelte';
	import { mobileTheme } from '$lib/features/mobile-v2/theme.svelte';
	import { mobilePlatform } from '$lib/features/mobile/platform.svelte';
	import { markWebLaunchStage } from '$lib/features/mobile-v2/launch-trace';
	import FloatingBottomNav from './shared/FloatingBottomNav.svelte';
	import LazyMobileView from './shared/LazyMobileView.svelte';
	import type {
		OnboardingImportTab,
		OnboardingTabId,
	} from './onboarding/OnboardingView.svelte';
	import type { ProxyMode } from '$lib/types/gui-api';

	// First-screen static imports ONLY (layout + Home + Nodes).
	import HomeView from './home/HomeView.svelte';
	import NodesView from './nodes/NodesView.svelte';

	// Dynamic loaders for non-first-screen tabs, subpages, sheets, and onboarding (S2).
	const loadOnboardingView = () => import('./onboarding/OnboardingView.svelte');
	let onboardingPromise: Promise<typeof import('./onboarding/OnboardingView.svelte')> | null = null;
	function getOnboardingView() {
		return (onboardingPromise ??= loadOnboardingView());
	}
	let animSettingsPromise: Promise<typeof import('./settings/ConnectionAnimationSettingsView.svelte')> | null = null;
	function getConnectionAnimationSettingsView() {
		return (animSettingsPromise ??= loadConnectionAnimationSettingsView());
	}

	// Module 1: Home subpages & sheets
	const loadTunDetailView = () => import('./home/TunDetailView.svelte');
	const loadTrafficStatsView = () => import('./home/TrafficStatsView.svelte');
	const loadTrafficDetailView = () => import('./home/TrafficDetailView.svelte');
	const loadTrafficRequestsView = () => import('./home/TrafficRequestsView.svelte');
	const loadProfileSwitchSheet = () => import('./home/ProfileSwitchSheet.svelte');
	const loadErrorSheet = () => import('./home/ErrorSheet.svelte');

	// Module 2: Nodes subpages & sheets
	const loadGroupDetailView = () => import('./nodes/GroupDetailView.svelte');
	const loadNodeSearchView = () => import('./nodes/NodeSearchView.svelte');
	const loadNodeDisplaySheet = () => import('./nodes/NodeDisplaySheet.svelte');

	// Module 3: Rules & Connections
	const loadRulesView = () => import('./rules/RulesView.svelte');
	const loadRuleDetailView = () => import('./rules/RuleDetailView.svelte');
	const loadConnectionsView = () => import('./connections/ConnectionsView.svelte');
	const loadConnectionAppRequestsView = () => import('./connections/ConnectionAppRequestsView.svelte');
	const loadConnectionRuleRequestsView = () => import('./connections/ConnectionRuleRequestsView.svelte');
	const loadConnectionDetailView = () => import('./connections/ConnectionDetailView.svelte');
	const loadConnectionFilterSheet = () => import('./connections/ConnectionFilterSheet.svelte');

	// Module 4: Profiles & Import
	const loadProfileDetailView = () => import('./profiles/ProfileDetailView.svelte');
	const loadImportHubView = () => import('./profiles/ImportHubView.svelte');
	const loadImportLinkView = () => import('./profiles/ImportLinkView.svelte');
	const loadImportQrView = () => import('./profiles/ImportQrView.svelte');
	const loadImportFileView = () => import('./profiles/ImportFileView.svelte');
	const loadImportClipboardView = () => import('./profiles/ImportClipboardView.svelte');
	const loadProfileAddSheet = () => import('./profiles/ProfileAddSheet.svelte');
	const loadProfileMoreSheet = () => import('./profiles/ProfileMoreSheet.svelte');
	const loadProfileDeleteSheet = () => import('./profiles/ProfileDeleteSheet.svelte');

	// Module 5: Settings & System
	const loadSettingsView = () => import('./settings/SettingsView.svelte');
	const loadMixedPortView = () => import('./settings/MixedPortView.svelte');
	const loadUrlTestView = () => import('./settings/UrlTestView.svelte');
	const loadDnsView = () => import('./settings/DnsView.svelte');
	const loadAppBypassView = () => import('./settings/AppBypassView.svelte');
	const loadAdvancedSettingsView = () => import('./settings/AdvancedSettingsView.svelte');
	const loadLeakCheckView = () => import('./settings/LeakCheckView.svelte');
	const loadStaticExitProxyView = () => import('./settings/StaticExitProxyView.svelte');
	const loadBatteryView = () => import('./settings/BatteryView.svelte');
	const loadThemeSettingsView = () => import('./settings/ThemeSettingsView.svelte');
	const loadConnectionAnimationSettingsView = () =>
		import('./settings/ConnectionAnimationSettingsView.svelte');
	const loadClientUpdateView = () => import('./settings/ClientUpdateView.svelte');
	const loadAboutView = () => import('./settings/AboutView.svelte');
	const loadLogsView = () => import('./settings/LogsView.svelte');

	let { hasLaunchPanel = false }: { hasLaunchPanel?: boolean } = $props();
	// Standalone shells have no entry panel to present bootstrap failures.
	$effect(() => {
		const message = mobileApp.bootstrapError;
		if (!hasLaunchPanel && message) {
			untrack(() => mobileApp.showToast(message, { tone: 'error' }));
		}
	});

	let shellEl = $state<HTMLDivElement | null>(null);
	let pageVisible = $state(typeof document === 'undefined' ? true : document.visibilityState !== 'hidden');

	onMount(() => {
		markWebLaunchStage('shell_mount');
		const stopTheme = mobileTheme.init();
		const stopApp = mobileApp.start();
		mobileOnboarding.init();
		const onVisibilityChange = () => {
			const visible = document.visibilityState !== 'hidden';
			pageVisible = visible;
			if (visible && mobileApp.isLiveBackend) {
				void mobileApp.refreshAuthoritativeVpnStatus();
			}
		};
		document.addEventListener('visibilitychange', onVisibilityChange);
		const adjustViewport = () => {
			const vp = window.visualViewport;
			if (vp && shellEl) {
				shellEl.style.height = `${vp.height}px`;
			}
		};

		const historySync = createMobileHistorySync(mobileNav, {
			getState: () => window.history.state,
			pushState: (state) => window.history.pushState(state, ''),
			replaceState: (state) => window.history.replaceState(state, ''),
			back: () => window.history.back(),
			go: (delta) => window.history.go(delta),
		});

		// Tag the initial history entry with a full restorable snapshot.
		historySync.init();

		const hasOpenDialogOverlay = () =>
			typeof document !== 'undefined' &&
			Boolean(
				document.querySelector(
					'[data-slot="dialog-content"][data-state="open"], [role="dialog"][data-state="open"]',
				),
			);

		// An open select menu owns the first back/Escape: close it, never pop the page underneath.
		const hasOpenSelectMenu = () =>
			typeof document !== 'undefined' &&
			Boolean(document.querySelector('[data-slot="select-content"][data-state="open"]'));

		const onAndroidBack = (event: Event) => {
			// Both listeners target window; the shell can run before the nested import error.
			if (mobileNav.sheet?.kind === 'profile-add' && document.querySelector('[data-profile-add-error]')) {
				event.preventDefault();
				return;
			}
			if (hasOpenSelectMenu()) {
				document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }));
				event.preventDefault();
				return;
			}
			if (mobileOnboarding.visible) {
				handleOnboardingComplete();
				event.preventDefault();
				return;
			}
			if (mobileNav.sheet !== null) {
				if (mobileNav.sheet.kind !== 'profile-add' || !mobileApp.importBusy) mobileNav.closeSheet();
				event.preventDefault();
				return;
			}
			if (hasOpenDialogOverlay()) {
				event.preventDefault();
				return;
			}
			if (mobileNav.runBackGuard()) {
				event.preventDefault();
				return;
			}
			if (mobileNav.back()) {
				event.preventDefault();
				return;
			}
			if (mobileNav.activeTab !== 'home') {
				mobileNav.selectTab('home');
				event.preventDefault();
			}
		};

		const onPopState = (event: PopStateEvent) => {
			historySync.handlePopState(event.state ?? window.history.state);
		};

		const onEscape = (event: KeyboardEvent) => {
			if (event.key !== 'Escape' || event.defaultPrevented) return;
			if (hasOpenSelectMenu()) return;
			if (mobileOnboarding.visible) {
				handleOnboardingComplete();
				event.preventDefault();
				return;
			}
			// Let bits-ui Sheet own Escape when closing a sheet so we never double-pop the subpage underneath.
			if (mobileNav.wasSheetClosedRecently()) return;
			if (mobileNav.sheet !== null) {
				if (mobileNav.sheet.kind !== 'profile-add' || !mobileApp.importBusy) mobileNav.closeSheet();
				event.preventDefault();
				return;
			}
			// Let inner confirmation dialogs (e.g. MobileSettingsDraftGuard) own Escape first.
			if (hasOpenDialogOverlay()) return;
			if (mobileNav.runBackGuard()) {
				event.preventDefault();
				return;
			}
			if (mobileNav.back()) {
				event.preventDefault();
			}
		};

		mobileNav.onPushHistory = (meta) => {
			historySync.handlePush(meta);
		};

		mobileNav.onReplaceHistory = (meta) => {
			historySync.handleReplace(meta);
		};

		mobileNav.onPopHistory = (count = 1, nextMeta) => {
			historySync.handlePop(count, nextMeta);
		};

		adjustViewport();
		window.visualViewport?.addEventListener('resize', adjustViewport);
		window.addEventListener('resize', adjustViewport);
		window.addEventListener('mobile:back', onAndroidBack);
		window.addEventListener('popstate', onPopState);
		document.addEventListener('keydown', onEscape);

		return () => {
			historySync.dispose();
			clearPendingImportDrafts();
			stopTheme();
			stopApp();
			mobileNav.onPushHistory = null;
			mobileNav.onReplaceHistory = null;
			mobileNav.onPopHistory = null;
			window.visualViewport?.removeEventListener('resize', adjustViewport);
			window.removeEventListener('resize', adjustViewport);
			window.removeEventListener('mobile:back', onAndroidBack);
			window.removeEventListener('popstate', onPopState);
			document.removeEventListener('keydown', onEscape);
			document.removeEventListener('visibilitychange', onVisibilityChange);
		};
	});

	const activeRoute = $derived(mobileNav.currentRoute);
	const pickingStaticExitRule = $derived(
		activeRoute?.page === 'rules' && activeRoute.params?.picker === 'static-exit' &&
		mobileNav.currentStack.at(-2)?.page === 'static-exit-proxy',
	);
	const showBottomNav = $derived(mobileNav.isAtRoot);

	// Sync Android system navigation bar color with docked bottom tab bar vs subpage ground.
	$effect(() => {
		const docked = showBottomNav;
		void mobileTheme.resolved;
		untrack(() => {
			mobileTheme.syncSystemBars(docked);
		});
	});

	// Blocking 6: Clear any stale toast whenever a bottom sheet opens so it never collides with sheets/headers.
	// Never clear an active in-progress or just-completed Kubai progress toast.
	$effect(() => {
		if (mobileNav.sheet !== null) {
			untrack(() => mobileApp.clearToast({ preserveProgress: true }));
		}
	});

	// P0-2: Refresh real-mode state whenever connection transitions to connected,
	// and clear stale live telemetry when transitioning back to disconnected.
	let prevConnectionState: string | null = null;
	$effect(() => {
		const nextState = mobileApp.connectionState;
		if (mobileApp.isLiveBackend && nextState === 'connected' && prevConnectionState !== 'connected') {
			untrack(() => {
				void mobileApp.refreshAll();
			});
		} else if (mobileApp.isLiveBackend && prevConnectionState === 'connected' && nextState !== 'connected') {
			untrack(() => {
				mobileApp.resetLiveSessionTelemetry();
			});
		}
		prevConnectionState = nextState;
	});

	// Poll live traffic, active connections, and node policy state while connected in the foreground.
	// Automatically pauses when backgrounded (visibilitychange -> hidden), disconnected, or unmounted.
	$effect(() => {
		const scope = resolveMobileLivePollingScope({
			isLiveBackend: mobileApp.isLiveBackend,
			isConnected: mobileApp.connectionState === 'connected',
			pageVisible,
			activeTab: mobileNav.activeTab,
			activeRoutePage: activeRoute?.page ?? null,
		});
		if (!scope.traffic && !scope.connections && !scope.nodes) return;

		const pollTick = (includeNodes: boolean) => {
			if (scope.traffic) void mobileApp.refreshLiveTraffic();
			if (scope.connections) void mobileApp.refreshLiveConnections();
			if (scope.nodes && includeNodes) void mobileApp.refreshLiveNodes();
		};

		untrack(() => {
			pollTick(true);
		});

		let tickCount = 0;
		const pollIntervalMs = scope.connections ? 1000 : 1500;
		const nodeEveryTicks = scope.connections ? 6 : 4;
		const timer = window.setInterval(() => {
			tickCount += 1;
			pollTick(tickCount % nodeEveryTicks === 0);
		}, pollIntervalMs);
		return () => {
			window.clearInterval(timer);
		};
	});

	// Low-frequency authoritative VPN status check while connected & visible, across
	// every tab/subpage, so external system revocation (onRevoke) exits `connected`
	// and stops the session timer promptly.
	$effect(() => {
		if (!mobileApp.isLiveBackend || mobileApp.connectionState !== 'connected' || !pageVisible) {
			return;
		}
		const timer = window.setInterval(() => {
			void mobileApp.refreshAuthoritativeVpnStatus();
		}, 6000);
		return () => {
			window.clearInterval(timer);
		};
	});

	// P0-2: Keep nodes & groups synced whenever guiState updates policyGroups or configNodes.
	$effect(() => {
		if (!mobileApp.isLiveBackend) return;
		void guiState.policyGroups;
		void guiState.configPolicyGroups;
		void guiState.configNodes;
		untrack(() => {
			mobileApp.syncNodesFromGuiState();
		});
	});

	// P0-2 & S2: Lazily hydrate non-first-screen domains when entering their pages/sheets.
	$effect(() => {
		if (!mobileApp.isLiveBackend) return;
		const page = activeRoute?.page ?? null;
		const tab = mobileNav.activeTab;
		const sheetKind = mobileNav.sheet?.kind ?? null;
		untrack(() => {
			if (page === 'logs') {
				void mobileApp.syncLogsFromGuiState();
			} else if (page === 'rules' || page === 'rule-detail') {
				void mobileApp.ensureRulesLoaded();
			} else if (page === 'dns') {
				void mobileApp.ensureDnsLoaded();
				void mobileApp.ensureSettingsLoaded();
			} else if (
				tab === 'settings' ||
				page === 'tun-detail' ||
				page === 'mixed-port' ||
				page === 'url-test' ||
				page === 'app-bypass' ||
				page === 'settings-advanced' ||
				page === 'battery' ||
				page === 'client-update' ||
				page === 'about'
			) {
				void mobileApp.ensureSettingsLoaded();
			}
			if (sheetKind === 'profile-switch' || page === 'profile-detail') {
				void mobileApp.ensureSubscriptionsLoaded();
			}
		});
	});

	const MOBILE_TOAST_TILE_CLASSES: Record<MobileToastIconTone, string> = {
		success: 'bg-[#E7F8EE] text-[#1F9D4D] m-dark:bg-[#143020] m-dark:text-[#4AE07A]',
		info: 'bg-[#E8F1FF] text-[#007AFF] m-dark:bg-[#0F2440] m-dark:text-[#3D9BFF]',
		off: 'bg-[#EDF0F5] text-[#647082] m-dark:bg-[#2B2D35] m-dark:text-[#AEB6C4]',
		disconnect: 'bg-m-toast-disconnect-bg text-m-toast-disconnect-fg',
		error: 'bg-[#FFECEA] text-[#D70015] m-dark:bg-[#3A1715] m-dark:text-[#FF5A50]',
		progress: 'bg-transparent text-m-blue',
	};

	const KUBAI_RING_RADIUS = 9.5;
	const KUBAI_RING_CIRCUMFERENCE = 2 * Math.PI * KUBAI_RING_RADIUS;

	function mobileToastOut(_node: Element) {
		const reducedMotion =
			typeof window !== 'undefined' &&
			typeof window.matchMedia === 'function' &&
			window.matchMedia('(prefers-reduced-motion: reduce)').matches;
		return {
			duration: reducedMotion ? 0 : 160,
			css: (t: number) => {
				const eased = t * t;
				const y = (1 - eased) * -8;
				const scale = 0.97 + 0.03 * eased;
				return `opacity: ${eased}; transform: translateY(${y.toFixed(2)}px) scale(${scale.toFixed(4)});`;
			},
		};
	}

	function handleOnboardingComplete() {
		mobileApp.clearOnboardingPreviewMode();
		mobileOnboarding.complete();
	}

	function handleOnboardingStartImport(tab: OnboardingImportTab) {
		mobileNav.openProfileAddSheet(tab ?? 'remote');
		mobileOnboarding.pauseForImport(mobileApp.profiles.length);
	}

	function handleOnboardingStepTabChange(tab: OnboardingTabId) {
		if (mobileNav.activeTab !== tab || mobileNav.currentRoute !== null) {
			mobileNav.selectTab(tab);
		}
	}

	function handleOnboardingSelectMode(mode: ProxyMode) {
		if (mobileApp.profiles.length > 0) {
			void mobileApp.setProxyMode(mode);
		} else {
			mobileApp.setOnboardingPreviewMode(mode);
		}
	}

	function handleOnboardingTriggerProbe() {
		if (mobileApp.profiles.length === 0 || mobileApp.isProbeBusy) return;
		mobileApp.startNodeProbe();
	}

	function handleOnboardingToggleSystemProxy() {
		if (mobileApp.profiles.length === 0) return;
		void mobileApp.setSystemProxyEnabled(!mobileApp.systemProxyEnabled);
	}

	function handleOnboardingTogglePower() {
		if (mobileApp.profiles.length === 0) return;
		void mobileApp.togglePower();
	}

	// The add sheet can hand off to the clipboard page without ending the import flow.
	// Only resume once the import UI is gone, so the tour cannot reset the clipboard route.
	$effect(() => {
		if (!mobileOnboarding.pausedForImport) return;
		if (mobileNav.sheet !== null || mobileNav.currentRoute?.page === 'import-clipboard') return;
		const profileCount = mobileApp.profiles.length;
		untrack(() => {
			const res = mobileOnboarding.resumeAfterImportSheetClosed(profileCount);
			if (res.advancedToInteractiveStep2) {
				mobileApp.clearOnboardingPreviewMode();
				mobileNav.selectTab('home');
			}
		});
	});
</script>

<div
	bind:this={shellEl}
	hidden={hasLaunchPanel && mobileApp.bootstrapError !== null}
	data-platform={mobilePlatform.runtimePlatform}
	data-responsive-preview={mobilePlatform.responsivePreview}
	class="relative flex h-full w-full min-w-0 flex-col overflow-hidden bg-m-bg text-m-text select-none"
>
	<!-- Kubai top-centered status toast (floats above page content and sheets, no buttons, one at a time) -->
	{#if mobileApp.toast}
		{@const activeToast = mobileApp.toast}
		{@const isProgress = activeToast.tone === 'progress'}
		{@const isJustCompleted = Boolean(activeToast.justCompleted)}
		{@const iconTone = resolveMobileToastIconTone(activeToast)}
		{@const hasDeterminateProgress =
			isProgress &&
			typeof activeToast.progressPercent === 'number' &&
			Number.isFinite(activeToast.progressPercent)}
		{@const ringPercent = hasDeterminateProgress
			? Math.max(8, Math.min(100, activeToast.progressPercent ?? 0))
			: 0}
		{@const ringDashOffset = KUBAI_RING_CIRCUMFERENCE * (1 - ringPercent / 100)}
		<div
			role="status"
			aria-live="polite"
			aria-atomic="true"
			data-slot="mobile-status-toast"
			data-toast-tone={activeToast.tone}
			data-toast-state={isProgress ? 'progress' : isJustCompleted ? 'completed' : activeToast.tone}
			out:mobileToastOut
			class="pointer-events-none {mobilePlatform.responsivePreview
				? 'absolute'
				: 'fixed'} inset-x-4 top-[calc(env(safe-area-inset-top,0px)+10px)] z-[1300] flex justify-center"
		>
			{#key activeToast.id}
				<div
					data-kubai-toast-pill=""
					class="animate-m-toast-in relative inline-flex min-h-[42px] max-w-full items-center gap-2.5 overflow-hidden {isProgress || isJustCompleted
						? 'min-w-[216px] justify-start rounded-full'
						: 'min-w-[164px] rounded-[16px]'} border border-[rgba(214,219,227,0.95)] bg-linear-to-b from-[#FFFFFF] to-[#F7F9FC] py-[8px] pr-4 pl-2.5 text-[#1C2430] shadow-[0_16px_36px_rgba(17,24,39,0.08),0_3px_10px_rgba(17,24,39,0.05)] m-dark:border-[rgba(255,255,255,0.12)] m-dark:from-[#25252A] m-dark:to-[#1D1D22] m-dark:text-m-text m-dark:shadow-[0_16px_36px_rgba(0,0,0,0.48),0_3px_10px_rgba(0,0,0,0.32)]"
				>
					{#if isJustCompleted}
						<span
							aria-hidden="true"
							class="m-kubai-sheen pointer-events-none absolute inset-y-0 left-0 w-1/2 bg-gradient-to-r from-transparent via-[rgba(52,199,89,0.20)] to-transparent m-dark:via-[rgba(74,224,122,0.12)]"
						></span>
					{/if}

					{#if isProgress}
						<span
							data-kubai-progress-ring=""
							class="relative grid size-6 flex-none place-items-center text-m-blue"
							aria-hidden="true"
						>
							{#if hasDeterminateProgress}
								<svg width="24" height="24" viewBox="0 0 24 24" fill="none" class="block size-6">
									<circle
										cx="12"
										cy="12"
										r={KUBAI_RING_RADIUS}
										stroke="currentColor"
										stroke-width="2.2"
										class="opacity-20"
									/>
									<circle
										cx="12"
										cy="12"
										r={KUBAI_RING_RADIUS}
										stroke="currentColor"
										stroke-width="2.2"
										stroke-linecap="round"
										stroke-dasharray={KUBAI_RING_CIRCUMFERENCE.toFixed(2)}
										stroke-dashoffset={ringDashOffset.toFixed(2)}
										transform="rotate(-90 12 12)"
										class="m-kubai-ring-arc"
									/>
								</svg>
							{:else}
								<svg width="24" height="24" viewBox="0 0 24 24" fill="none" class="m-progress-spin block size-6">
									<circle
										cx="12"
										cy="12"
										r={KUBAI_RING_RADIUS}
										stroke="currentColor"
										stroke-width="2.2"
										class="opacity-20"
									/>
									<circle
										cx="12"
										cy="12"
										r={KUBAI_RING_RADIUS}
										stroke="currentColor"
										stroke-width="2.2"
										stroke-linecap="round"
										stroke-dasharray="17 44"
										transform="rotate(-90 12 12)"
										class="m-kubai-ring-arc"
									/>
								</svg>
							{/if}
						</span>
					{:else if isJustCompleted}
						<span class="relative grid size-6 flex-none place-items-center" aria-hidden="true">
							<svg
								width="24"
								height="24"
								viewBox="0 0 24 24"
								fill="none"
								class="m-kubai-ring-exit pointer-events-none absolute inset-0 block size-6 text-m-blue"
							>
								<circle
									cx="12"
									cy="12"
									r={KUBAI_RING_RADIUS}
									stroke="currentColor"
									stroke-width="2.2"
									class="opacity-25"
								/>
							</svg>
							<span
								data-kubai-check-badge=""
								class="m-kubai-check-badge grid size-6 place-items-center rounded-full {MOBILE_TOAST_TILE_CLASSES.success}"
							>
								<svg width="14" height="14" viewBox="0 0 24 24" fill="none" class="block">
									<path
										d="M5 12.5l4.2 4.2L19 7.2"
										stroke="currentColor"
										stroke-width="2.5"
										stroke-linecap="round"
										stroke-linejoin="round"
										class="m-kubai-check-draw"
									/>
								</svg>
							</span>
						</span>
					{:else}
						<span
							class="grid size-6 flex-none place-items-center rounded-[8px] {MOBILE_TOAST_TILE_CLASSES[iconTone]}"
							aria-hidden="true"
						>
							{#if iconTone === 'off'}
								<svg width="14" height="14" viewBox="0 0 24 24" fill="none" class="block">
									<path d="M12 3.5v7.5" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" />
									<path
										d="M17.2 6.6a7.5 7.5 0 1 1-10.4 0"
										stroke="currentColor"
										stroke-width="2.2"
										stroke-linecap="round"
									/>
								</svg>
							{:else if iconTone === 'error' || iconTone === 'disconnect'}
								<svg width="14" height="14" viewBox="0 0 24 24" fill="none" class="block">
									<path d="M12 7.2v5.8" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" />
									<circle cx="12" cy="16.8" r="1.35" fill="currentColor" />
								</svg>
							{:else}
								<svg width="14" height="14" viewBox="0 0 24 24" fill="none" class="block">
									<path
										d="M5 12.5l4.2 4.2L19 7.2"
										stroke="currentColor"
										stroke-width="2.4"
										stroke-linecap="round"
										stroke-linejoin="round"
									/>
								</svg>
							{/if}
						</span>
					{/if}

					{#key activeToast.messageSeq ?? activeToast.id}
						<span
							data-kubai-toast-text=""
							class="min-w-0 text-[14px] leading-[20px] font-medium tracking-[0.01em] {isProgress || isJustCompleted
								? 'm-kubai-text-swap font-num tnum truncate'
								: activeToast.tone === 'error'
									? 'line-clamp-2 break-words'
									: 'truncate'}"
						>
							{activeToast.message}{#if activeToast.highlight}<strong class="ml-1 font-semibold">{activeToast.highlight}</strong>{/if}
						</span>
					{/key}
				</div>
			{/key}
		</div>
	{/if}

	<!-- Active root tab or pushed subpage -->
	<div data-tour-layout class="relative flex min-h-0 w-full flex-1 flex-col overflow-hidden">
		{#if activeRoute}
			<div class="flex min-h-0 w-full flex-1 flex-col overflow-hidden">
				{#if activeRoute.page === 'tun-detail'}
					<LazyMobileView loader={loadTunDetailView} />
				{:else if activeRoute.page === 'traffic-stats'}
					<LazyMobileView loader={loadTrafficStatsView} />
				{:else if activeRoute.page === 'traffic-detail'}
					<LazyMobileView
						loader={loadTrafficDetailView}
						props={{
							kind: activeRoute.params?.kind,
							itemKey: activeRoute.params?.key,
							rawTag: activeRoute.params?.rawTag,
							itemLabel: activeRoute.params?.label,
							period: activeRoute.params?.period,
						}}
					/>
				{:else if activeRoute.page === 'traffic-requests'}
					<LazyMobileView
						loader={loadTrafficRequestsView}
						props={{
							mode: activeRoute.params?.mode,
							nodeKey: activeRoute.params?.nodeKey,
							nodeLabel: activeRoute.params?.nodeLabel,
							appKey: activeRoute.params?.appKey,
							appLabel: activeRoute.params?.appLabel,
							ruleKey: activeRoute.params?.ruleKey,
							ruleLabel: activeRoute.params?.ruleLabel,
						}}
					/>
				{:else if activeRoute.page === 'group-detail'}
					<LazyMobileView
						loader={loadGroupDetailView}
						props={{ groupName: activeRoute.params?.group }}
					/>
				{:else if activeRoute.page === 'node-search'}
					<LazyMobileView loader={loadNodeSearchView} />
				{:else if activeRoute.page === 'static-exit-proxy' || pickingStaticExitRule}
					<LazyMobileView loader={loadStaticExitProxyView} props={{ pickingRule: pickingStaticExitRule }} />
				{:else if activeRoute.page === 'rules'}
					<LazyMobileView loader={loadRulesView} props={{ routeKey: activeRoute.key }} />
				{:else if activeRoute.page === 'rule-detail'}
					<LazyMobileView
						loader={loadRuleDetailView}
						props={{
							ruleKey: activeRoute.params?.ruleKey,
							ruleId: activeRoute.params?.ruleId,
							profileId: activeRoute.params?.profileId,
							snapshotRevision: activeRoute.params?.snapshotRevision,
						}}
					/>
				{:else if activeRoute.page === 'connection-app-requests'}
					<LazyMobileView
						loader={loadConnectionAppRequestsView}
						props={{
							appKey: activeRoute.params?.appKey,
							appLabel: activeRoute.params?.appLabel,
						}}
					/>
				{:else if activeRoute.page === 'connection-rule-requests'}
					<LazyMobileView
						loader={loadConnectionRuleRequestsView}
						props={{
							ruleKey: activeRoute.params?.ruleKey,
							ruleLabel: activeRoute.params?.ruleLabel,
						}}
					/>
				{:else if activeRoute.page === 'connection-detail'}
					<LazyMobileView
						loader={loadConnectionDetailView}
						props={{ flowId: activeRoute.params?.flowId }}
					/>
				{:else if activeRoute.page === 'profile-detail'}
					<LazyMobileView
						loader={loadProfileDetailView}
						props={{ profileId: activeRoute.params?.profileId }}
					/>
				{:else if activeRoute.page === 'import'}
					<LazyMobileView loader={loadImportHubView} />
				{:else if activeRoute.page === 'import-link'}
					<LazyMobileView loader={loadImportLinkView} />
				{:else if activeRoute.page === 'import-qr'}
					<LazyMobileView loader={loadImportQrView} />
				{:else if activeRoute.page === 'import-file'}
					<LazyMobileView loader={loadImportFileView} />
				{:else if activeRoute.page === 'import-clipboard'}
					<LazyMobileView loader={loadImportClipboardView} />
				{:else if activeRoute.page === 'mixed-port'}
					<LazyMobileView loader={loadMixedPortView} />
				{:else if activeRoute.page === 'url-test'}
					<LazyMobileView loader={loadUrlTestView} />
				{:else if activeRoute.page === 'dns'}
					<LazyMobileView loader={loadDnsView} />
				{:else if activeRoute.page === 'app-bypass'}
					<LazyMobileView loader={loadAppBypassView} />
				{:else if activeRoute.page === 'settings-advanced'}
					<LazyMobileView loader={loadAdvancedSettingsView} />
				{:else if activeRoute.page === 'leak-check'}
					<LazyMobileView
						loader={loadLeakCheckView}
						props={{ initialTab: activeRoute.params?.tab }}
					/>
				{:else if activeRoute.page === 'battery'}
					<LazyMobileView loader={loadBatteryView} />
				{:else if activeRoute.page === 'theme-settings'}
					<LazyMobileView loader={loadThemeSettingsView} />
				{:else if activeRoute.page === 'connection-animation-settings'}
					{#await getConnectionAnimationSettingsView() then mod}
						{@const ConnectionAnimationSettingsView = mod.default}
						<ConnectionAnimationSettingsView />
					{/await}
				{:else if activeRoute.page === 'client-update'}
					<LazyMobileView loader={loadClientUpdateView} />
				{:else if activeRoute.page === 'about'}
					<LazyMobileView loader={loadAboutView} />
				{:else if activeRoute.page === 'logs'}
					<LazyMobileView loader={loadLogsView} />
				{/if}
			</div>
		{:else}
			<div class="flex min-h-0 w-full flex-1 flex-col overflow-hidden">
				{#if mobileNav.activeTab === 'home'}
					<HomeView />
				{:else if mobileNav.activeTab === 'nodes'}
					<NodesView />
				{:else if mobileNav.activeTab === 'connections'}
					<LazyMobileView loader={loadConnectionsView} />
				{:else}
					<LazyMobileView loader={loadSettingsView} />
				{/if}
			</div>
		{/if}
	</div>

	{#if showBottomNav}
		<FloatingBottomNav activeTab={mobileNav.activeTab} onSelect={(tab) => mobileNav.selectTab(tab)} />
	{/if}

	<!-- Bottom sheet overlays (shadcn Sheet / bits-ui Dialog) -->
	{#if mobileNav.sheet}
		{#if mobileNav.sheet.kind === 'profile-switch'}
			<LazyMobileView loader={loadProfileSwitchSheet} />
		{:else if mobileNav.sheet.kind === 'profile-add'}
			<LazyMobileView
				loader={loadProfileAddSheet}
				props={{
					open: true,
					initialTab: mobileNav.sheet.initialTab ?? 'remote',
					onOpenChange: (v: boolean) => {
						if (!v) mobileNav.closeSheet();
					},
				}}
			/>
		{:else if mobileNav.sheet.kind === 'profile-more'}
			{@const moreProfile =
				mobileApp.profiles.find(
					(p) => mobileNav.sheet?.kind === 'profile-more' && p.id === mobileNav.sheet.profileId,
				) ?? null}
			<LazyMobileView
				loader={loadProfileMoreSheet}
				props={{
					open: true,
					profile: moreProfile,
					onOpenChange: (v: boolean) => {
						if (!v) mobileNav.closeSheet();
					},
					onRequestDelete: (target: { id: string; name: string }) => {
						mobileNav.openSheet({
							kind: 'profile-delete',
							profileId: target.id,
							profileName: target.name,
						});
					},
				}}
			/>
		{:else if mobileNav.sheet.kind === 'error'}
			<LazyMobileView
				loader={loadErrorSheet}
				props={{
					title: mobileNav.sheet.title,
					message: mobileNav.sheet.message,
					detail: mobileNav.sheet.detail,
					retryLabel: mobileNav.sheet.retryLabel,
					onRetry: mobileNav.sheet.onRetry,
				}}
			/>
		{:else if mobileNav.sheet.kind === 'node-display'}
			<LazyMobileView loader={loadNodeDisplaySheet} props={{ section: mobileNav.sheet.section }} />
		{:else if mobileNav.sheet.kind === 'connection-filter'}
			<LazyMobileView loader={loadConnectionFilterSheet} />
		{:else if mobileNav.sheet.kind === 'profile-delete'}
			<LazyMobileView
				loader={loadProfileDeleteSheet}
				props={{
					profileId: mobileNav.sheet.profileId,
					profileName: mobileNav.sheet.profileName,
				}}
			/>
		{/if}
	{/if}

	{#if mobileOnboarding.visible}
		<div class="pointer-events-none absolute inset-0 z-50 overflow-hidden">
			{#await getOnboardingView() then mod}
				{@const OnboardingView = mod.default}
				<OnboardingView
					hasProfiles={mobileApp.profiles.length > 0}
					isConnected={mobileApp.connectionState === 'connected'}
					vpnSupported={mobileApp.vpnSupported}
					systemProxyEnabled={mobileApp.systemProxyEnabled}
					probeRunning={mobileApp.isProbeBusy}
					inlineStatusHint={mobileApp.inlineStatusHint}
					stepIndex={mobileOnboarding.stepIndex}
					onStepIndexChange={(idx) => {
						mobileOnboarding.stepIndex = idx;
					}}
					onStepTabChange={handleOnboardingStepTabChange}
					onActiveTargetChange={(target) => {
						mobileOnboarding.activeTarget = target;
					}}
					onSelectMode={handleOnboardingSelectMode}
					onTriggerProbe={handleOnboardingTriggerProbe}
					onToggleSystemProxy={handleOnboardingToggleSystemProxy}
					onTogglePower={handleOnboardingTogglePower}
					onComplete={handleOnboardingComplete}
					onStartImport={handleOnboardingStartImport}
				/>
			{/await}
		</div>
	{/if}
</div>
