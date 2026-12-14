package org.zerodenet.znetsink.nativeio

import android.content.Context
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.drawable.BitmapDrawable
import android.graphics.drawable.Drawable
import android.os.Build
import android.os.SystemClock
import android.util.Base64
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.util.Locale

internal data class InstalledAppEntry(
    val packageName: String,
    val label: String,
    val isSystem: Boolean,
    val iconDataUrl: String?,
)

/**
 * Pure JVM-testable policy for normalizing, deduplicating, filtering, and sorting
 * installed Android application entries for per-app VPN routing.
 */
internal object NativeInstalledAppsPolicy {
    const val MAX_INSTALLED_APPS = 512
    const val MAX_LABEL_LENGTH = 128
    const val MAX_ICON_DATA_URL_LENGTH = 32 * 1024

    fun sanitizeIconDataUrl(raw: String?): String? {
        val trimmed = raw?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        if (trimmed.length > MAX_ICON_DATA_URL_LENGTH) return null
        if (!trimmed.startsWith("data:image/")) return null
        return trimmed
    }

    fun normalizeAndSort(
        entries: List<InstalledAppEntry>,
        ownPackageName: String,
    ): List<InstalledAppEntry> {
        val own = ownPackageName.trim()
        val deduped = LinkedHashMap<String, InstalledAppEntry>()
        for (entry in entries) {
            val pkg = entry.packageName.trim()
            if (pkg.isEmpty() || pkg == own || !NativeVpnPolicy.validPackageName(pkg)) {
                continue
            }
            val label = entry.label.trim().ifEmpty { pkg }.take(MAX_LABEL_LENGTH)
            val icon = sanitizeIconDataUrl(entry.iconDataUrl)
            val normalized = InstalledAppEntry(
                packageName = pkg,
                label = label,
                isSystem = entry.isSystem,
                iconDataUrl = icon,
            )
            val existing = deduped[pkg]
            if (existing == null) {
                deduped[pkg] = normalized
            } else {
                // Prefer non-system flag, richer label, and non-null icon when merging sources.
                deduped[pkg] = InstalledAppEntry(
                    packageName = pkg,
                    label = if (existing.label == pkg && normalized.label != pkg) normalized.label else existing.label,
                    isSystem = existing.isSystem && normalized.isSystem,
                    iconDataUrl = existing.iconDataUrl ?: normalized.iconDataUrl,
                )
            }
        }
        return deduped.values
            .sortedWith(
                compareBy<InstalledAppEntry>(
                    { it.isSystem },
                    { it.label.lowercase(Locale.ROOT) },
                    { it.packageName.lowercase(Locale.ROOT) },
                ),
            )
            .take(MAX_INSTALLED_APPS)
    }

    /**
     * Classify whether an installed package should be grouped under system apps.
     *
     * A package carrying `FLAG_SYSTEM` stays classified as a system app UNLESS it is
     * BOTH `FLAG_UPDATED_SYSTEM_APP` AND has a user-visible launcher intent (e.g. Chrome,
     * Gmail, YouTube). Non-launchable updated system components such as `com.android.webview`
     * remain classified `isSystem = true`.
     */
    fun isSystemApp(flags: Int, hasLaunchIntent: Boolean): Boolean {
        val isSystem = (flags and ApplicationInfo.FLAG_SYSTEM) != 0
        if (!isSystem) return false
        val isUpdatedSystem = (flags and ApplicationInfo.FLAG_UPDATED_SYSTEM_APP) != 0
        return !(isUpdatedSystem && hasLaunchIntent)
    }
}

internal object NativeInstalledApps {
    private const val ICON_SIZE_PX = 48
    private const val CACHE_TTL_MS = 15_000L

    private val cacheLock = Any()
    private var cachedAtMs: Long = 0L
    private var cachedPayloadJson: String? = null

