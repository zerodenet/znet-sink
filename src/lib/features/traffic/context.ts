import { getContext, setContext, onDestroy, onMount } from 'svelte';
import * as trafficClient from '$lib/features/traffic/client';
import { HostTrafficWorkspace, type HostTrafficClient } from './host-workspace';
import { TrafficWorkspace, type TrafficWorkspaceController } from './workspace';

const key = Symbol('traffic-workspace');
export function provideTrafficWorkspace() {
  const hostClient = (trafficClient as { hostTrafficClient?: HostTrafficClient }).hostTrafficClient;
  const workspace: TrafficWorkspaceController = hostClient
    ? new HostTrafficWorkspace(hostClient)
    : new TrafficWorkspace(trafficClient.trafficGateway);
  setContext(key, workspace);
  onMount(() => {
    const synchronizeVisibility = () => workspace.session.setVisible(document.visibilityState !== 'hidden');
    synchronizeVisibility();
    document.addEventListener('visibilitychange', synchronizeVisibility);
    // Desktop Tauri apps aggregate traffic in the Rust host (`traffic_aggregator`)
    // without emitting WebView events until the Endpoints view connects. Non-host
    // environments start the JS workspace on app mount so endpoint curves are
    // already populated on the first visit to the Endpoints menu.
    if (!hostClient) {
      workspace.ensureStarted?.();
    }
    return () => document.removeEventListener('visibilitychange', synchronizeVisibility);
  });
  onDestroy(() => workspace.dispose());
}
export function useTrafficWorkspace(): TrafficWorkspaceController {
  const workspace = getContext<TrafficWorkspaceController | undefined>(key);
  if (!workspace) throw new Error('缺少客户端统计工作区');
  return workspace;
}
