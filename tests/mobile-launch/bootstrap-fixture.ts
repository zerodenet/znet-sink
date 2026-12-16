import type { Page } from '@playwright/test';

type ReadScene = (command: string) => Promise<unknown>;
type Profile = {
  id: string;
  name: string;
  subscription?: { nodeCount?: number };
  content?: { outbounds?: unknown[] } | null;
  createdAtUnixMs?: number;
  updatedAtUnixMs?: number;
};

declare global {
  interface Window {
    fixtureBootstrap: (read: ReadScene) => Promise<unknown>;
  }
}

// Build the snapshot in the page from the same scene as subsequent refreshes.
export async function installBootstrapFixture(page: Page) {
  await page.addInitScript(() => {
    window.fixtureBootstrap = async (read) => {
      const appConfig = await read('app_config_get') as { activeProxyConfigId: string | null };
      const activeProfileId = appConfig.activeProxyConfigId;
      const scope = { profileId: activeProfileId, configRevision: '1', coreInstanceId: 1 };
      const profiles = await read('proxy_config_list') as Profile[];
      const connection = await read('gui_connection_status') as { connected: boolean };
      const nodes = await read('gui_proxy_nodes') as object[];
      return {
        revision: 1, generation: 1, scope, activeProfileId, appConfig,
        platform: await read('gui_mobile_platform_snapshot'),
        profiles: profiles.map(profile => ({
          id: profile.id, name: profile.name, active: profile.id === activeProfileId,
          kind: profile.subscription ? 'subscription' : 'local',
          nodeCount: profile.subscription?.nodeCount ?? profile.content?.outbounds?.length ?? 0,
          createdAtMs: profile.createdAtUnixMs ?? 0, updatedAtMs: profile.updatedAtUnixMs ?? 0,
          hasContent: !!profile.content, hasDecryptPassword: false,
        })),
        configNodes: nodes.map(node => ({ isSelector: false, ...node })),
        configPolicyGroups: await read('gui_config_policy_groups'),
        runtimePolicyGroups: connection.connected ? await read('gui_policy_groups') : [],
        runtimeAvailable: connection.connected,
        probeHistory: { scope, observations: [] },
        proxyMode: activeProfileId ? await read('gui_proxy_mode_status') : { mode: null },
        connectionStatus: { ...connection, active_proxy_config_id: activeProfileId },
        tunStatus: await read('gui_tun_status'),
      };
    };
  });
}
