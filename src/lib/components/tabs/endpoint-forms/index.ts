import type { Component } from 'svelte';
import {
  createTailscaleEndpoint,
  createWireGuardEndpoint,
  type UserEndpoint,
} from '$lib/features/endpoints/library';
import WireGuardForm from './WireGuardForm.svelte';
import TailscaleForm from './TailscaleForm.svelte';

export const endpointForms: Record<
  string,
  {
    label: string;
    component: Component<{
      endpoint: UserEndpoint;
      disabled?: boolean;
      originalTag?: string | null;
      onImported?: (endpoint: UserEndpoint) => void;
      prepareForExport?: () => UserEndpoint;
    }>;
    create: () => UserEndpoint;
  }
> = {
  wireguard: {
    label: 'WireGuard',
    component: WireGuardForm,
    create: createWireGuardEndpoint,
  },
  tailscale: {
    label: 'Tailscale',
    component: TailscaleForm,
    create: createTailscaleEndpoint,
  },
};