    fun listInstalledAppsJson(context: Context, forceRefresh: Boolean = false): String {
        val now = SystemClock.elapsedRealtime()
        if (!forceRefresh) {
            synchronized(cacheLock) {
                val cached = cachedPayloadJson
                if (cached != null && now - cachedAtMs in 0..CACHE_TTL_MS) {
                    return cached
                }
            }
        }

        val appContext = context.applicationContext
        val pm = appContext.packageManager
        val ownPackage = appContext.packageName
        val appInfosByPackage = LinkedHashMap<String, ApplicationInfo>()
        val launcherPackages = HashSet<String>()

        // 1. Launcher-visible apps (accessible on Android 11–16 via <queries> MAIN+LAUNCHER).
        runCatching {
            val launcherIntent = Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_LAUNCHER)
            val resolved = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                pm.queryIntentActivities(
                    launcherIntent,
                    PackageManager.ResolveInfoFlags.of(0L),
                )
            } else {
                @Suppress("DEPRECATION")
                pm.queryIntentActivities(launcherIntent, 0)
            }
            for (info in resolved) {
                val appInfo = info.activityInfo?.applicationInfo ?: continue
                val pkg = appInfo.packageName?.trim().orEmpty()
                if (pkg.isNotEmpty() && pkg != ownPackage) {
                    launcherPackages.add(pkg)
                    appInfosByPackage.putIfAbsent(pkg, appInfo)
                }
            }
        }

        // 2. Visible installed applications (includes browser intents & platform-visible packages).
        runCatching {
            val installed = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                pm.getInstalledApplications(PackageManager.ApplicationInfoFlags.of(0L))
            } else {
                @Suppress("DEPRECATION")
                pm.getInstalledApplications(0)
            }
            for (appInfo in installed) {
                val pkg = appInfo.packageName?.trim().orEmpty()
                if (pkg.isNotEmpty() && pkg != ownPackage) {
                    appInfosByPackage.putIfAbsent(pkg, appInfo)
                }
            }
        }

        // Build lightweight entries without icons first, sort & cap, then render icons only for
        // the bounded final list so icon rendering stays fast and memory-safe.
        val rawEntries = appInfosByPackage.values.map { appInfo ->
            val pkg = appInfo.packageName
            val label = runCatching { pm.getApplicationLabel(appInfo).toString() }
                .getOrNull()
                ?.trim()
                ?.takeIf { it.isNotEmpty() }
                ?: pkg
            val isUpdatedSystem =
                (appInfo.flags and ApplicationInfo.FLAG_SYSTEM) != 0 &&
                    (appInfo.flags and ApplicationInfo.FLAG_UPDATED_SYSTEM_APP) != 0
            val hasLaunchIntent = pkg in launcherPackages || (
                isUpdatedSystem &&
                    runCatching { pm.getLaunchIntentForPackage(pkg) != null }.getOrDefault(false)
            )
            InstalledAppEntry(
                packageName = pkg,
                label = label,
                isSystem = NativeInstalledAppsPolicy.isSystemApp(appInfo.flags, hasLaunchIntent),
                iconDataUrl = null,
            )
        }
        val sorted = NativeInstalledAppsPolicy.normalizeAndSort(rawEntries, ownPackage)

        val appsArray = JSONArray()
        for (entry in sorted) {
            val appInfo = appInfosByPackage[entry.packageName]
            val iconDataUrl = if (appInfo != null) {
                NativeInstalledAppsPolicy.sanitizeIconDataUrl(renderIconDataUrl(pm, appInfo))
            } else {
                null
            }
            appsArray.put(
                JSONObject().apply {
                    put("packageName", entry.packageName)
                    put("label", entry.label)
                    put("isSystem", entry.isSystem)
                    if (iconDataUrl != null) {
                        put("iconDataUrl", iconDataUrl)
                    } else {
                        put("iconDataUrl", JSONObject.NULL)
                    }
                },
            )
        }

        val payload = JSONObject().put("apps", appsArray).toString()
        synchronized(cacheLock) {
            cachedAtMs = SystemClock.elapsedRealtime()
            cachedPayloadJson = payload
        }
        return payload
    }

    private fun renderIconDataUrl(pm: PackageManager, appInfo: ApplicationInfo): String? {
        return runCatching {
            val drawable = pm.getApplicationIcon(appInfo)
            drawableToDataUrl(drawable)
        }.getOrNull()
    }

    private fun drawableToDataUrl(drawable: Drawable): String? {
        var createdBitmap: Bitmap? = null
        var scaledBitmap: Bitmap? = null
        return try {
            val targetBitmap = if (drawable is BitmapDrawable && drawable.bitmap != null && !drawable.bitmap.isRecycled) {
                val src = drawable.bitmap
                if (src.width == ICON_SIZE_PX && src.height == ICON_SIZE_PX) {
                    src
                } else {
                    Bitmap.createScaledBitmap(src, ICON_SIZE_PX, ICON_SIZE_PX, true).also {
                        if (it !== src) scaledBitmap = it
                    }
                }
            } else {
                Bitmap.createBitmap(ICON_SIZE_PX, ICON_SIZE_PX, Bitmap.Config.ARGB_8888).also { bmp ->
                    createdBitmap = bmp
                    val canvas = Canvas(bmp)
                    drawable.setBounds(0, 0, ICON_SIZE_PX, ICON_SIZE_PX)
                    drawable.draw(canvas)
                }
            }

            val stream = ByteArrayOutputStream(2048)
            val (mime, compressed) = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                "image/webp" to targetBitmap.compress(Bitmap.CompressFormat.WEBP_LOSSY, 80, stream)
            } else {
                "image/png" to targetBitmap.compress(Bitmap.CompressFormat.PNG, 90, stream)
            }
            if (!compressed) return null
            val bytes = stream.toByteArray()
            if (bytes.isEmpty() || bytes.size > 20 * 1024) return null
            "data:$mime;base64,${Base64.encodeToString(bytes, Base64.NO_WRAP)}"
        } finally {
            createdBitmap?.recycle()
            scaledBitmap?.recycle()
        }
    }
}
