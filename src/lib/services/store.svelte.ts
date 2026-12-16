import { browser } from '$app/environment';
import type { ThemeMode } from './theme.svelte';
import { getAppConfig, updateAppConfig, getGuiInteractionSurfaceSnapshot } from './core';
import { error as toastError } from './toast.svelte';
import {
  completeOnboarding,
  isOnboardingRequired,
  shouldStartDesktopGuide,
  resetOnboarding as resetOnboardingStorage,
} from './onboarding';
import { listProxyConfigs } from './config';
import type { InteractionSurfaceItem } from '$lib/types/capability';

export type UIMode = 'lite' | 'pro';
export type SettingsSection = 'general' | 'network' | 'core' | 'tun' | 'dns' | 'config' | 'logs' | 'about';

const LITE_MODE_NAV = new Set(['overview', 'nodes', 'profiles', 'logs', 'plugins', 'settings']);

class AppStateStore {
  isInitialized = $state(false);
  desktopGuideOpen = $state(false);
  private desktopRuntime = false;
  deferDesktopAutoConnect = false;
  appLoading = $state(true);
  loadError = $state<string | null>(null);
  uiMode = $state<UIMode>('lite');
  /** Mobile navigation preserves the full management surface independently of desktop Lite. */
  mobilePresentation = $state(false);
  isSwitchingUiMode = $state(false);
  activeTab = $state('overview');
  settingsSection = $state<SettingsSection>('general');
  preferredDnsScope = $state<'proxy' | 'client' | null>(null);
  pendingEndpointEditTag = $state<string | null>(null);
  pendingRouteRulePrefill = $state<{ conditionKind: string; valuesText: string } | null>(null);
  private returnLocation: { tab: string; section: SettingsSection } | null = null;
  selectedNodeId = $state('node-1');
  selectedTheme = $state<ThemeMode>('system');
  visibleTabs = $state<string[]>([]);
  interactionSurface = $state<{
    navigation: Map<string, InteractionSurfaceItem>;
    actions: Map<string, InteractionSurfaceItem>;
    features: Map<string, InteractionSurfaceItem>;
  }>({
    navigation: new Map(),
    actions: new Map(),
    features: new Map(),
  });
  private onboardingRequired = true;
  private uiModeGeneration = 0;
  private interactionSurfaceGeneration = 0;
  private interactionSurfaceMode = $state<UIMode | null>(null);
  private lastProNavigation = new Map<string, InteractionSurfaceItem>();
  private uiModePersistence: Promise<unknown> = Promise.resolve();

  constructor() {
    if (browser) {
      this.hydrateFromLocalStorage();
      this.onboardingRequired = isOnboardingRequired(localStorage);
    }
  }

  private hydrateFromLocalStorage() {
    const savedMode = localStorage.getItem('znet-ui-mode') as UIMode | null;
    const savedTheme = localStorage.getItem('znet-theme') as ThemeMode | null;

    if (savedMode) this.uiMode = savedMode;
    if (savedTheme) this.selectedTheme = savedTheme;
  }

  async loadFromBackend(desktop = false) {
    const surfaceGeneration = ++this.interactionSurfaceGeneration;
    try {
      const [config, surface] = await Promise.all([
        getAppConfig(),
        getGuiInteractionSurfaceSnapshot(this.mobilePresentation ? 'mobile' : 'desktop'),
      ]);

      if (config.ui.theme && ['light', 'dark', 'system'].includes(config.ui.theme)) {
        this.selectedTheme = config.ui.theme as ThemeMode;
      }
      if (config.ui.uiMode && ['lite', 'pro'].includes(config.ui.uiMode)) {
        this.uiMode = config.ui.uiMode as UIMode;
      }

      if (surfaceGeneration === this.interactionSurfaceGeneration) {
        const navigation = new Map(surface.navigation.map((item) => [item.key, item]));
        this.interactionSurface = {
          navigation,
          actions: new Map(surface.actions.map((item) => [item.key, item])),
          features: new Map(surface.features.map((item) => [item.key, item])),
        };
        this.interactionSurfaceMode = this.uiMode;
        if (this.uiMode === 'pro') {
          this.lastProNavigation = navigation;
        }
      }

      if (config.ui.defaultRoute && this.isNavVisible(config.ui.defaultRoute === 'subscriptions' ? 'profiles' : config.ui.defaultRoute)) {
        this.activeTab = config.ui.defaultRoute === 'subscriptions' ? 'profiles' : config.ui.defaultRoute;
      }

      this.desktopRuntime = desktop;
      if (desktop && this.onboardingRequired && !this.isInitialized && this.uiMode === 'lite') {
        // A failed catalog read is unknown, not an empty upgrade.
        const count = await listProxyConfigs().then(entries => entries.length, () => null);
        this.desktopGuideOpen = shouldStartDesktopGuide(this.onboardingRequired, this.uiMode, count);
        this.deferDesktopAutoConnect = this.desktopGuideOpen;
      }
      // Desktop UI and observation do not depend on tour visibility.
      this.isInitialized = desktop || !this.onboardingRequired;
    } catch (e) {
      this.loadError = `后端加载失败: ${e instanceof Error ? e.message : String(e)}`;
    } finally {
      this.appLoading = false;
    }
  }

