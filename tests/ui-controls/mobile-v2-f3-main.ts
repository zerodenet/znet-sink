import { mount } from 'svelte';
import './styles.css';
import MobileAppShell from '$lib/components/mobile-v2/MobileAppShell.svelte';
import { mobileApp } from '$lib/features/mobile-v2/state.svelte';
import { mobileNav } from '$lib/features/mobile-v2/navigation.svelte';

document.documentElement.dataset.znetPresentation = 'mobile';
document.documentElement.dataset.znetPlatform = 'android';
// Tests can start an overlapping intent in the real state owner while the
// modal blocks pointer input, and read state without changing its behavior.
Object.assign(window, {
  f3View: {
    select: (id: string) => mobileApp.selectProfile(id),
    ready: () => mobileApp.initialized && !mobileApp.loading,
    current: () => mobileApp.profiles.find(profile => profile.active)?.id ?? null,
    nodes: () => mobileApp.nodes.map((n) => n.tag),
    cardCount: (id: string) => mobileApp.profiles.filter((p) => p.id === id).length,
    vpnState: () => mobileApp.platform?.vpnState,
  },
});
mobileNav.selectTab(new URLSearchParams(location.search).has('home') ? 'home' : 'nodes');
mount(MobileAppShell, { target: document.getElementById('app')! });
