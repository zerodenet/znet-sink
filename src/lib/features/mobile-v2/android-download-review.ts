import { releaseComparison } from '$lib/features/mobile/release-browser';
import type {
  AndroidUpdateSnapshot,
  MobileReleaseCatalog,
  MobileReleaseChannel,
} from '$lib/types/mobile-release';

// A host-confirmed catalog must also be within the normal release-check interval.
const MAX_CATALOG_AGE_MS = 6 * 60 * 60 * 1000;

export function androidDownloadOffer(
  catalog: MobileReleaseCatalog | null,
  channel: MobileReleaseChannel,
  snapshot: AndroidUpdateSnapshot | null,
  now = Date.now(),
) {
  // The public updater offers release APKs, not the separate local .debug application.
  if (!snapshot || snapshot.packageName.endsWith('.debug') ||
      !['idle', 'cancelled', 'failed', 'installed-confirmed'].includes(snapshot.state)) return null;
  if (catalog?.source !== 'client' || catalog.platform !== 'android' || catalog.channel !== channel ||
      catalog.targetStatus !== 'android-system-installer') return null;
  const checkedAt = Number(catalog.checkedAtUnixMs);
  const expiresAt = checkedAt + MAX_CATALOG_AGE_MS;
  if (!Number.isSafeInteger(checkedAt) || checkedAt > now || now >= expiresAt) return null;

  // The Android host catalog already bounds origin, digest, size and target ABI.
  // A project release without a downloadable APK must not eclipse a usable one.
  const release = catalog.releases.find((release) => release.androidAssets?.length);
  const asset = release?.androidAssets?.[0];
  const installed = snapshot.installedVersion.trim();
  if (!release || !asset || releaseComparison({ ...catalog, releases: [release] }, installed) !== 'available') return null;

  return {
    channel, tag: release.tagName, version: release.version, installed, asset, expiresAt,
    key: JSON.stringify([
      channel, release.tagName, release.version, snapshot.packageName, installed,
      snapshot.installedVersionCode, snapshot.operationId, snapshot.state, snapshot.reason,
      asset.assetId, asset.name, asset.sha256, asset.sizeBytes, asset.url,
    ]),
  };
}

export type AndroidDownloadOffer = NonNullable<ReturnType<typeof androidDownloadOffer>>;
