import { productComposition } from '../../scripts/product-composition.mjs';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import { fileURLToPath } from 'node:url';
const absolute = (path: string) => fileURLToPath(new URL(path, import.meta.url));
const isMobileV2RealGraph = (importer?: string) => {
  if (!importer) return false;
  const normalized = importer.replaceAll('\\', '/');
  return (
    normalized.endsWith('/MobileV2HomeFixture.svelte') ||
    normalized.endsWith('/mobile-v2-home-main.ts') ||
    normalized.endsWith('/MobileV2UiPolishFixture.svelte') ||
    normalized.endsWith('/mobile-v2-ui-polish-main.ts') ||
    normalized.endsWith('/mobile-v2-f3-main.ts') ||
    normalized.endsWith('/src/lib/features/profile-removal/client.ts') ||
    normalized.includes('/src/lib/features/mobile-v2/') ||
    normalized.includes('/src/lib/components/mobile-v2/') ||
    normalized.endsWith('/src/lib/services/core-events.svelte.ts') ||
    normalized.endsWith('/src/lib/services/runtime-status-observer.ts') ||
    normalized.endsWith('/src/lib/services/gui-state.svelte.ts')
  );
};
const mobileV2ScopedAliases = (): import('vite').Plugin => {
  const scoped: Record<string, { fixture: string; real: string }> = {
    '$lib/features/mobile/runtime': {
      fixture: absolute('./mobile-runtime.ts'),
      real: absolute('../../src/lib/features/mobile/runtime.ts'),
    },
    '$lib/services/toast.svelte': {
      fixture: absolute('./toast.ts'),
      real: absolute('../../src/lib/services/toast.svelte.ts'),
    },
    '$lib/services/gui-state.svelte': {
      fixture: absolute('./tun-state.svelte.ts'),
      real: absolute('../../src/lib/services/gui-state.svelte.ts'),
    },
    '$lib/services/tun': {
      fixture: absolute('./tun-state.svelte.ts'),
      real: absolute('../../src/lib/services/tun.ts'),
    },
    '$lib/services/config': {
      fixture: absolute('./config.ts'),
      real: absolute('../../src/lib/services/config.ts'),
    },
    '$lib/services/kernel-version': {
      fixture: absolute('./kernel-version.ts'),
      real: absolute('../../src/lib/services/kernel-version.ts'),
    },
    '$lib/services/core': {
      fixture: absolute('./settings-draft-core.ts'),
      real: absolute('../../src/lib/services/core.ts'),
    },
  };
  return {
    name: 'mobile-v2-scoped-aliases',
    enforce: 'pre',
    resolveId(source, importer) {
      if (source === '$app/environment') {
        return absolute('./app-environment.ts');
      }
      // The $lib prefix alias can resolve the source to an absolute path
      // before this hook. Keep that alias ordering from leaking real Tauri
      // imports into the standalone fixtures.
      const entry = scoped[source] ?? Object.values(scoped).find(value =>
        value.real === source || value.real.slice(0, value.real.lastIndexOf('.')) === source);
      if (!entry) return null;
      return isMobileV2RealGraph(importer) ? entry.real : entry.fixture;
    },
  };
};
export default defineConfig({
  root: absolute('./'),
  publicDir: absolute('../../static'),
  plugins: [mobileV2ScopedAliases(), productComposition(), tailwindcss(), svelte({ configFile: false })],
  resolve: { alias: [
    { find: '$lib/features/mobile/location-client', replacement: absolute('./mobile-location.ts') },
    { find: '$lib/services/settings-transfer', replacement: absolute('./settings-transfer.ts') },
    { find: '$lib/services/native-documents', replacement: absolute('./native-documents.ts') },
    { find: '$lib/features/route-editor/client', replacement: absolute('./route-editor.ts') },
    { find: '$lib/features/flow-close/client', replacement: absolute('./flow-close.ts') },
    { find: '$lib/features/traffic/client', replacement: absolute('./traffic-observation.ts') },
    { find: '$lib/features/endpoints/client', replacement: absolute('./network-endpoints.ts') },
    { find: '@tauri-apps/api/event', replacement: absolute('./tauri-events.ts') },
    { find: '$lib/services/theme.svelte', replacement: absolute('./presentation-state.svelte.ts') },
    { find: '$lib/services/traffic-ball-preference.svelte', replacement: absolute('./presentation-state.svelte.ts') },
    { find: '$lib/services/core-events.svelte', replacement: absolute('./overview-events.ts') },
    { find: '$lib/services/runtime-performance', replacement: absolute('./config.ts') },
    { find: '$lib/services/store.svelte', replacement: absolute('./tun-state.svelte.ts') },
    { find: '$lib/services/hosts', replacement: absolute('./config.ts') },
    { find: '$lib', replacement: absolute('../../src/lib') },
  ] },
  server: { host: '127.0.0.1', port: 4177, strictPort: true },
  build: { outDir: absolute('../../build/ui-controls'), emptyOutDir: true },
});
