package org.zerodenet.znetsink.nativeio

import android.app.Activity
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.graphics.Color
import android.graphics.drawable.ColorDrawable
import android.graphics.drawable.LayerDrawable
import android.net.Uri
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import android.view.Gravity
import android.view.WindowManager
import androidx.core.view.WindowCompat
import app.tauri.plugin.JSObject
import org.json.JSONObject

/**
 * Android client-side system integration for boot auto-start, battery optimization settings,
 * OEM-specific (e.g. MIUI 12.5) power/autostart deep links, and theme-synced system bars.
 * Persists user preference in SharedPreferences and reconciles against OS ComponentName/PowerManager state.
 */
object NativeSystemIntegration {
    private const val PREFS_NAME = "znet_mobile_system_integration"
    private const val KEY_AUTO_START_ENABLED = "auto_start_enabled"
    private const val KEY_SYSTEM_BAR_DARK = "system_bar_dark"
    private const val KEY_SYSTEM_BAR_COLOR = "system_bar_color"
    private const val KEY_SYSTEM_NAV_BAR_COLOR = "system_nav_bar_color"
    private const val BOOT_RECEIVER_CLASS = "org.zerodenet.znetsink.BootCompletedReceiver"

    private const val MIUI_POWERKEEPER_PKG = "com.miui.powerkeeper"
    private const val MIUI_POWERKEEPER_ACTIVITY = "com.miui.powerkeeper.ui.HiddenAppsConfigActivity"
    private const val MIUI_SECURITY_PKG = "com.miui.securitycenter"
    private const val MIUI_AUTOSTART_ACTIVITY = "com.miui.permcenter.autostart.AutoStartManagementActivity"

    private const val TARGET_OEM = "oem"
    private const val TARGET_SYSTEM_BATTERY = "system_battery"
    private const val TARGET_APP_DETAILS = "app_details"

    private val HEX_BAR_COLOR_REGEX = Regex("^#[0-9A-Fa-f]{6}$")
    private const val DEFAULT_LIGHT_STATUS_COLOR = "#F2F2F7"
    private const val DEFAULT_LIGHT_NAV_COLOR = "#FFFFFF"
    private const val DEFAULT_DARK_NAV_COLOR = "#151518"
    internal const val DEFAULT_LIGHT_STATUS_COLOR_INT: Int = 0xFFF2F2F7.toInt()
    internal const val DEFAULT_LIGHT_NAV_COLOR_INT: Int = 0xFFFFFFFF.toInt()
    internal const val DEFAULT_DARK_NAV_COLOR_INT: Int = 0xFF151518.toInt()

    @Volatile
    private var systemBarDark: Boolean = false

    @Volatile
    private var systemBarColor: Int = DEFAULT_LIGHT_STATUS_COLOR_INT

    @Volatile
    private var systemNavBarColor: Int = DEFAULT_LIGHT_NAV_COLOR_INT

    @Volatile
    private var bottomSystemBarInsetPx: Int = 0

    @Volatile
    private var systemBarLoadedFromPrefs: Boolean = false

    fun isValidHexBarColor(barColor: String): Boolean = HEX_BAR_COLOR_REGEX.matches(barColor)

    /**
     * API 24-25 cannot switch system navigation bar icons to dark (`isAppearanceLightNavigationBars`
     * requires API 26+). Keep a dark navigation bar background below API 26 when in light themes so
     * the permanent light navigation icons remain legible while the status bar still uses the theme color.
     */
    internal fun resolveEffectiveNavBarColor(
        dark: Boolean,
        requestedNavColor: Int,
        sdkInt: Int = Build.VERSION.SDK_INT,
    ): Int {
        if (!dark && sdkInt < Build.VERSION_CODES.O) {
            return DEFAULT_DARK_NAV_COLOR_INT
        }
        return requestedNavColor
    }

