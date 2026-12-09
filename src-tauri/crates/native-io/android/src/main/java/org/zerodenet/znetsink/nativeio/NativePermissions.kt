package org.zerodenet.znetsink.nativeio

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.app.ActivityCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.content.ContextCompat
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

/**
 * Pure JVM-testable runtime permission state machine shared by [NativePermissions].
 *
 * Enforces the core rule:
 * - Never report denied before requesting the OS runtime permission.
 * - Distinguish `prompt`, `granted`, `denied` (can ask again), and `permanently_denied`
 *   (requires navigating to Android system settings).
 */
object NativePermissionPolicy {
    const val PERMISSION_CAMERA = "camera"
    const val PERMISSION_NOTIFICATIONS = "notifications"

    const val STATUS_GRANTED = "granted"
    const val STATUS_PROMPT = "prompt"
    const val STATUS_DENIED = "denied"
    const val STATUS_PERMANENTLY_DENIED = "permanently_denied"

    const val TARGET_APP_DETAILS = "app_details"
    const val TARGET_NOTIFICATIONS = "notifications"
    const val TARGET_UNKNOWN_SOURCES = "unknown_sources"

    data class PermissionSpec(
        val key: String,
        val manifestPermission: String,
        val minRuntimeSdk: Int,
    )

    data class PermissionDecision(
        val permission: String,
        val status: String,
        val canAskAgain: Boolean,
        val reason: String? = null,
    )

    private val SUPPORTED: Map<String, PermissionSpec> = mapOf(
        PERMISSION_CAMERA to PermissionSpec(
            key = PERMISSION_CAMERA,
            manifestPermission = Manifest.permission.CAMERA,
            minRuntimeSdk = Build.VERSION_CODES.M,
        ),
        PERMISSION_NOTIFICATIONS to PermissionSpec(
            key = PERMISSION_NOTIFICATIONS,
            manifestPermission = "android.permission.POST_NOTIFICATIONS",
            minRuntimeSdk = Build.VERSION_CODES.TIRAMISU,
        ),
    )

    val SUPPORTED_SETTINGS_TARGETS: Set<String> = setOf(
        TARGET_APP_DETAILS,
        TARGET_NOTIFICATIONS,
        TARGET_UNKNOWN_SOURCES,
    )

    fun resolve(permission: String?): PermissionSpec? =
        permission?.trim()?.lowercase()?.let { SUPPORTED[it] }

    fun resolveSettingsTarget(target: String?): String? {
        if (target == null) return TARGET_APP_DETAILS
        val normalized = target.trim().lowercase()
        return normalized.takeIf { it in SUPPORTED_SETTINGS_TARGETS }
    }

    /**
     * Evaluate current status without triggering a system permission prompt.
     */
    fun evaluateCheck(
        spec: PermissionSpec,
        sdkInt: Int,
        isRuntimeGranted: Boolean,
        shouldShowRationale: Boolean,
        hasRequestedBefore: Boolean,
        notificationsEnabled: Boolean = true,
    ): PermissionDecision {
        if (sdkInt < spec.minRuntimeSdk) {
            if (spec.key == PERMISSION_NOTIFICATIONS && !notificationsEnabled) {
                return PermissionDecision(
                    permission = spec.key,
                    status = STATUS_PERMANENTLY_DENIED,
                    canAskAgain = false,
                    reason = "notifications-disabled-in-settings",
                )
            }
            return PermissionDecision(
                permission = spec.key,
                status = STATUS_GRANTED,
                canAskAgain = false,
            )
        }

        if (isRuntimeGranted) {
            return PermissionDecision(
                permission = spec.key,
                status = STATUS_GRANTED,
                canAskAgain = false,
            )
        }

        if (shouldShowRationale) {
            return PermissionDecision(
                permission = spec.key,
                status = STATUS_DENIED,
                canAskAgain = true,
            )
        }

        if (hasRequestedBefore) {
            return PermissionDecision(
                permission = spec.key,
                status = STATUS_PERMANENTLY_DENIED,
                canAskAgain = false,
            )
        }

        return PermissionDecision(
            permission = spec.key,
            status = STATUS_PROMPT,
            canAskAgain = true,
        )
    }