  async persistTheme(theme: ThemeMode) {
    this.selectedTheme = theme;
    if (browser) {
      localStorage.setItem('znet-theme', theme);
    }
    try {
      await updateAppConfig({ ui: { theme } });
    } catch {
      // Backend may not be available.
    }
  }

  async startApp(mode: UIMode) {
    this.uiMode = mode;
    if (browser) {
      localStorage.setItem('znet-ui-mode', mode);
    }
    await this.persistUiMode(mode);
    if (browser) {
      completeOnboarding(localStorage);
    }
    this.onboardingRequired = false;
    this.isInitialized = true;
  }

  openSettings(section: SettingsSection = 'core', options?: { dnsScope?: 'proxy' | 'client' }) {
    if (section === 'dns') {
      this.preferredDnsScope = options?.dnsScope ?? null;
    }
    this.openTab('settings');
    this.settingsSection = section;
  }

  openEndpointPolicyEditor(endpointTag: string) {
    this.pendingEndpointEditTag = endpointTag;
    this.openTab('endpoints');
  }

  openRouteRulePrefill(prefill: { conditionKind: string; valuesText: string }) {
    this.pendingRouteRulePrefill = prefill;
    this.openTab('rules');
  }

  openTab(tab: string) {
    if (tab === 'subscriptions') tab = 'profiles';
    if (this.activeTab !== tab && this.isNavVisible(this.activeTab)) {
      this.returnLocation = { tab: this.activeTab, section: this.settingsSection };
    }
    this.isInitialized = true;
    this.activeTab = tab;
  }

  returnToPreviousPage() {
    const target = this.returnLocation;
    this.returnLocation = null;
    if (target && this.isNavVisible(target.tab)) {
      this.activeTab = target.tab;
      this.settingsSection = target.section;
    } else {
      this.activeTab = 'overview';
    }
  }

  async switchUIMode(mode: UIMode) {
    if (this.isSwitchingUiMode || mode === this.uiMode) return;

    this.isSwitchingUiMode = true;
    const generation = ++this.uiModeGeneration;
    console.time('[ZNet] switchUIMode');

    // UI mode changes presentation only; keep the current capture session.
    // Persist the preference without holding the WebView in the old layout.
    this.uiMode = mode;
    if (browser) {
      localStorage.setItem('znet-ui-mode', mode);
    }

    // Persist in the background. The presentation switch must not stay
    // disabled while an IPC call or an older backend is slow/unavailable.
    void this.persistUiMode(mode)
      .then(() => {
        if (generation !== this.uiModeGeneration || this.uiMode !== mode) return;

        // Interaction surfaces are advisory metadata; refresh them after the
        // preference has been persisted and ignore stale responses.
        void this.refreshInteractionSurface(mode);
      })
      .catch((e) => {
        console.error('[ZNet] switchUIMode failed:', e);
        // Keep the local choice usable even when persistence fails. The toast
        // makes the durability issue visible without undoing the UI switch.
        if (generation === this.uiModeGeneration && this.uiMode === mode) {
          toastError(`已切换到${mode === 'lite' ? '简约' : '专业'}模式，但保存设置失败：${e instanceof Error ? e.message : String(e)}`);
        }
      })
      .finally(() => {
        if (generation === this.uiModeGeneration) {
          this.isSwitchingUiMode = false;
        }
        console.timeEnd('[ZNet] switchUIMode');
      });

    // Make the control interactive again immediately after scheduling IPC.
    this.isSwitchingUiMode = false;
  }

