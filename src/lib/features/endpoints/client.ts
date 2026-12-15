import { invoke } from '@tauri-apps/api/core';
import type { EndpointGateway } from './types';
import type {
  EndpointPoliciesInspection,
  UserEndpoint,
  UserEndpointLibrary,
} from './library';
export const endpointGateway: EndpointGateway = {
  catalog: () => invoke('gui_endpoint_catalog'),
  control: (input) => invoke('gui_endpoint_control', { input }),
  previewRestoration: bindingId=>invoke('gui_endpoint_restoration_preview',{input:{bindingId}}),
  applyRestoration: (planId,mode)=>invoke('gui_endpoint_restoration_apply',{input:{planId,mode}}),
  reconcileRestoration: operationId=>invoke('gui_endpoint_restoration_reconcile',{operationId}),
  restorationReceipts: ()=>invoke('gui_endpoint_restoration_receipts'),
  details: (endpointId, coreInstanceId) => invoke('gui_endpoint_details', { endpointId, coreInstanceId }),
};

export const loadUserEndpoints = (): Promise<UserEndpointLibrary> =>
  invoke('gui_user_endpoints');

export const saveUserEndpoints = (
  expectedRevision: string,
  endpoints: UserEndpoint[],
): Promise<UserEndpointLibrary> =>
  invoke('gui_user_endpoints_save', { expectedRevision, endpoints });

export const inspectEndpointPolicies = (
  profileId?: string | null,
): Promise<EndpointPoliciesInspection> =>
  invoke('gui_inspect_endpoint_policies', profileId ? { profileId } : {});

export const resetTailscaleIdentity = (
  tag: string,
): Promise<{ deleted: boolean; statePath?: string }> =>
  invoke('gui_reset_tailscale_identity', { tag });