    /**
     * Evaluate the outcome immediately after the OS delivers a runtime permission callback.
     */
    fun evaluateAfterRequest(
        spec: PermissionSpec,
        granted: Boolean,
        shouldShowRationale: Boolean,
    ): PermissionDecision {
        if (granted) {
            return PermissionDecision(
                permission = spec.key,
                status = STATUS_GRANTED,
                canAskAgain = false,
            )
        }
        if (shouldShowRationale) {
            return PermissionDecision(
                permission = spec.key,
                status = STATUS_DENIED,
                canAskAgain = true,
            )
        }
        return PermissionDecision(
            permission = spec.key,
            status = STATUS_PERMANENTLY_DENIED,
            canAskAgain = false,
        )
    }
}

/**
 * Android Activity-bound runtime permission manager and system settings opener.
 *
 * Registers its own `ActivityResultLauncher<String>` on `ComponentActivity.activityResultRegistry`
 * so runtime permission dialogs never collide with Tauri's single-slot `startActivityForResult`
 * or `NativeIoPlugin`'s VPN consent launcher.
 */
class NativePermissions(private val activity: Activity) {
    private class PendingRequest(
        val invoke: Invoke,
        val spec: NativePermissionPolicy.PermissionSpec,
    ) {
        val completed = AtomicBoolean(false)
        @Volatile var timeoutTask: ScheduledFuture<*>? = null
    }

    private val pendingRequest = AtomicReference<PendingRequest?>(null)
    private val disposed = AtomicBoolean(false)
    @Volatile
    private var permissionLauncher: ActivityResultLauncher<String>? = null

    companion object {
        private const val LAUNCHER_KEY = "znet_native_runtime_permission"
        private const val PREFS_NAME = "znet_runtime_permissions"
        private const val KEY_REQUESTED_PREFIX = "requested_"
        private const val REQUEST_TIMEOUT_SECONDS = 60L
    }

    fun register(hostActivity: Activity) {
        if (disposed.get()) return
        if (hostActivity is ComponentActivity && permissionLauncher == null) {
            permissionLauncher = hostActivity.activityResultRegistry.register(
                LAUNCHER_KEY,
                ActivityResultContracts.RequestPermission(),
            ) { granted ->
                handlePermissionResult(granted)
            }
        }
    }

    fun dispose() {
        disposed.set(true)
        permissionLauncher?.let { launcher ->
            permissionLauncher = null
            runCatching { launcher.unregister() }
        }
        pendingRequest.get()?.let { pending ->
            finishPending(
                pending,
                NativePermissionPolicy.PermissionDecision(
                    permission = pending.spec.key,
                    status = NativePermissionPolicy.STATUS_DENIED,
                    canAskAgain = true,
                    reason = "activity-recreated",
                ),
            )
        }
    }

    fun checkCommand(invoke: Invoke) {
        val raw = invoke.getArgs()
        val permissionArg = raw.opt("permission") as? String
        if (raw.keys().asSequence().any { it != "permission" } || permissionArg == null) {
            invoke.reject("invalid-permission-check-request")
            return
        }
        val spec = NativePermissionPolicy.resolve(permissionArg)
        if (spec == null) {
            invoke.reject("unsupported-runtime-permission")
            return
        }
        if (disposed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.reject("activity-unavailable")
            return
        }
        activity.runOnUiThread {
            if (disposed.get() || activity.isFinishing || activity.isDestroyed) {
                invoke.reject("activity-unavailable")
                return@runOnUiThread
            }
            val decision = evaluateCurrentState(spec)
            invoke.resolve(decision.toJsObject())
        }
    }