    fun isSystemNightMode(context: Context): Boolean =
        (context.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
            Configuration.UI_MODE_NIGHT_YES

    fun updateBottomSystemBarInset(activity: Activity, bottomInsetPx: Int) {
        val clamped = bottomInsetPx.coerceAtLeast(0)
        if (bottomSystemBarInsetPx == clamped) return
        bottomSystemBarInsetPx = clamped
        applyCurrentSystemBarStyle(activity)
    }

    fun applyCurrentSystemBarStyle(activity: Activity) {
        val window = activity.window ?: return
        if (!systemBarLoadedFromPrefs) {
            systemBarLoadedFromPrefs = true
            try {
                val prefs = activity.applicationContext
                    .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                val savedColor = prefs.getString(KEY_SYSTEM_BAR_COLOR, null)
                if (savedColor != null && isValidHexBarColor(savedColor)) {
                    val savedDark = prefs.getBoolean(KEY_SYSTEM_BAR_DARK, false)
                    systemBarDark = savedDark
                    systemBarColor = Color.parseColor(savedColor)
                    val savedNavColor = prefs.getString(KEY_SYSTEM_NAV_BAR_COLOR, null)
                    val fallbackNavHex = if (savedDark) DEFAULT_DARK_NAV_COLOR else DEFAULT_LIGHT_NAV_COLOR
                    systemNavBarColor = Color.parseColor(
                        if (savedNavColor != null && isValidHexBarColor(savedNavColor)) savedNavColor else fallbackNavHex,
                    )
                }
            } catch (_: Exception) {
                // Fall back to default light bar style if SharedPreferences cannot be read.
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        val dark = systemBarDark
        val statusColor = systemBarColor
        val navColor = resolveEffectiveNavBarColor(dark, systemNavBarColor)
        val navInset = bottomSystemBarInsetPx
        if (navInset > 0 && statusColor != navColor) {
            val background = LayerDrawable(arrayOf(ColorDrawable(statusColor), ColorDrawable(navColor)))
            background.setLayerGravity(1, Gravity.BOTTOM)
            background.setLayerHeight(1, navInset)
            window.setBackgroundDrawable(background)
        } else {
            window.setBackgroundDrawable(ColorDrawable(statusColor))
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            @Suppress("DEPRECATION")
            window.statusBarColor = statusColor
            @Suppress("DEPRECATION")
            window.navigationBarColor = navColor
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            @Suppress("DEPRECATION")
            window.navigationBarDividerColor = Color.TRANSPARENT
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            window.isStatusBarContrastEnforced = false
            window.isNavigationBarContrastEnforced = false
        }
        WindowCompat.getInsetsController(window, window.decorView).apply {
            isAppearanceLightStatusBars = !dark
            isAppearanceLightNavigationBars = !dark
        }
    }

    fun setSystemBarStyle(
        activity: Activity,
        dark: Boolean,
        barColor: String,
        navBarColor: String? = null,
    ) {
        val effectiveNavBarColor = navBarColor ?: barColor
        require(isValidHexBarColor(barColor)) { "invalid-bar-color" }
        require(isValidHexBarColor(effectiveNavBarColor)) { "invalid-nav-bar-color" }
        val parsedStatusColor = Color.parseColor(barColor)
        val parsedNavColor = Color.parseColor(effectiveNavBarColor)
        systemBarDark = dark
        systemBarColor = parsedStatusColor
        systemNavBarColor = parsedNavColor
        systemBarLoadedFromPrefs = true
        try {
            activity.applicationContext
                .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                .edit()
                .putBoolean(KEY_SYSTEM_BAR_DARK, dark)
                .putString(KEY_SYSTEM_BAR_COLOR, barColor)
                .putString(KEY_SYSTEM_NAV_BAR_COLOR, effectiveNavBarColor)
                .apply()
        } catch (_: Exception) {
            // Keep runtime style applied even if preference persistence is unavailable.
        }
        applyCurrentSystemBarStyle(activity)
    }

    private fun bootReceiverComponent(context: Context): ComponentName =
        ComponentName(context.packageName, BOOT_RECEIVER_CLASS)

    private fun readSystemProperty(key: String): String =
        try {
            val clazz = Class.forName("android.os.SystemProperties")
            val method = clazz.getMethod("get", String::class.java, String::class.java)
            (method.invoke(null, key, "") as? String).orEmpty().trim()
        } catch (_: Exception) {
            ""
        }

    private fun isMiuiDevice(): Boolean =
        Build.MANUFACTURER.equals("Xiaomi", ignoreCase = true) ||
            Build.BRAND.equals("Xiaomi", ignoreCase = true) ||
            Build.BRAND.equals("Redmi", ignoreCase = true) ||
            Build.BRAND.equals("POCO", ignoreCase = true) ||
            readSystemProperty("ro.miui.ui.version.name").isNotEmpty()

    private fun miuiBatterySettingsIntent(context: Context): Intent {
        val label = try {
            context.applicationInfo.loadLabel(context.packageManager)?.toString()?.takeIf { it.isNotBlank() }
        } catch (_: Exception) {
            null
        } ?: "ZNet Sink"
        return Intent()
            .setComponent(ComponentName(MIUI_POWERKEEPER_PKG, MIUI_POWERKEEPER_ACTIVITY))
            .putExtra("package_name", context.packageName)
            .putExtra("package_label", label)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    }

    private fun miuiAutoStartSettingsIntent(): Intent =
        Intent()
            .setComponent(ComponentName(MIUI_SECURITY_PKG, MIUI_AUTOSTART_ACTIVITY))
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    private fun appDetailsIntent(context: Context): Intent =
        Intent(
            Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
            Uri.fromParts("package", context.packageName, null),
        ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

    private fun canLaunchActivity(context: Context, intent: Intent): Boolean =
        try {
            val pm = context.packageManager
            val matches = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                pm.queryIntentActivities(intent, PackageManager.ResolveInfoFlags.of(0))
            } else {
                @Suppress("DEPRECATION")
                pm.queryIntentActivities(intent, 0)
            }
            matches.any { info ->
                val activityInfo = info.activityInfo ?: return@any false
                if (!activityInfo.enabled || !activityInfo.exported) {
                    return@any false
                }
                if (activityInfo.applicationInfo?.enabled == false) {
                    return@any false
                }
                val requiredPermission = activityInfo.permission
                requiredPermission.isNullOrEmpty() ||
                    context.checkSelfPermission(requiredPermission) == PackageManager.PERMISSION_GRANTED
            }
        } catch (_: Exception) {
            false
        }

    private fun isAutoStartEnabled(context: Context): Boolean {
        val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        if (!prefs.getBoolean(KEY_AUTO_START_ENABLED, false)) {
            return false
        }
        return try {
            context.packageManager.getComponentEnabledSetting(bootReceiverComponent(context)) ==
                PackageManager.COMPONENT_ENABLED_STATE_ENABLED
        } catch (_: Exception) {
            false
        }
    }

    private fun isBatteryOptimizationSupported(context: Context): Boolean =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.M &&
            context.getSystemService(Context.POWER_SERVICE) is PowerManager

    private fun isIgnoringBatteryOptimizations(context: Context): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return false
        val powerManager = context.getSystemService(Context.POWER_SERVICE) as? PowerManager
            ?: return false
        return try {
            powerManager.isIgnoringBatteryOptimizations(context.packageName)
        } catch (_: Exception) {
            false
        }
    }

    fun readStatus(context: Context): JSObject {
        val appContext = context.applicationContext
        val batterySupported = isBatteryOptimizationSupported(appContext)
        val miui = isMiuiDevice()
        val oemAutoStartSupported = miui && canLaunchActivity(appContext, miuiAutoStartSettingsIntent())
        val oemBatterySupported = miui && canLaunchActivity(appContext, miuiBatterySettingsIntent(appContext))
        val oemLabel: String? = if (miui && (oemAutoStartSupported || oemBatterySupported)) "MIUI" else null
        return JSObject().apply {
            put("autoStartSupported", true)
            put("autoStartEnabled", isAutoStartEnabled(appContext))
            put("autoStartBackgroundLaunchRestricted", Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q)
            put("batteryOptimizationSupported", batterySupported)
            put("ignoringBatteryOptimizations", batterySupported && isIgnoringBatteryOptimizations(appContext))
            put("oemAutoStartSettingsSupported", oemAutoStartSupported)
            put("oemBatterySettingsSupported", oemBatterySupported)
            if (oemLabel != null) put("oemLabel", oemLabel) else put("oemLabel", JSONObject.NULL)
            put("systemDarkMode", isSystemNightMode(appContext))
        }
    }

    fun setAutoStartEnabled(context: Context, enabled: Boolean): JSObject {
        val appContext = context.applicationContext
        val component = bootReceiverComponent(appContext)
        val prefs = appContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val previousPref = prefs.getBoolean(KEY_AUTO_START_ENABLED, false)
        val previousComponentState = appContext.packageManager.getComponentEnabledSetting(component)
        val newState = if (enabled) {
            PackageManager.COMPONENT_ENABLED_STATE_ENABLED
        } else {
            PackageManager.COMPONENT_ENABLED_STATE_DISABLED
        }
        appContext.packageManager.setComponentEnabledSetting(
            component,
            newState,
            PackageManager.DONT_KILL_APP,
        )
        val persisted = try {
            prefs.edit().putBoolean(KEY_AUTO_START_ENABLED, enabled).commit()
        } catch (err: Exception) {
            try {
                appContext.packageManager.setComponentEnabledSetting(
                    component,
                    previousComponentState,
                    PackageManager.DONT_KILL_APP,
                )
            } catch (_: Exception) {
                // Best-effort rollback of component state after preference write failure.
            }
            throw err
        }
        if (!persisted) {
            try {
                appContext.packageManager.setComponentEnabledSetting(
                    component,
                    previousComponentState,
                    PackageManager.DONT_KILL_APP,
                )
            } catch (_: Exception) {
                // Best-effort rollback of component state after preference write failure.
            }
            error("auto-start-persist-failed")
        }
        val effective = isAutoStartEnabled(appContext)
        if (effective != enabled) {
            try {
                appContext.packageManager.setComponentEnabledSetting(
                    component,
                    previousComponentState,
                    PackageManager.DONT_KILL_APP,
                )
                prefs.edit().putBoolean(KEY_AUTO_START_ENABLED, previousPref).commit()
            } catch (_: Exception) {
                // Best-effort rollback on verification mismatch.
            }
            error("auto-start-state-mismatch")
        }
        return JSObject().apply { put("enabled", effective) }
    }

    fun openBatteryOptimizationSettings(activity: Activity): JSObject {
        val appContext = activity.applicationContext
        val ignoring = isIgnoringBatteryOptimizations(appContext)
        val candidates = buildList {
            if (isMiuiDevice()) {
                val miuiIntent = miuiBatterySettingsIntent(appContext)
                if (canLaunchActivity(appContext, miuiIntent)) {
                    add(TARGET_OEM to miuiIntent)
                }
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                add(
                    TARGET_SYSTEM_BATTERY to Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                )
            }
            add(TARGET_APP_DETAILS to appDetailsIntent(appContext))
        }

        for ((target, intent) in candidates) {
            try {
                activity.startActivity(intent)
                return JSObject().apply {
                    put("opened", true)
                    put("ignoring", ignoring)
                    put("target", target)
                }
            } catch (_: Exception) {
                // Fall through to the next system settings screen.
            }
        }
        error("battery-settings-unavailable")
    }

    fun openOemBatterySettings(activity: Activity): JSObject {
        val appContext = activity.applicationContext
        val ignoring = isIgnoringBatteryOptimizations(appContext)
        val candidates = buildList {
            if (isMiuiDevice()) {
                val miuiIntent = miuiBatterySettingsIntent(appContext)
                if (canLaunchActivity(appContext, miuiIntent)) {
                    add(TARGET_OEM to miuiIntent)
                }
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                add(
                    TARGET_SYSTEM_BATTERY to Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                )
            }
            add(TARGET_APP_DETAILS to appDetailsIntent(appContext))
        }

        for ((target, intent) in candidates) {
            try {
                activity.startActivity(intent)
                return JSObject().apply {
                    put("opened", true)
                    put("ignoring", ignoring)
                    put("target", target)
                }
            } catch (_: Exception) {
                // Fall through to standard settings screen.
            }
        }
        error("oem-battery-settings-unavailable")
    }

    fun openAutoStartSettings(activity: Activity): JSObject {
        val appContext = activity.applicationContext
        val candidates = buildList {
            if (isMiuiDevice()) {
                val miuiIntent = miuiAutoStartSettingsIntent()
                if (canLaunchActivity(appContext, miuiIntent)) {
                    add(TARGET_OEM to miuiIntent)
                }
            }
            add(TARGET_APP_DETAILS to appDetailsIntent(appContext))
        }

        for ((target, intent) in candidates) {
            try {
                activity.startActivity(intent)
                return JSObject().apply {
                    put("opened", true)
                    put("target", target)
                }
            } catch (_: Exception) {
                // Fall through to application details settings.
            }
        }
        error("auto-start-settings-unavailable")
    }
}
