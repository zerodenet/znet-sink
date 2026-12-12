import { realpathSync } from 'node:fs';
import { join } from 'node:path';
import {
  BRAND_ICONS_OUTPUT_PATH,
  REPO_ROOT,
  buildBrandIconsDataset,
  renderBrandIconsJs,
} from './build-brand-icons.mjs';

const QUERY_SUFFIX = '?znet-brand-icons';

/**
 * Production build plugin that binds the stripped A1 brand icon index directly
 * to the installed `node_modules/simple-icons` package in Vite's module graph,
 * ensuring `licenseInventory()` automatically attributes simple-icons (CC0-1.0)
 * with exact pnpm-lock.yaml integrity and zero missing license gaps.
 *
 * @returns {import('vite').Plugin}
 */
export function brandIconsSource() {
  const simpleIconsDataPath = realpathSync(
    join(REPO_ROOT, 'node_modules/simple-icons/data/simple-icons.json'),
  );
  const virtualBoundId = `${simpleIconsDataPath}${QUERY_SUFFIX}`;
  const targetNormalized = BRAND_ICONS_OUTPUT_PATH.replaceAll('\\', '/');
  /** @type {string | null} */
  let cachedJs = null;

  return {
    name: 'znet-brand-icons-source',
    enforce: 'pre',
    apply: 'build',
    resolveId(source, importer) {
      if (
        source === '$lib/features/mobile-v2/brand-icons-data' ||
        source === '$lib/features/mobile-v2/brand-icons-data.ts' ||
        source.endsWith('/brand-icons-data') ||
        source.endsWith('/brand-icons-data.ts') ||
        (source === './brand-icons-data' &&
          importer &&
          importer.replaceAll('\\', '/').includes('/features/mobile-v2/'))
      ) {
        return virtualBoundId;
      }
      if (source.replaceAll('\\', '/') === targetNormalized) {
        return virtualBoundId;
      }
      return null;
    },
    load(id) {
      if (id !== virtualBoundId) return null;
      if (!cachedJs) {
        cachedJs = renderBrandIconsJs(buildBrandIconsDataset(REPO_ROOT));
      }
      return cachedJs;
    },
  };
}
