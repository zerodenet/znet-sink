import {
  getRouteEditorSnapshot,
  getUserRouteRulesSnapshot,
  saveRouteEditor,
  saveUserRouteRules,
} from '$lib/services/config';
import type { RoutePorts } from './types';

export const routeEditorPorts: RoutePorts = {
  snapshot: (configId) => getRouteEditorSnapshot(configId),
  save: (input, origin) => saveRouteEditor(input, origin),
  snapshotUser: () => getUserRouteRulesSnapshot(),
  saveUser: (input, origin) => saveUserRouteRules(input, origin),
};
