<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import { Info } from '@lucide/svelte';
	import { guiState } from '$lib/services/gui-state.svelte';
	import { createMobileHistorySync } from '$lib/features/mobile-v2/history-sync';
	import { clearPendingImportDrafts } from '$lib/features/mobile-v2/import-draft';
	import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';
	import { mobileApp, resolveMobileLivePollingScope } from '$lib/features/mobile-v2/state.svelte';
	import { mobileOnboarding } from '$lib/features/mobile-v2/onboarding.svelte';
	import { mobileTheme } from '$lib/features/mobile-v2/theme.svelte';
	import { mobilePlatform } from '$lib/features/mobile/platform.svelte';
	import FloatingBottomNav from './shared/FloatingBottomNav.svelte';
	import OnboardingView, { type OnboardingImportTab } from './onboarding/OnboardingView.svelte';

	// Module 1: Home & Traffic
	import HomeView from './home/HomeView.svelte';
	import TunDetailView from './home/TunDetailView.svelte';
	import TrafficStatsView from './home/TrafficStatsView.svelte';
	import ProfileSwitchSheet from './home/ProfileSwitchSheet.svelte';
	import ErrorSheet from './home/ErrorSheet.svelte';

	// Module 2: Nodes & Probe
	import NodesView from './nodes/NodesView.svelte';
	import GroupDetailView from './nodes/GroupDetailView.svelte';
	import NodeProbeView from './nodes/NodeProbeView.svelte';
	import NodeSearchView from './nodes/NodeSearchView.svelte';
	import NodeSortSheet from './nodes/NodeSortSheet.svelte';

	// Module 3: Rules & Connections
	import RulesView from './rules/RulesView.svelte';
	import RuleDetailView from './rules/RuleDetailView.svelte';
	import ConnectionsView from './connections/ConnectionsView.svelte';
	import ConnectionDetailView from './connections/ConnectionDetailView.svelte';
	import ConnectionFilterSheet from './connections/ConnectionFilterSheet.svelte';
	import CloseAllConnectionsSheet from './connections/CloseAllConnectionsSheet.svelte';

	// Module 4: Profiles & Import
	import ProfileDetailView from './profiles/ProfileDetailView.svelte';
	import ImportHubView from './profiles/ImportHubView.svelte';
	import ImportLinkView from './profiles/ImportLinkView.svelte';
	import ImportQrView from './profiles/ImportQrView.svelte';
	import ImportFileView from './profiles/ImportFileView.svelte';
	import ImportClipboardView from './profiles/ImportClipboardView.svelte';
	import ProfileAddSheet from './profiles/ProfileAddSheet.svelte';
	import ProfileMoreSheet from './profiles/ProfileMoreSheet.svelte';
	import ProfileDeleteSheet from './profiles/ProfileDeleteSheet.svelte';

	// Module 5: Settings & System
	import SettingsView from './settings/SettingsView.svelte';
	import MixedPortView from './settings/MixedPortView.svelte';
	import UrlTestView from './settings/UrlTestView.svelte';
	import DnsView from './settings/DnsView.svelte';
	import AppBypassView from './settings/AppBypassView.svelte';
	import AdvancedSettingsView from './settings/AdvancedSettingsView.svelte';
	import LeakCheckView from './settings/LeakCheckView.svelte';
	import StaticExitProxyView from './settings/StaticExitProxyView.svelte';
	import BatteryView from './settings/BatteryView.svelte';
	import ThemeSettingsView from './settings/ThemeSettingsView.svelte';
	import ClientUpdateView from './settings/ClientUpdateView.svelte';
	import AboutView from './settings/AboutView.svelte';
	import LogsView from './settings/LogsView.svelte';

	let shellEl = $state<HTMLDivElement | null>(null);
	let pageVisible = $state(typeof document === 'undefined' ? true : document.visibilityState !== 'hidden');

	onMount(() => {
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

		const onAndroidBack = (event: Event) => {
			if (mobileOnboarding.visible) {
				mobileOnboarding.complete();
				event.preventDefault();
				return;
			}
			if (mobileNav.sheet !== null) {
				mobileNav.closeSheet();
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
			if (mobileOnboarding.visible) {
				mobileOnboarding.complete();
				event.preventDefault();
				return;
			}
			// Let bits-ui Sheet own Escape when closing a sheet so we never double-pop the subpage underneath.
			if (mobileNav.wasSheetClosedRecently()) return;
			if (mobileNav.sheet !== null) {
				mobileNav.closeSheet();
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
	$effect(() => {
		if (mobileNav.sheet !== null) {
			untrack(() => mobileApp.clearToast());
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
		const timer = window.setInterval(() => {
			tickCount += 1;
			pollTick(tickCount % 4 === 0);
		}, 1500);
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

	// P0-2: Refresh logs when opening the logs view in real mode.
	$effect(() => {
		if (!mobileApp.isLiveBackend) return;
		if (activeRoute?.page === 'logs') {
			untrack(() => {
				void mobileApp.syncLogsFromGuiState();
			});
		}
	});

	function handleOnboardingComplete() {
		mobileOnboarding.complete();
	}

	function handleOnboardingStartImport(tab: OnboardingImportTab) {
		mobileOnboarding.complete();
		mobileNav.openProfiles({ openAdd: true, tab });
	}
</script>

<div
	bind:this={shellEl}
	data-platform={mobilePlatform.runtimePlatform}
	data-responsive-preview={mobilePlatform.responsivePreview}
	class="relative flex h-full w-full min-w-0 flex-col overflow-hidden bg-m-bg text-m-text select-none"
>
	<!-- Bottom floating toast (05-toast: no frosted blur filter, positioned cleanly above floating bottom nav / safe-area bottom so it never covers PowerOrb or top headers) -->
	{#if mobileApp.toast}
		<div
			role="status"
			aria-live="polite"
			class="pointer-events-none absolute inset-x-4 z-[60] flex justify-center {showBottomNav
				? 'bottom-[calc(72px+env(safe-area-inset-bottom,0px))]'
				: 'bottom-[calc(max(16px,env(safe-area-inset-bottom,0px))+8px)]'}"
		>
			<div
				class="animate-in fade-in slide-in-from-bottom-2 flex w-full max-w-[380px] items-center gap-2.5 rounded-2xl border border-m-edge bg-m-elev px-4 py-3 text-[#1C1C1E] shadow-lg duration-150 m-dark:text-m-text m-dark:shadow-[0_12px_32px_rgba(0,0,0,0.6)] m-orange:text-m-text m-pink:text-m-text m-lavender:text-m-text"
			>
				<span class="grid size-7 flex-none place-items-center rounded-full bg-m-blue-soft text-m-blue" aria-hidden="true">
					<Info size={16} strokeWidth={2.1} />
				</span>
				<span class="min-w-0 flex-1 text-[12px] leading-[1.45] font-normal text-m-body">
					{mobileApp.toast.message}{#if mobileApp.toast.highlight}<strong class="ml-1 font-semibold text-m-text">{mobileApp.toast.highlight}</strong>{/if}
				</span>
			</div>
		</div>
	{/if}

	<!-- Active root tab or pushed subpage -->
	<div class="relative flex min-h-0 w-full flex-1 flex-col overflow-hidden">
		{#if activeRoute}
			<div class="flex min-h-0 w-full flex-1 flex-col overflow-hidden">
				{#if activeRoute.page === 'tun-detail'}
					<TunDetailView />
				{:else if activeRoute.page === 'traffic-stats'}
					<TrafficStatsView />
				{:else if activeRoute.page === 'group-detail'}
					<GroupDetailView groupName={activeRoute.params?.group} />
				{:else if activeRoute.page === 'node-probe'}
					<NodeProbeView groupName={activeRoute.params?.group} />
				{:else if activeRoute.page === 'node-search'}
					<NodeSearchView />
				{:else if activeRoute.page === 'rules'}
					<RulesView />
				{:else if activeRoute.page === 'rule-detail'}
					<RuleDetailView ruleId={activeRoute.params?.ruleId} />
				{:else if activeRoute.page === 'connection-detail'}
					<ConnectionDetailView flowId={activeRoute.params?.flowId} />
				{:else if activeRoute.page === 'profile-detail'}
					<ProfileDetailView profileId={activeRoute.params?.profileId} />
				{:else if activeRoute.page === 'import'}
					<ImportHubView />
				{:else if activeRoute.page === 'import-link'}
					<ImportLinkView />
				{:else if activeRoute.page === 'import-qr'}
					<ImportQrView />
				{:else if activeRoute.page === 'import-file'}
					<ImportFileView />
				{:else if activeRoute.page === 'import-clipboard'}
					<ImportClipboardView />
				{:else if activeRoute.page === 'mixed-port'}
					<MixedPortView />
				{:else if activeRoute.page === 'url-test'}
					<UrlTestView />
				{:else if activeRoute.page === 'dns'}
					<DnsView />
				{:else if activeRoute.page === 'app-bypass'}
					<AppBypassView />
				{:else if activeRoute.page === 'settings-advanced'}
					<AdvancedSettingsView />
				{:else if activeRoute.page === 'leak-check'}
					<LeakCheckView initialTab={activeRoute.params?.tab} />
				{:else if activeRoute.page === 'static-exit-proxy'}
					<StaticExitProxyView />
				{:else if activeRoute.page === 'battery'}
					<BatteryView />
				{:else if activeRoute.page === 'theme-settings'}
					<ThemeSettingsView />
				{:else if activeRoute.page === 'client-update'}
					<ClientUpdateView />
				{:else if activeRoute.page === 'about'}
					<AboutView />
				{:else if activeRoute.page === 'logs'}
					<LogsView />
				{/if}
			</div>
		{:else}
			<div class="flex min-h-0 w-full flex-1 flex-col overflow-hidden">
				{#if mobileNav.activeTab === 'home'}
					<HomeView />
				{:else if mobileNav.activeTab === 'nodes'}
					<NodesView />
				{:else if mobileNav.activeTab === 'connections'}
					<ConnectionsView />
				{:else}
					<SettingsView />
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
			<ProfileSwitchSheet />
		{:else if mobileNav.sheet.kind === 'profile-add'}
			<ProfileAddSheet
				open={true}
				initialTab={mobileNav.sheet.initialTab ?? 'remote'}
				onOpenChange={(v) => {
					if (!v) mobileNav.closeSheet();
				}}
			/>
		{:else if mobileNav.sheet.kind === 'profile-more'}
			{@const moreProfile =
				mobileApp.profiles.find(
					(p) => mobileNav.sheet?.kind === 'profile-more' && p.id === mobileNav.sheet.profileId,
				) ?? null}
			<ProfileMoreSheet
				open={true}
				profile={moreProfile}
				onOpenChange={(v) => {
					if (!v) mobileNav.closeSheet();
				}}
				onRequestDelete={(target) => {
					mobileNav.openSheet({
						kind: 'profile-delete',
						profileId: target.id,
						profileName: target.name,
					});
				}}
			/>
		{:else if mobileNav.sheet.kind === 'error'}
			<ErrorSheet
				title={mobileNav.sheet.title}
				message={mobileNav.sheet.message}
				detail={mobileNav.sheet.detail}
				retryLabel={mobileNav.sheet.retryLabel}
				onRetry={mobileNav.sheet.onRetry ?? (() => mobileApp.retryLastErrorAction())}
			/>
		{:else if mobileNav.sheet.kind === 'node-sort'}
			<NodeSortSheet />
		{:else if mobileNav.sheet.kind === 'connection-filter'}
			<ConnectionFilterSheet />
		{:else if mobileNav.sheet.kind === 'connections-close-all'}
			<CloseAllConnectionsSheet />
		{:else if mobileNav.sheet.kind === 'profile-delete'}
			<ProfileDeleteSheet
				profileId={mobileNav.sheet.profileId}
				profileName={mobileNav.sheet.profileName}
			/>
		{/if}
	{/if}

	{#if mobileOnboarding.visible}
		<div class="absolute inset-0 z-50 overflow-hidden">
			<OnboardingView
				hasProfiles={mobileApp.profiles.length > 0}
				isConnected={mobileApp.connectionState === 'connected'}
				vpnSupported={mobileApp.vpnSupported}
				onComplete={handleOnboardingComplete}
				onStartImport={handleOnboardingStartImport}
			/>
		</div>
	{/if}
</div>