  async refreshInteractionSurface(expectedMode?: UIMode) {
    const generation = ++this.interactionSurfaceGeneration;
    try {
      console.time('[ZNet] refreshInteractionSurface');
      const surface = await getGuiInteractionSurfaceSnapshot(this.mobilePresentation ? 'mobile' : 'desktop');
      if (generation !== this.interactionSurfaceGeneration || (expectedMode && this.uiMode !== expectedMode)) {
        console.timeEnd('[ZNet] refreshInteractionSurface');
        return;
      }
      const navigation = new Map(surface.navigation.map((item) => [item.key, item]));
      this.interactionSurface = {
        navigation,
        actions: new Map(surface.actions.map((item) => [item.key, item])),
        features: new Map(surface.features.map((item) => [item.key, item])),
      };
      this.interactionSurfaceMode = this.uiMode;
      if (this.uiMode === 'pro') {
        this.lastProNavigation = navigation;
      }

      // Visibility controls navigation discovery, never an already open page.
      console.timeEnd('[ZNet] refreshInteractionSurface');
    } catch (e) {
      console.warn('[ZNet] refreshInteractionSurface failed:', e);
    }
  }

  private getFallbackNavVisible(key: string): boolean {
    return LITE_MODE_NAV.has(key);
  }

  isNavVisible(key: string): boolean {
    if (key === 'subscriptions') return false;
    // Apply the local mode boundary synchronously in both directions. The cached
    // interaction surface still describes the previous mode until its background
    // refresh completes, which can otherwise cause a visible nav lag on switch.
    if (!this.mobilePresentation && this.uiMode === 'lite' && !LITE_MODE_NAV.has(key)) return false;
    if (!this.mobilePresentation && this.uiMode === 'pro' && this.interactionSurfaceMode === 'lite') {
      return this.lastProNavigation.get(key)?.visible ?? true;
    }

    const item = this.interactionSurface.navigation.get(key);
    if (this.mobilePresentation) return true;
    if (item) return item.visible;
    return this.getFallbackNavVisible(key);
  }

  isNavOperable(key: string): boolean {
    const item = this.interactionSurface.navigation.get(key);
    return item?.operable ?? true;
  }

  isActionOperable(key: string): boolean {
    const item = this.interactionSurface.actions.get(key);
    return item?.operable ?? true;
  }

  actionReason(key: string): string | null {
    return this.interactionSurface.actions.get(key)?.reason ?? null;
  }

  isFeatureVisible(key: string): boolean {
    const item = this.interactionSurface.features.get(key);
    if (item) return item.visible;
    const liteModeFeatures = ['connections'];
    return liteModeFeatures.includes(key);
  }

  isFeatureOperable(key: string): boolean {
    const item = this.interactionSurface.features.get(key);
    return item?.operable ?? true;
  }

  featureReason(key: string): string | null {
    return this.interactionSurface.features.get(key)?.reason ?? null;
  }

  private persistUiMode(mode: UIMode) {
    // Serialize writes while keeping layout changes immediate. A slow older
    // request must not become the preference loaded at the next launch.
    const pending = this.uiModePersistence.catch(() => {}).then(() => updateAppConfig({ ui: { uiMode: mode } }));
    this.uiModePersistence = pending;
    return pending;
  }

  closeDesktopGuide() {
    this.desktopGuideOpen = false;
    if (browser) completeOnboarding(localStorage);
    this.onboardingRequired = false;
  }

  resetOnboarding() {
    if (this.desktopRuntime) {
      if (this.mobilePresentation || this.uiMode !== 'lite') return;
      this.openTab('overview');
      this.desktopGuideOpen = true;
      return;
    }
    this.onboardingRequired = true;
    this.isInitialized = false;
    this.activeTab = 'overview';
    this.settingsSection = 'general';
    if (browser) {
      resetOnboardingStorage(localStorage);
    }
  }
}

export const store = new AppStateStore();
