import { getRouteEditorSnapshot, saveRouteEditor } from '$lib/services/config';
import type { RoutePorts } from './types';

export const routeEditorPorts: RoutePorts = {
  snapshot: (configId) => getRouteEditorSnapshot(configId),
  save: (input, origin) => saveRouteEditor(input, origin),
};