    fun requestCommand(invoke: Invoke) {
        val raw = invoke.getArgs()
        val permissionArg = raw.opt("permission") as? String
        if (raw.keys().asSequence().any { it != "permission" } || permissionArg == null) {
            invoke.reject("invalid-permission-request")
            return
        }
        val spec = NativePermissionPolicy.resolve(permissionArg)
        if (spec == null) {
            invoke.reject("unsupported-runtime-permission")
            return
        }
        if (disposed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.reject("activity-unavailable")
            return
        }

        activity.runOnUiThread {
            if (disposed.get() || activity.isFinishing || activity.isDestroyed) {
                invoke.reject("activity-unavailable")
                return@runOnUiThread
            }

            val current = evaluateCurrentState(spec)
            if (current.status == NativePermissionPolicy.STATUS_GRANTED) {
                invoke.resolve(current.toJsObject())
                return@runOnUiThread
            }

            // Below minRuntimeSdk (e.g. POST_NOTIFICATIONS on Android <= 12), no runtime dialog exists.
            if (Build.VERSION.SDK_INT < spec.minRuntimeSdk) {
                invoke.resolve(current.toJsObject())
                return@runOnUiThread
            }

            val launcher = permissionLauncher
            if (launcher == null) {
                invoke.reject("permission-launcher-unavailable")
                return@runOnUiThread
            }

            val pending = PendingRequest(invoke, spec)
            if (!pendingRequest.compareAndSet(null, pending)) {
                invoke.resolve(
                    NativePermissionPolicy.PermissionDecision(
                        permission = spec.key,
                        status = current.status,
                        canAskAgain = current.canAskAgain,
                        reason = "permission-request-busy",
                    ).toJsObject(),
                )
                return@runOnUiThread
            }

            pending.timeoutTask = ShareFiles.scheduler.schedule(
                {
                    finishPending(
                        pending,
                        NativePermissionPolicy.PermissionDecision(
                            permission = spec.key,
                            status = NativePermissionPolicy.STATUS_DENIED,
                            canAskAgain = true,
                            reason = "permission-request-timeout",
                        ),
                    )
                },
                REQUEST_TIMEOUT_SECONDS,
                TimeUnit.SECONDS,
            )

            markRequested(spec.key)
            try {
                launcher.launch(spec.manifestPermission)
            } catch (_: Exception) {
                finishPending(
                    pending,
                    NativePermissionPolicy.PermissionDecision(
                        permission = spec.key,
                        status = NativePermissionPolicy.STATUS_DENIED,
                        canAskAgain = true,
                        reason = "permission-launch-failed",
                    ),
                )
            }
        }
    }

