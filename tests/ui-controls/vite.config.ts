import { productComposition } from '../../scripts/product-composition.mjs';
import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import { fileURLToPath } from 'node:url';
const absolute = (path: string) => fileURLToPath(new URL(path, import.meta.url));
export default defineConfig({
  root: absolute('./'),
  publicDir: absolute('../../static'),
  plugins: [productComposition(), tailwindcss(), svelte({ configFile: false })],
  resolve: { alias: [
    { find: '$lib/features/runtime-network/client', replacement: absolute('./runtime-network.ts') },
    { find: '$lib/features/mobile/location-client', replacement: absolute('./mobile-location.ts') },
    { find: '$lib/services/settings-transfer', replacement: absolute('./settings-transfer.ts') },
    { find: '$lib/services/native-documents', replacement: absolute('./native-documents.ts') },
    { find: '$lib/features/route-editor/client', replacement: absolute('./route-editor.ts') },
    { find: '$lib/features/dns-migration/client', replacement: absolute('./dns-migration.ts') },
    { find: '$lib/features/rule-migration/client', replacement: absolute('./rule-migration.ts') },
    { find: '$lib/features/flow-close/client', replacement: absolute('./flow-close.ts') },
    { find: '$lib/features/profile-editor/client', replacement: absolute('./profile-editor.ts') },
    { find: '$lib/features/mobile/runtime', replacement: absolute('./mobile-runtime.ts') },
    { find: '$lib/features/traffic/client', replacement: absolute('./traffic-observation.ts') },
    { find: '$lib/features/endpoints/client', replacement: absolute('./network-endpoints.ts') },
    { find: '@tauri-apps/api/event', replacement: absolute('./tauri-events.ts') },
    { find: '$lib/services/theme.svelte', replacement: absolute('./presentation-state.svelte.ts') },
    { find: '$lib/services/traffic-ball-preference.svelte', replacement: absolute('./presentation-state.svelte.ts') },
    { find: '$lib/services/toast.svelte', replacement: absolute('./toast.ts') },
    { find: '$lib/services/core-events.svelte', replacement: absolute('./overview-events.ts') },
    { find: '$lib/services/kernel-version', replacement: absolute('./kernel-version.ts') },
    { find: '$lib/services/runtime-performance', replacement: absolute('./config.ts') },
    { find: '$lib/services/gui-state.svelte', replacement: absolute('./tun-state.svelte.ts') },
    { find: '$lib/services/store.svelte', replacement: absolute('./tun-state.svelte.ts') },
    { find: '$lib/services/tun', replacement: absolute('./tun-state.svelte.ts') },
    { find: '$lib/services/configuration-catalog', replacement: absolute('./configuration-catalog.ts') },
    { find: '$lib/services/config', replacement: absolute('./config.ts') },
    { find: '$lib/services/core', replacement: absolute('./settings-draft-core.ts') },
    { find: '$lib', replacement: absolute('../../src/lib') },
  ] },
  server: { host: '127.0.0.1', port: 4177, strictPort: true },
  build: { outDir: absolute('../../build/ui-controls'), emptyOutDir: true },
});