    fun openSettingsCommand(invoke: Invoke) {
        val raw = invoke.getArgs()
        if (raw.keys().asSequence().any { it != "target" }) {
            invoke.reject("invalid-open-settings-request")
            return
        }
        val targetArg = if (raw.has("target") && !raw.isNull("target")) {
            raw.opt("target") as? String ?: run {
                invoke.reject("invalid-open-settings-request")
                return
            }
        } else {
            null
        }
        val resolvedTarget = NativePermissionPolicy.resolveSettingsTarget(targetArg)
        if (resolvedTarget == null) {
            invoke.reject("invalid-open-settings-target")
            return
        }
        if (disposed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.reject("activity-unavailable")
            return
        }

        activity.runOnUiThread {
            if (disposed.get() || activity.isFinishing || activity.isDestroyed) {
                invoke.reject("activity-unavailable")
                return@runOnUiThread
            }
            val appDetailsIntent = Intent(
                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                Uri.fromParts("package", activity.packageName, null),
            ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

            val candidates: List<Pair<String, Intent>> = when (resolvedTarget) {
                NativePermissionPolicy.TARGET_NOTIFICATIONS -> buildList {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        add(
                            NativePermissionPolicy.TARGET_NOTIFICATIONS to Intent(
                                Settings.ACTION_APP_NOTIFICATION_SETTINGS,
                            )
                                .putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
                                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                        )
                    }
                    add(NativePermissionPolicy.TARGET_APP_DETAILS to appDetailsIntent)
                }
                NativePermissionPolicy.TARGET_UNKNOWN_SOURCES -> buildList {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        add(
                            NativePermissionPolicy.TARGET_UNKNOWN_SOURCES to Intent(
                                Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                                Uri.parse("package:${activity.packageName}"),
                            ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                        )
                    } else {
                        add(
                            NativePermissionPolicy.TARGET_UNKNOWN_SOURCES to Intent(
                                Settings.ACTION_SECURITY_SETTINGS,
                            ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                        )
                    }
                    add(NativePermissionPolicy.TARGET_APP_DETAILS to appDetailsIntent)
                }
                else -> listOf(NativePermissionPolicy.TARGET_APP_DETAILS to appDetailsIntent)
            }

            for ((actualTarget, intent) in candidates) {
                try {
                    activity.startActivity(intent)
                    invoke.resolve(
                        JSObject()
                            .put("opened", true)
                            .put("target", actualTarget),
                    )
                    return@runOnUiThread
                } catch (_: Exception) {
                    // Fall through to the next settings destination.
                }
            }
            invoke.reject("app-settings-unavailable")
        }
    }

    private fun handlePermissionResult(granted: Boolean) {
        val pending = pendingRequest.get() ?: return
        val shouldShowRationale = if (granted) {
            false
        } else {
            try {
                ActivityCompat.shouldShowRequestPermissionRationale(
                    activity,
                    pending.spec.manifestPermission,
                )
            } catch (_: Exception) {
                false
            }
        }
        val decision = NativePermissionPolicy.evaluateAfterRequest(
            spec = pending.spec,
            granted = granted,
            shouldShowRationale = shouldShowRationale,
        )
        finishPending(pending, decision)
    }

    private fun finishPending(
        pending: PendingRequest,
        decision: NativePermissionPolicy.PermissionDecision,
    ) {
        if (!pending.completed.compareAndSet(false, true)) return
        pending.timeoutTask?.cancel(false)
        pendingRequest.compareAndSet(pending, null)
        pending.invoke.resolve(decision.toJsObject())
    }

    private fun evaluateCurrentState(
        spec: NativePermissionPolicy.PermissionSpec,
    ): NativePermissionPolicy.PermissionDecision {
        val sdkInt = Build.VERSION.SDK_INT
        val isGranted = if (sdkInt < spec.minRuntimeSdk) {
            true
        } else {
            ContextCompat.checkSelfPermission(
                activity.applicationContext,
                spec.manifestPermission,
            ) == PackageManager.PERMISSION_GRANTED
        }
        val shouldShowRationale = if (sdkInt < spec.minRuntimeSdk || isGranted) {
            false
        } else {
            try {
                ActivityCompat.shouldShowRequestPermissionRationale(
                    activity,
                    spec.manifestPermission,
                )
            } catch (_: Exception) {
                false
            }
        }
        val notificationsEnabled = if (spec.key == NativePermissionPolicy.PERMISSION_NOTIFICATIONS) {
            try {
                NotificationManagerCompat.from(activity.applicationContext).areNotificationsEnabled()
            } catch (_: Exception) {
                true
            }
        } else {
            true
        }
        return NativePermissionPolicy.evaluateCheck(
            spec = spec,
            sdkInt = sdkInt,
            isRuntimeGranted = isGranted,
            shouldShowRationale = shouldShowRationale,
            hasRequestedBefore = hasRequestedBefore(spec.key),
            notificationsEnabled = notificationsEnabled,
        )
    }

    private fun hasRequestedBefore(key: String): Boolean =
        try {
            activity.applicationContext
                .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                .getBoolean("$KEY_REQUESTED_PREFIX$key", false)
        } catch (_: Exception) {
            false
        }

    private fun markRequested(key: String) {
        try {
            activity.applicationContext
                .getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
                .edit()
                .putBoolean("$KEY_REQUESTED_PREFIX$key", true)
                .apply()
        } catch (_: Exception) {
            // Best-effort tracking; ActivityCompat rationale check still operates.
        }
    }

    private fun NativePermissionPolicy.PermissionDecision.toJsObject(): JSObject = JSObject().apply {
        put("permission", permission)
        put("status", status)
        put("canAskAgain", canAskAgain)
        if (reason != null) put("reason", reason)
    }
}
