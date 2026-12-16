package org.zerodenet.znetsink.nativeio

import android.app.Activity
import android.app.PendingIntent
import android.content.ClipData
import android.content.Intent
import android.net.Uri
import android.net.VpnService
import android.os.Build
import android.util.Base64
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.activity.result.ActivityResult
import androidx.activity.result.ActivityResultLauncher
import androidx.activity.result.contract.ActivityResultContracts
import androidx.appcompat.app.AppCompatActivity
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import org.json.JSONException
import java.util.UUID
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets

@InvokeArg
class NativeIoArgs {
    var operationId: String = ""
    var purpose: String = ""
    var maximumBytes: Long = 0
    var fileName: String? = null
    var mimeType: String = "application/json"
    var payloadBase64: String? = null
    var credentialsAcknowledged: Boolean = false
}

/** Rust-only local plugin. Rust deliberately registers no JavaScript invoke handler. */
@TauriPlugin
class NativeIoPlugin(private val activity: Activity) : Plugin(activity) {
    private val permissions by lazy { NativePermissions(activity) }

    @Command
    fun readClipboardText(invoke: Invoke) = NativeClipboard.readCommand(activity, destroyed, invoke)

    @Command
    fun writeClipboardText(invoke: Invoke) = NativeClipboard.writeCommand(activity, destroyed, invoke)

    @Command
    fun checkRuntimePermission(invoke: Invoke) = permissions.checkCommand(invoke)

    @Command
    fun requestRuntimePermission(invoke: Invoke) = permissions.requestCommand(invoke)

    @Command
    fun openAppSettings(invoke: Invoke) = permissions.openSettingsCommand(invoke)

    @Command
    fun appUpdate(invoke: Invoke) = NativeAppUpdates.command(activity, invoke)

    @Command
    fun listInstalledApps(invoke: Invoke) {
        val raw = invoke.getArgs()
        val hasForceRefresh = raw.has("forceRefresh") && !raw.isNull("forceRefresh")
        val forceRefreshValue = if (hasForceRefresh) raw.opt("forceRefresh") else false
        if (destroyed.get() ||
            raw.keys().asSequence().any { it != "forceRefresh" } ||
            forceRefreshValue !is Boolean
        ) {
            invoke.reject("invalid-installed-apps-request")
            return
        }
        try {
            worker.execute {
                try {
                    check(!destroyed.get())
                    val payload = NativeInstalledApps.listInstalledAppsJson(
                        activity.applicationContext,
                        forceRefresh = forceRefreshValue,
                    )
                    invoke.resolve(JSObject(payload))
                } catch (_: Exception) {
                    invoke.reject("installed-apps-unavailable")
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("installed-apps-unavailable")
        }
    }

    @Command
    fun getMobileSystemIntegrationStatus(invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get()) {
            invoke.reject("invalid-system-integration-request")
            return
        }
        try {
            worker.execute {
                try {
                    check(!destroyed.get())
                    invoke.resolve(NativeSystemIntegration.readStatus(activity.applicationContext))
                } catch (_: Exception) {
                    invoke.reject("system-integration-status-unavailable")
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("system-integration-status-unavailable")
        }
    }

    @Command
    fun setAutoStartEnabled(invoke: Invoke) {
        val raw = invoke.getArgs()
        if (raw.keys().asSequence().any { it != "enabled" } || raw.opt("enabled") !is Boolean || destroyed.get()) {
            invoke.reject("invalid-auto-start-request")
            return
        }
        val enabled = raw.getBoolean("enabled")
        try {
            worker.execute {
                try {
                    check(!destroyed.get())
                    invoke.resolve(NativeSystemIntegration.setAutoStartEnabled(activity.applicationContext, enabled))
                } catch (_: Exception) {
                    invoke.reject("auto-start-update-failed")
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("auto-start-update-failed")
        }
    }

    @Command
    fun openBatteryOptimizationSettings(invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.reject("battery-settings-unavailable")
            return
        }
        activity.runOnUiThread {
            if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
                invoke.reject("battery-settings-unavailable")
                return@runOnUiThread
            }
            try {
                invoke.resolve(NativeSystemIntegration.openBatteryOptimizationSettings(activity))
            } catch (_: Exception) {
                invoke.reject("battery-settings-unavailable")
            }
        }
    }

    @Command
    fun openOemBatterySettings(invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.reject("oem-battery-settings-unavailable")
            return
        }
        activity.runOnUiThread {
            if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
                invoke.reject("oem-battery-settings-unavailable")
                return@runOnUiThread
            }
            try {
                invoke.resolve(NativeSystemIntegration.openOemBatterySettings(activity))
            } catch (_: Exception) {
                invoke.reject("oem-battery-settings-unavailable")
            }
        }
    }

    @Command
    fun openAutoStartSettings(invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.reject("auto-start-settings-unavailable")
            return
        }
        activity.runOnUiThread {
            if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
                invoke.reject("auto-start-settings-unavailable")
                return@runOnUiThread
            }
            try {
                invoke.resolve(NativeSystemIntegration.openAutoStartSettings(activity))
            } catch (_: Exception) {
                invoke.reject("auto-start-settings-unavailable")
            }
        }
    }

    @Command
    fun setSystemBarStyle(invoke: Invoke) {
        val raw = invoke.getArgs()
        val allowed = setOf("dark", "barColor", "navBarColor")
        val dark = raw.opt("dark")
        val barColor = raw.opt("barColor")
        val hasNavBarColor = raw.has("navBarColor") && !raw.isNull("navBarColor")
        val navBarColor = if (hasNavBarColor) raw.opt("navBarColor") else null
        val navBarColorValid = !hasNavBarColor ||
            (navBarColor is String && NativeSystemIntegration.isValidHexBarColor(navBarColor))
        if (raw.keys().asSequence().any { it !in allowed } ||
            dark !is Boolean ||
            barColor !is String ||
            !NativeSystemIntegration.isValidHexBarColor(barColor) ||
            !navBarColorValid ||
            destroyed.get() ||
            activity.isFinishing ||
            activity.isDestroyed
        ) {
            invoke.reject("invalid-system-bar-style-request")
            return
        }
        val resolvedNavBarColor = navBarColor as? String
        activity.runOnUiThread {
            if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
                invoke.reject("system-bar-style-unavailable")
                return@runOnUiThread
            }
            try {
                NativeSystemIntegration.setSystemBarStyle(activity, dark, barColor, resolvedNavBarColor)
                invoke.resolve(JSObject().put("applied", true))
            } catch (_: Exception) {
                invoke.reject("system-bar-style-unavailable")
            }
        }
    }
    private class Operation(val invoke: Invoke, val args: NativeIoArgs, val action: String) {
        val completed = AtomicBoolean(false)
        val awaitingSystemResult = AtomicBoolean(false)
        var payload: ByteArray? = null
        var shareToken: String? = null
        var selectionIntent: PendingIntent? = null
        var selectionTimeout: ScheduledFuture<*>? = null
    }
    private val active = AtomicReference<Operation?>(null)
    private enum class VpnPrepareMode {
        TUN,
        SYSTEM_PROXY,
    }
    private class PendingVpnPrepare(
        val invoke: Invoke,
        val spec: NativeVpnPolicy.VpnStartSpec,
        val mode: VpnPrepareMode = VpnPrepareMode.TUN,
    ) {
        val completed = AtomicBoolean(false)
        @Volatile var timeoutTask: ScheduledFuture<*>? = null
        @Volatile var resumeReconcileTask: ScheduledFuture<*>? = null
    }
    private val pendingVpnPrepare = AtomicReference<PendingVpnPrepare?>(null)
    private val vpnConsentState = NativeVpnPolicy.VpnConsentStateMachine()
    // Dedicated ActivityResultLauncher registered directly on ComponentActivity's
    // ActivityResultRegistry so VPN consent is completely decoupled from Tauri's
    // single-slot `PluginManager.startActivityForResult(...)` used by file IO.
    @Volatile
    private var vpnPrepareLauncher: ActivityResultLauncher<Intent>? = null
    @Volatile
    private var activityLifecycleObserver: DefaultLifecycleObserver? = null
    // Fallback mutual-exclusion guard ONLY used if `activity` is not a ComponentActivity
    // and VPN consent must share Tauri's single-slot `startActivityForResult(...)`.
    private val sharedTauriActivityResultInFlight = AtomicBoolean(false)
    private val worker = Executors.newSingleThreadExecutor()
    private val destroyed = AtomicBoolean(false)
    private val vpnCommandWorkers = NativeVpnPolicy.VpnCommandWorkers(destroyed)
    private val vpnWorker = vpnCommandWorkers.control
    private val readingLicenses = AtomicBoolean(false)

    companion object {
        private const val VPN_PREPARE_LAUNCHER_KEY = "znet_vpn_prepare_consent"
    }

    private fun cancelPendingVpnPrepare(
        pending: PendingVpnPrepare,
        reason: String,
        message: String? = null,
        clearDialogGuard: Boolean = false,
    ) {
        if (!pending.completed.compareAndSet(false, true)) return
        pending.timeoutTask?.cancel(false)
        pending.resumeReconcileTask?.cancel(false)
        pendingVpnPrepare.compareAndSet(pending, null)
        vpnConsentState.cancel(pending.invoke.id, clearDialogGuard = clearDialogGuard)
        val payload = JSObject().put("ok", false).put("reason", reason)
        if (message != null) payload.put("message", message)
        pending.invoke.resolve(payload)
    }

    private fun ensureVpnPrepareLauncherRegistered(): ActivityResultLauncher<Intent>? {
        val existing = vpnPrepareLauncher
        if (existing != null) return existing
        val componentActivity = activity as? ComponentActivity ?: return null
        val registered = componentActivity.activityResultRegistry.register(
            VPN_PREPARE_LAUNCHER_KEY,
            ActivityResultContracts.StartActivityForResult(),
        ) { result ->
            handleVpnPrepareActivityResult(result)
        }
        vpnPrepareLauncher = registered
        return registered
    }

    private fun schedulePostResumeConsentReconcile(requestId: Long) {
        val pending = pendingVpnPrepare.get() ?: return
        if (pending.invoke.id != requestId || pending.completed.get()) return
        pending.resumeReconcileTask?.cancel(false)
        pending.resumeReconcileTask = ShareFiles.scheduler.schedule(
            {
                activity.runOnUiThread {
                    if (destroyed.get() || activity.isFinishing || activity.isDestroyed) return@runOnUiThread
                    val current = pendingVpnPrepare.get() ?: return@runOnUiThread
                    if (current.invoke.id != requestId || current.completed.get()) return@runOnUiThread
                    val alreadyPrepared = try {
                        VpnService.prepare(activity) == null
                    } catch (_: Exception) {
                        false
                    }
                    val outcome = vpnConsentState.reconcileAfterResume(requestId, alreadyPrepared)
                    if (outcome == NativeVpnPolicy.VpnConsentOutcome.IGNORED) return@runOnUiThread
                    if (!current.completed.compareAndSet(false, true)) return@runOnUiThread
                    current.timeoutTask?.cancel(false)
                    current.resumeReconcileTask?.cancel(false)
                    pendingVpnPrepare.compareAndSet(current, null)
                    when (outcome) {
                        NativeVpnPolicy.VpnConsentOutcome.GRANTED -> {
                            when (current.mode) {
                                VpnPrepareMode.TUN -> launchVpnStart(current.invoke, current.spec)
                                VpnPrepareMode.SYSTEM_PROXY -> launchSystemProxyEnable(current.invoke, current.spec)
                            }
                        }
                        NativeVpnPolicy.VpnConsentOutcome.CANCELLED -> {
                            current.invoke.resolve(
                                JSObject()
                                    .put("ok", false)
                                    .put("reason", "vpn-not-authorized")
                                    .put("message", NativeVpnPolicy.VPN_NOT_AUTHORIZED_MESSAGE),
                            )
                        }
                        else -> Unit
                    }
                }
            },
            NativeVpnPolicy.VPN_PREPARE_RESUME_RECONCILE_MS,
            TimeUnit.MILLISECONDS,
        )
    }

    @Command
    fun vpnCoreVersion(invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get()) {
            invoke.reject("invalid-vpn-version-request")
            return
        }
        try {
            vpnWorker.execute {
                val available = NativeVpnRuntime.isAvailable()
                val version = NativeVpnRuntime.safeCoreVersion()
                invoke.resolve(JSObject().apply {
                    put("available", available)
                    if (version != null) put("version", version)
                })
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("vpn-version-unavailable")
        }
    }

    @Command
    fun launchTraceSnapshot(invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get()) {
            invoke.reject("invalid-launch-trace-request")
            return
        }
        try {
            val payload = NativeLaunchTrace.snapshotJson()
            invoke.resolve(JSObject(payload.toString()))
        } catch (_: Exception) {
            invoke.reject("launch-trace-unavailable")
        }
    }

    @Command
    fun vpnSnapshot(invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get()) {
            invoke.reject("invalid-vpn-snapshot-request")
            return
        }
        try {
            vpnWorker.execute {
                try {
                    val snapshot = ZNetVpnService.snapshotJson(activity.applicationContext)
                    invoke.resolve(JSObject(snapshot.toString()))
                } catch (_: Exception) {
                    invoke.reject("vpn-snapshot-unavailable")
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("vpn-snapshot-unavailable")
        }
    }

    @Command
    fun vpnStartProxy(invoke: Invoke) {
        if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "activity-unavailable"))
            return
        }
        val spec = try {
            parseVpnStartArgs(invoke.getArgs())
        } catch (error: IllegalArgumentException) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put(
                        "reason",
                        NativeVpnPolicy.sanitizeVpnStartReason(
                            error.message,
                            "invalid-vpn-start-request",
                        ),
                    ),
            )
            return
        } catch (_: Exception) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "invalid-vpn-start-request"))
            return
        }

        val planValidation = NativeVpnPolicy.buildBuilderPlan(spec, Build.VERSION.SDK_INT)
        if (planValidation.isFailure) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put(
                        "reason",
                        NativeVpnPolicy.sanitizeVpnStartReason(
                            planValidation.exceptionOrNull()?.message,
                            "invalid-vpn-spec",
                        ),
                    ),
            )
            return
        }

        if (!NativeVpnRuntime.isAvailable()) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", "bundled-kernel-unavailable")
                    .put("message", "内置 Zero Core 动态库不可用"),
            )
            return
        }

        try {
            vpnWorker.execute {
                val outcome = ZNetVpnService.requestStartProxy(activity, spec)
                val response = JSObject().apply {
                    put("ok", outcome.ok)
                    if (outcome.reason != null) put("reason", outcome.reason)
                    if (outcome.message != null) put("message", outcome.message)
                    if (outcome.failureStage != null) {
                        put("failureStage", NativeVpnPolicy.sanitizeFailureStage(outcome.failureStage))
                    }
                    if (outcome.failureStageMs != null && outcome.failureStageMs in 0..86_400_000L) {
                        put("failureStageMs", outcome.failureStageMs)
                    }
                    if (outcome.rawReceipt != null) {
                        try {
                            val parsed = org.json.JSONObject(outcome.rawReceipt)
                            val keys = parsed.keys()
                            while (keys.hasNext()) {
                                val key = keys.next()
                                if (key != "ok") put(key, parsed.get(key))
                            }
                        } catch (_: Exception) {
                            put("rawReceipt", outcome.rawReceipt)
                        }
                    }
                }
                invoke.resolve(response)
            }
        } catch (_: RejectedExecutionException) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "activity-recreated"))
        }
    }

    @Command
    fun vpnPrepareAndStart(invoke: Invoke) {
        if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "activity-unavailable"))
            return
        }
        val spec = try {
            parseVpnStartArgs(invoke.getArgs())
        } catch (error: IllegalArgumentException) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put(
                        "reason",
                        NativeVpnPolicy.sanitizeVpnStartReason(
                            error.message,
                            "invalid-vpn-start-request",
                        ),
                    ),
            )
            return
        } catch (_: Exception) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "invalid-vpn-start-request"))
            return
        }

        val planValidation = NativeVpnPolicy.buildBuilderPlan(spec, Build.VERSION.SDK_INT)
        if (planValidation.isFailure) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put(
                        "reason",
                        NativeVpnPolicy.sanitizeVpnStartReason(
                            planValidation.exceptionOrNull()?.message,
                            "invalid-vpn-spec",
                        ),
                    ),
            )
            return
        }

        if (!NativeVpnRuntime.isAvailable()) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", "bundled-kernel-unavailable")
                    .put("message", "内置 Zero Core 动态库不可用"),
            )
            return
        }

        val prepareIntent = try {
            VpnService.prepare(activity)
        } catch (_: Exception) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", "vpn-prepare-unavailable")
                    .put("message", "当前系统不支持 VPN 授权"),
            )
            return
        }

        if (prepareIntent != null) {
            requestVpnConsentDialog(invoke, spec, prepareIntent, VpnPrepareMode.TUN)
            return
        }

        // System already granted VPN permission; bypass ActivityResult and clear any stale guard.
        vpnConsentState.clearStaleDialogGuardIfIdle()
        launchVpnStart(invoke, spec)
    }

    @Command
    fun vpnEnableSystemProxy(invoke: Invoke) {
        if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "activity-unavailable"))
            return
        }
        if (!NativeVpnPolicy.isSystemProxySupported(Build.VERSION.SDK_INT)) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", "system-proxy-unsupported")
                    .put("message", "系统代理需要 Android 10 及以上版本"),
            )
            return
        }
        val spec = try {
            parseVpnStartArgs(invoke.getArgs())
        } catch (error: IllegalArgumentException) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put(
                        "reason",
                        NativeVpnPolicy.sanitizeVpnStartReason(
                            error.message,
                            "invalid-vpn-start-request",
                        ),
                    ),
            )
            return
        } catch (_: Exception) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "invalid-vpn-start-request"))
            return
        }

        val planValidation = NativeVpnPolicy.buildBuilderPlan(spec, Build.VERSION.SDK_INT)
        if (planValidation.isFailure) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put(
                        "reason",
                        NativeVpnPolicy.sanitizeVpnStartReason(
                            planValidation.exceptionOrNull()?.message,
                            "invalid-vpn-spec",
                        ),
                    ),
            )
            return
        }

        if (!NativeVpnRuntime.isAvailable()) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", "bundled-kernel-unavailable")
                    .put("message", "内置 Zero Core 动态库不可用"),
            )
            return
        }

        val prepareIntent = try {
            VpnService.prepare(activity)
        } catch (_: Exception) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", "vpn-prepare-unavailable")
                    .put("message", "当前系统不支持 VPN 授权"),
            )
            return
        }

        if (prepareIntent != null) {
            requestVpnConsentDialog(invoke, spec, prepareIntent, VpnPrepareMode.SYSTEM_PROXY)
            return
        }

        // System already granted VPN permission; bypass ActivityResult and clear any stale guard.
        vpnConsentState.clearStaleDialogGuardIfIdle()
        launchSystemProxyEnable(invoke, spec)
    }

    @Command
    fun vpnDisableSystemProxy(invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get()) {
            invoke.reject("invalid-vpn-stop-request")
            return
        }
        pendingVpnPrepare.get()?.takeIf { it.mode == VpnPrepareMode.SYSTEM_PROXY }?.let { pending ->
            cancelPendingVpnPrepare(
                pending,
                "vpn-prepare-cancelled",
                "已取消 VPN 授权",
            )
        }
        try {
            vpnWorker.execute {
                val raw = ZNetVpnService.requestDisableSystemProxy(activity.applicationContext)
                try {
                    invoke.resolve(JSObject(raw))
                } catch (_: Exception) {
                    invoke.resolve(JSObject().put("ok", false).put("stopped", false).put("wasRunning", false))
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("vpn-stop-unavailable")
        }
    }

    private fun requestVpnConsentDialog(
        invoke: Invoke,
        spec: NativeVpnPolicy.VpnStartSpec,
        prepareIntent: Intent,
        mode: VpnPrepareMode,
    ) {
        val rejectReason = vpnConsentState.begin(invoke.id)
        if (rejectReason != null) {
            val message = if (rejectReason == "vpn-prepare-dialog-still-active") {
                "系统 VPN 授权对话框仍在等待处理，请先完成或关闭系统弹窗后再重试"
            } else {
                "已有 VPN 授权弹窗等待确认"
            }
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", rejectReason)
                    .put("message", message),
            )
            return
        }
        val pending = PendingVpnPrepare(invoke, spec, mode)
        if (!pendingVpnPrepare.compareAndSet(null, pending)) {
            vpnConsentState.abortLaunch(invoke.id)
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", "vpn-prepare-busy")
                    .put("message", "已有 VPN 授权弹窗等待确认"),
            )
            return
        }
        pending.timeoutTask = ShareFiles.scheduler.schedule(
            {
                if (vpnConsentState.onHardTimeout(pending.invoke.id) == NativeVpnPolicy.VpnConsentOutcome.TIMED_OUT) {
                    cancelPendingVpnPrepare(
                        pending,
                        "vpn-prepare-timeout",
                        "等待系统 VPN 授权超时，请重新点击开启",
                    )
                }
            },
            NativeVpnPolicy.VPN_PREPARE_HARD_TIMEOUT_SECONDS,
            TimeUnit.SECONDS,
        )
        activity.runOnUiThread {
            if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
                vpnConsentState.abortLaunch(pending.invoke.id)
                cancelPendingVpnPrepare(pending, "activity-unavailable", clearDialogGuard = true)
                return@runOnUiThread
            }
            if (pending.completed.get()) {
                vpnConsentState.abortLaunch(pending.invoke.id)
                return@runOnUiThread
            }
            val dedicatedLauncher = ensureVpnPrepareLauncherRegistered()
            val usingFallbackSlot = dedicatedLauncher == null
            if (usingFallbackSlot && !sharedTauriActivityResultInFlight.compareAndSet(false, true)) {
                vpnConsentState.abortLaunch(pending.invoke.id)
                cancelPendingVpnPrepare(
                    pending,
                    "vpn-prepare-busy",
                    "当前有其他系统对话框正在等待处理，请完成后重试",
                    clearDialogGuard = true,
                )
                return@runOnUiThread
            }
            try {
                if (dedicatedLauncher != null) {
                    dedicatedLauncher.launch(prepareIntent)
                } else {
                    startActivityForResult(invoke, prepareIntent, "vpnPrepareResult")
                }
            } catch (_: Exception) {
                if (usingFallbackSlot) sharedTauriActivityResultInFlight.set(false)
                vpnConsentState.abortLaunch(pending.invoke.id)
                cancelPendingVpnPrepare(
                    pending,
                    "vpn-prepare-launch-failed",
                    "无法拉起系统 VPN 授权对话框",
                    clearDialogGuard = true,
                )
            }
        }
    }

    private fun handleVpnPrepareActivityResult(
        result: ActivityResult,
        expectedInvokeId: Long? = null,
    ) {
        val (matchedId, outcome) = vpnConsentState.onActivityResult(
            resultOk = result.resultCode == Activity.RESULT_OK,
            expectedRequestId = expectedInvokeId,
        )
        if (outcome == NativeVpnPolicy.VpnConsentOutcome.IGNORED || matchedId == null) return
        val pending = pendingVpnPrepare.get() ?: return
        if (pending.invoke.id != matchedId) return
        if (!pending.completed.compareAndSet(false, true)) return
        pending.timeoutTask?.cancel(false)
        pending.resumeReconcileTask?.cancel(false)
        pendingVpnPrepare.compareAndSet(pending, null)
        if (destroyed.get()) {
            pending.invoke.resolve(JSObject().put("ok", false).put("reason", "activity-recreated"))
            return
        }
        if (outcome != NativeVpnPolicy.VpnConsentOutcome.GRANTED) {
            pending.invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", "vpn-not-authorized")
                    .put("message", NativeVpnPolicy.VPN_NOT_AUTHORIZED_MESSAGE),
            )
            return
        }
        when (pending.mode) {
            VpnPrepareMode.TUN -> launchVpnStart(pending.invoke, pending.spec)
            VpnPrepareMode.SYSTEM_PROXY -> launchSystemProxyEnable(pending.invoke, pending.spec)
        }
    }

    private fun launchSystemProxyEnable(invoke: Invoke, spec: NativeVpnPolicy.VpnStartSpec) {
        try {
            vpnWorker.execute {
                val outcome = ZNetVpnService.requestEnableSystemProxy(activity.applicationContext, spec)
                val response = JSObject().apply {
                    put("ok", outcome.ok)
                    if (outcome.reason != null) put("reason", outcome.reason)
                    if (outcome.message != null) put("message", outcome.message)
                    if (outcome.failureStage != null) {
                        put("failureStage", NativeVpnPolicy.sanitizeFailureStage(outcome.failureStage))
                    }
                    if (outcome.failureStageMs != null && outcome.failureStageMs in 0..86_400_000L) {
                        put("failureStageMs", outcome.failureStageMs)
                    }
                    if (outcome.rawReceipt != null) {
                        try {
                            val parsed = org.json.JSONObject(outcome.rawReceipt)
                            val keys = parsed.keys()
                            while (keys.hasNext()) {
                                val key = keys.next()
                                if (key != "ok") put(key, parsed.get(key))
                            }
                        } catch (_: Exception) {
                            put("rawReceipt", outcome.rawReceipt)
                        }
                    }
                }
                invoke.resolve(response)
            }
        } catch (_: RejectedExecutionException) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "activity-recreated"))
        }
    }

    @ActivityCallback
    fun vpnPrepareResult(invoke: Invoke, result: ActivityResult) {
        sharedTauriActivityResultInFlight.set(false)
        handleVpnPrepareActivityResult(result, expectedInvokeId = invoke.id)
    }

    private fun launchVpnStart(invoke: Invoke, spec: NativeVpnPolicy.VpnStartSpec) {
        try {
            vpnWorker.execute {
                val outcome = ZNetVpnService.requestStart(activity.applicationContext, spec)
                val response = JSObject().apply {
                    put("ok", outcome.ok)
                    if (outcome.reason != null) put("reason", outcome.reason)
                    if (outcome.message != null) put("message", outcome.message)
                    if (outcome.failureStage != null) {
                        put("failureStage", NativeVpnPolicy.sanitizeFailureStage(outcome.failureStage))
                    }
                    if (outcome.failureStageMs != null && outcome.failureStageMs in 0..86_400_000L) {
                        put("failureStageMs", outcome.failureStageMs)
                    }
                    if (outcome.rawReceipt != null) {
                        try {
                            val parsed = org.json.JSONObject(outcome.rawReceipt)
                            val keys = parsed.keys()
                            while (keys.hasNext()) {
                                val key = keys.next()
                                if (key != "ok") put(key, parsed.get(key))
                            }
                        } catch (_: Exception) {
                            put("rawReceipt", outcome.rawReceipt)
                        }
                    }
                }
                invoke.resolve(response)
            }
        } catch (_: RejectedExecutionException) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "activity-recreated"))
        }
    }

    @Command
    fun vpnDetachTun(invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get()) {
            invoke.reject("invalid-vpn-stop-request")
            return
        }
        pendingVpnPrepare.get()?.let { pending ->
            cancelPendingVpnPrepare(
                pending,
                "vpn-prepare-cancelled",
                "VPN 授权请求已被关闭操作取消",
            )
        }
        try {
            vpnWorker.execute {
                val raw = ZNetVpnService.requestDetachTun(activity.applicationContext)
                try {
                    invoke.resolve(JSObject(raw))
                } catch (_: Exception) {
                    invoke.resolve(JSObject().put("ok", false).put("stopped", false).put("wasRunning", false))
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("vpn-stop-unavailable")
        }
    }

    @Command
    fun vpnStop(invoke: Invoke) {
        val args = invoke.getArgs()
        val expectedInstance = args.opt("expectedCoreInstanceId") as? String
        val expectedRevision = args.opt("expectedConfigRevision") as? String
        val bound = args.length() != 0
        if (destroyed.get() || (bound &&
            (args.length() != 2 || expectedInstance.isNullOrBlank() || expectedRevision.isNullOrBlank()))) {
            invoke.reject("invalid-vpn-stop-request")
            return
        }
        if (!bound) pendingVpnPrepare.get()?.let { pending ->
            cancelPendingVpnPrepare(
                pending,
                "vpn-prepare-cancelled",
                "VPN 授权请求已被停止操作取消",
            )
        }
        try {
            vpnWorker.execute {
                val raw = if (bound) {
                    ZNetVpnService.requestStopExpected(expectedInstance!!, expectedRevision!!)
                } else {
                    ZNetVpnService.requestStop(activity.applicationContext)
                }
                try {
                    invoke.resolve(JSObject(raw))
                } catch (_: Exception) {
                    invoke.resolve(JSObject().put("ok", false).put("stopped", false).put("wasRunning", false))
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("vpn-stop-unavailable")
        }
    }

    @Command
    fun vpnQuery(invoke: Invoke) {
        val raw = invoke.getArgs()
        val requestJson = raw.opt("requestJson") as? String
        if (destroyed.get() ||
            raw.keys().asSequence().any { it != "requestJson" } ||
            requestJson.isNullOrBlank() ||
            requestJson.toByteArray(Charsets.UTF_8).size > NativeVpnPolicy.MAX_CONTROL_JSON_BYTES
        ) {
            invoke.reject("invalid-vpn-query-request")
            return
        }
        try {
            vpnWorker.execute {
                val responseJson = NativeVpnRuntime.safeQuery(requestJson)
                invoke.resolve(JSObject().put("responseJson", responseJson))
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("vpn-query-unavailable")
        }
    }

    @Command
    fun vpnCommand(invoke: Invoke) {
        val raw = invoke.getArgs()
        val requestJson = raw.opt("requestJson") as? String
        if (destroyed.get() ||
            raw.keys().asSequence().any { it != "requestJson" } ||
            requestJson.isNullOrBlank() ||
            requestJson.toByteArray(Charsets.UTF_8).size > NativeVpnPolicy.MAX_CONTROL_JSON_BYTES
        ) {
            invoke.reject("invalid-vpn-command-request")
            return
        }
        val method = try {
            JSObject(requestJson).opt("method") as? String
        } catch (_: JSONException) {
            // Let JNI return its existing invalid_argument envelope for malformed requests.
            null
        }
        vpnCommandWorkers.submit(method, { invoke.reject("vpn-command-unavailable") }) {
            val responseJson = NativeVpnRuntime.safeCommand(requestJson)
            invoke.resolve(JSObject().put("responseJson", responseJson))
        }
    }

    @Command
    fun vpnProbeStart(invoke: Invoke) {
        if (destroyed.get()) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "activity-unavailable"))
            return
        }
        val raw = invoke.getArgs()
        val allowed = setOf("profileId", "configJson")
        val profileId = (raw.opt("profileId") as? String)?.trim()
        val configJson = raw.opt("configJson") as? String
        if (raw.keys().asSequence().any { it !in allowed } ||
            profileId.isNullOrEmpty() ||
            profileId.length > 128 ||
            configJson.isNullOrEmpty() ||
            configJson.toByteArray(Charsets.UTF_8).size > NativeVpnPolicy.MAX_CONFIG_BYTES
        ) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "invalid-probe-start-request"))
            return
        }
        if (!NativeVpnRuntime.isAvailable()) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", "bundled-kernel-unavailable")
                    .put("message", "内置 Zero Core 动态库不可用"),
            )
            return
        }
        try {
            vpnWorker.execute {
                val rawReceipt = NativeVpnRuntime.safeProbeStart(activity, profileId, configJson)
                try {
                    invoke.resolve(JSObject(rawReceipt))
                } catch (_: Exception) {
                    invoke.resolve(JSObject().put("ok", false).put("error", "invalid-probe-start-receipt"))
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.resolve(JSObject().put("ok", false).put("reason", "activity-recreated"))
        }
    }

    @Command
    fun vpnProbeCommand(invoke: Invoke) {
        val raw = invoke.getArgs()
        val allowed = setOf("method", "paramsJson")
        val method = (raw.opt("method") as? String)?.trim()
        val paramsJson = raw.opt("paramsJson") as? String
        if (destroyed.get() ||
            raw.keys().asSequence().any { it !in allowed } ||
            method != NativeVpnPolicy.VPN_OUTBOUND_PROBE_METHOD ||
            paramsJson.isNullOrBlank() ||
            paramsJson.toByteArray(Charsets.UTF_8).size > NativeVpnPolicy.MAX_CONTROL_JSON_BYTES
        ) {
            invoke.reject("invalid-vpn-probe-command-request")
            return
        }
        vpnCommandWorkers.submit(method, { invoke.reject("vpn-probe-command-unavailable") }) {
            val responseJson = NativeVpnRuntime.safeProbeCommand(method, paramsJson)
            invoke.resolve(JSObject().put("responseJson", responseJson))
        }
    }

    @Command
    fun vpnProbeStop(invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get()) {
            invoke.reject("invalid-vpn-probe-stop-request")
            return
        }
        try {
            vpnWorker.execute {
                val rawReceipt = NativeVpnRuntime.safeProbeStop()
                try {
                    invoke.resolve(JSObject(rawReceipt))
                } catch (_: Exception) {
                    invoke.resolve(JSObject().put("ok", false).put("stopped", false).put("wasRunning", false))
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("vpn-probe-stop-unavailable")
        }
    }

    @Command
    fun vpnFetchStart(invoke: Invoke) {
        if (destroyed.get()) {
            invoke.resolve(JSObject().put("ok", false).put("error", "activity-unavailable"))
            return
        }
        val raw = invoke.getArgs()
        val allowed = setOf("profileId", "configJson", "ttlSeconds")
        val profileId = (raw.opt("profileId") as? String)?.trim()
        val configJson = raw.opt("configJson") as? String
        val ttlSeconds = (raw.opt("ttlSeconds") as? Number)?.toInt()
            ?: NativeVpnPolicy.DEFAULT_FETCH_TTL_SECONDS
        if (raw.keys().asSequence().any { it !in allowed } ||
            profileId.isNullOrEmpty() ||
            profileId.length > 128 ||
            configJson.isNullOrEmpty() ||
            configJson.toByteArray(Charsets.UTF_8).size > NativeVpnPolicy.MAX_CONFIG_BYTES ||
            ttlSeconds !in NativeVpnPolicy.MIN_FETCH_TTL_SECONDS..NativeVpnPolicy.MAX_FETCH_TTL_SECONDS
        ) {
            invoke.resolve(JSObject().put("ok", false).put("error", "invalid-fetch-start-request"))
            return
        }
        if (!NativeVpnRuntime.isAvailable()) {
            invoke.resolve(JSObject().put("ok", false).put("error", "bundled-kernel-unavailable"))
            return
        }
        try {
            vpnWorker.execute {
                val rawReceipt = NativeVpnRuntime.safeFetchStart(activity, profileId, configJson, ttlSeconds)
                try {
                    invoke.resolve(JSObject(rawReceipt))
                } catch (_: Exception) {
                    invoke.resolve(JSObject().put("ok", false).put("error", "invalid-fetch-start-receipt"))
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.resolve(JSObject().put("ok", false).put("error", "activity-recreated"))
        }
    }

    @Command
    fun vpnFetchStop(invoke: Invoke) {
        val raw = invoke.getArgs()
        val allowed = setOf("instance")
        val instance = (raw.opt("instance") as? String)?.trim()
        if (destroyed.get() ||
            raw.keys().asSequence().any { it !in allowed } ||
            instance.isNullOrEmpty() ||
            instance.length > 128
        ) {
            invoke.reject("invalid-vpn-fetch-stop-request")
            return
        }
        try {
            vpnWorker.execute {
                val rawReceipt = NativeVpnRuntime.safeFetchStop(instance)
                try {
                    invoke.resolve(JSObject(rawReceipt))
                } catch (_: Exception) {
                    invoke.resolve(
                        JSObject()
                            .put("ok", false)
                            .put("stopped", false)
                            .put("wasRunning", false)
                            .put("error", "invalid-fetch-stop-receipt"),
                    )
                }
            }
        } catch (_: RejectedExecutionException) {
            invoke.reject("vpn-fetch-stop-unavailable")
        }
    }

    private fun parseVpnStartArgs(raw: JSObject): NativeVpnPolicy.VpnStartSpec {
        val allowed = setOf(
            "profileId",
            "configJson",
            "tunMtu",
            "tunIpv4",
            "tunIpv6",
            "bypassMode",
            "bypassPackages",
            "sessionName",
            "dnsHijack",
            "dnsDisabled",
            "reloadConfig",
            "dnsServers",
            "httpProxyPort",
        )
        if (raw.keys().asSequence().any { it !in allowed }) {
            throw IllegalArgumentException("unexpected-vpn-start-field")
        }
        val profileId = (raw.opt("profileId") as? String)?.trim()
            ?: throw IllegalArgumentException("missing-profile-id")
        val configJson = (raw.opt("configJson") as? String)
            ?: throw IllegalArgumentException("missing-config-json")
        val tunMtu = when (val mtu = raw.opt("tunMtu")) {
            is Number -> mtu.toInt()
            null -> NativeVpnPolicy.DEFAULT_TUN_MTU
            else -> throw IllegalArgumentException("invalid-tun-mtu")
        }
        val tunIpv4 = (raw.opt("tunIpv4") as? String)?.takeIf { it.isNotBlank() }
            ?: NativeVpnPolicy.DEFAULT_TUN_IPV4
        val tunIpv6 = if (raw.has("tunIpv6") && !raw.isNull("tunIpv6")) {
            (raw.opt("tunIpv6") as? String)?.trim()?.takeIf { it.isNotEmpty() }
                ?: throw IllegalArgumentException("invalid-tun-ipv6")
        } else {
            null
        }
        val bypassMode = if (raw.has("bypassMode") && !raw.isNull("bypassMode")) {
            (raw.opt("bypassMode") as? String)?.trim()
                ?: throw IllegalArgumentException("invalid-bypass-mode")
        } else {
            "all"
        }
        val bypassPackages = mutableListOf<String>()
        if (raw.has("bypassPackages") && !raw.isNull("bypassPackages")) {
            val array = raw.optJSONArray("bypassPackages")
                ?: throw IllegalArgumentException("invalid-bypass-packages")
            if (array.length() > NativeVpnPolicy.MAX_BYPASS_PACKAGES) {
                throw IllegalArgumentException("invalid-bypass-packages")
            }
            for (index in 0 until array.length()) {
                val item = array.opt(index)
                if (item !is String) throw IllegalArgumentException("invalid-bypass-package-entry")
                bypassPackages.add(item)
            }
        }
        val sessionName = (raw.opt("sessionName") as? String)?.takeIf { it.isNotBlank() }
            ?: NativeVpnPolicy.DEFAULT_SESSION_NAME
        val dnsHijack = if (raw.has("dnsHijack") && !raw.isNull("dnsHijack")) {
            (raw.opt("dnsHijack") as? Boolean)
                ?: throw IllegalArgumentException("invalid-dns-hijack")
        } else {
            null
        }
        val dnsServers = mutableListOf<String>()
        if (raw.has("dnsServers") && !raw.isNull("dnsServers")) {
            val array = raw.optJSONArray("dnsServers")
                ?: throw IllegalArgumentException("invalid-dns-servers")
            for (index in 0 until array.length()) {
                val item = array.opt(index)
                if (item !is String) throw IllegalArgumentException("invalid-dns-server-entry")
                dnsServers.add(item)
            }
        }
        val httpProxyPort = if (raw.has("httpProxyPort") && !raw.isNull("httpProxyPort")) {
            when (val port = raw.opt("httpProxyPort")) {
                is Number -> port.toInt()
                else -> throw IllegalArgumentException("invalid-http-proxy-port")
            }
        } else {
            null
        }
        return NativeVpnPolicy.VpnStartSpec(
            profileId = profileId,
            configJson = configJson,
            tunMtu = tunMtu,
            tunIpv4 = tunIpv4,
            tunIpv6 = tunIpv6,
            bypassMode = bypassMode,
            bypassPackages = bypassPackages,
            sessionName = sessionName,
            dnsHijack = dnsHijack,
            dnsDisabled = raw.opt("dnsDisabled") as? Boolean ?: false,
            reloadConfig = raw.opt("reloadConfig") as? Boolean ?: false,
            dnsServers = dnsServers,
            httpProxyPort = httpProxyPort,
        )
    }

    override fun load(webView: WebView) {
        ensureVpnPrepareLauncherRegistered()
        if (activity is ComponentActivity && activityLifecycleObserver == null) {
            val observer = object : DefaultLifecycleObserver {
                override fun onPause(owner: LifecycleOwner) {
                    vpnConsentState.onActivityPaused()
                }

                override fun onResume(owner: LifecycleOwner) {
                    if (destroyed.get()) return
                    val pendingId = vpnConsentState.onActivityResumed()
                    if (pendingId != null) {
                        schedulePostResumeConsentReconcile(pendingId)
                    }
                }
            }
            activityLifecycleObserver = observer
            activity.lifecycle.addObserver(observer)
        }
        permissions.register(activity)
        NativeAppUpdates.resume(activity.applicationContext)
        cleanStaging()
    }

    override fun onResume() {
        if (!destroyed.get()) {
            val pendingId = vpnConsentState.onActivityResumed()
            if (pendingId != null) {
                schedulePostResumeConsentReconcile(pendingId)
            }
            NativeAppUpdates.resume(activity.applicationContext)
            cleanStaging()
        }
    }

    override fun onDestroy(activity: AppCompatActivity) {
        destroyed.set(true)
        permissions.dispose()
        activityLifecycleObserver?.let { observer ->
            activityLifecycleObserver = null
            runCatching { (this.activity as? ComponentActivity)?.lifecycle?.removeObserver(observer) }
        }
        vpnPrepareLauncher?.let { launcher ->
            vpnPrepareLauncher = null
            runCatching { launcher.unregister() }
        }
        active.get()?.let { finish(it, "result-unknown", "activity-recreated") }
        pendingVpnPrepare.get()?.let { pending ->
            cancelPendingVpnPrepare(pending, "activity-recreated", clearDialogGuard = true)
        }
        vpnConsentState.resetForDestroy()
        sharedTauriActivityResultInFlight.set(false)
        worker.shutdown()
        vpnCommandWorkers.shutdown()
        // Shared staging is retained until expiry; active ZNetVpnService outlives UI recreation.
    }

    private fun cleanStaging() {
        try {
            worker.execute {
                try { ShareFiles.cleanup(activity.applicationContext) }
                catch (_: Exception) { /* Provider still checks expiration before opening content. */ }
            }
        } catch (_: RejectedExecutionException) { /* Activity has already been destroyed. */ }
    }

    private fun work(operation: Operation, action: () -> Unit) {
        try { worker.execute(action) }
        catch (_: RejectedExecutionException) { finish(operation, "result-unknown", "activity-recreated") }
    }

    @Command
    fun pickRead(invoke: Invoke) = begin(invoke, "pickRead")

    @Command
    fun save(invoke: Invoke) = begin(invoke, "save")

    @Command
    fun share(invoke: Invoke) = begin(invoke, "share")

    /** Fixed packaged asset, reachable only through the Rust plugin handle. No path argument. */
    @Command
    fun readLicenseInventory(invoke: Invoke) {
        try {
            if (invoke.getArgs().length() != 0) {
                licenseResult(invoke, "invalid", "unexpected-license-arguments")
                return
            }
        } catch (_: Exception) {
            licenseResult(invoke, "invalid", "invalid-license-arguments")
            return
        }
        if (destroyed.get() || !readingLicenses.compareAndSet(false, true)) {
            licenseResult(invoke, "invalid", "native-license-reader-unavailable")
            return
        }
        try {
            worker.execute {
                try {
                    if (activity.assets.list("")?.contains("license-inventory.native.json") == false) {
                        licenseResult(invoke, "missing", "native-license-inventory-not-packaged")
                        return@execute
                    }
                    val bytes = activity.assets.open("license-inventory.native.json").use {
                        NativeIoPolicy.readBounded(it, 16 * 1024 * 1024L)
                    }
                    val content = StandardCharsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes)).toString()
                    val document = JSObject(content)
                    if (document.opt("schemaVersion") != 1 || document.optJSONObject("target")?.optString("platform") != "android" ||
                        document.optJSONObject("provenance") == null || document.optJSONArray("entries") == null ||
                        document.optJSONArray("texts") == null || document.optJSONArray("gaps") == null) {
                        licenseResult(invoke, "invalid", "invalid-native-license-inventory")
                    } else licenseResult(invoke, "available", content = content)
                } catch (_: java.io.FileNotFoundException) {
                    licenseResult(invoke, "missing", "native-license-inventory-not-packaged")
                } catch (_: Exception) {
                    licenseResult(invoke, "invalid", "invalid-native-license-inventory")
                } finally { readingLicenses.set(false) }
            }
        } catch (_: RejectedExecutionException) {
            readingLicenses.set(false)
            licenseResult(invoke, "invalid", "native-license-reader-unavailable")
        }
    }

    private fun licenseResult(invoke: Invoke, status: String, reason: String? = null, content: String? = null) {
        invoke.resolve(JSObject().apply {
            put("status", status)
            if (reason != null) put("reason", reason)
            if (content != null) put("content", content)
        })
    }

    private fun begin(invoke: Invoke, action: String) {
        var operationId = ""
        val args: NativeIoArgs
        try {
            val raw = invoke.getArgs()
            operationId = (raw.opt("operationId") as? String).orEmpty()
            val allowed = setOf("operationId", "purpose", "maximumBytes", "fileName", "mimeType", "payloadBase64", "credentialsAcknowledged")
            if (raw.keys().asSequence().any { it !in allowed } ||
                raw.opt("operationId") !is String || raw.opt("purpose") !is String ||
                (raw.has("mimeType") && raw.opt("mimeType") !is String) ||
                (raw.opt("maximumBytes") !is Int && raw.opt("maximumBytes") !is Long) ||
                (raw.has("fileName") && raw.opt("fileName") !is String) ||
                (raw.has("payloadBase64") && raw.opt("payloadBase64") !is String) ||
                (raw.has("credentialsAcknowledged") && raw.opt("credentialsAcknowledged") !is Boolean)) {
                respond(invoke, operationId, "failed", "invalid-arguments")
                return
            }
            args = invoke.parseArgs(NativeIoArgs::class.java)
        } catch (_: Exception) {
            respond(invoke, operationId, "failed", "invalid-arguments")
            return
        }
        val error = if (!NativeIoPolicy.validOperation(args.operationId)) "invalid-operation-id" else
            NativeIoPolicy.validate(action, args.purpose, args.maximumBytes, args.fileName, args.mimeType,
                args.payloadBase64, args.credentialsAcknowledged)
        if (error != null) {
            respond(invoke, args.operationId, "failed", error)
            return
        }
        if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
            respond(invoke, args.operationId, "failed", "activity-unavailable")
            return
        }
        val operation = Operation(invoke, args, action)
        if (!active.compareAndSet(null, operation)) {
            respond(invoke, args.operationId, "failed", "native-io-busy")
            return
        }
        work(operation) {
            try {
                if (action != "pickRead") {
                    val bytes = Base64.decode(args.payloadBase64, Base64.NO_WRAP)
                    if (bytes.size > args.maximumBytes) throw ByteBudgetExceeded()
                    operation.payload = bytes
                    // Do not retain both the encoded and decoded bodies while awaiting the user.
                    args.payloadBase64 = null
                }
                if (operation.completed.get()) return@work
                when (action) {
                    "pickRead" -> launch(operation, Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                        addCategory(Intent.CATEGORY_OPENABLE)
                        type = if (args.purpose in setOf("plugin-package-import", "plugin-visible-file-import")) "*/*" else args.mimeType
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    }, "pickReadResult")
                    "save" -> launch(operation, Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                        addCategory(Intent.CATEGORY_OPENABLE)
                        type = args.mimeType
                        putExtra(Intent.EXTRA_TITLE, args.fileName)
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION)
                    }, "saveResult")
                    "share" -> launchShare(operation)
                }
            } catch (_: ByteBudgetExceeded) {
                finish(operation, "failed", "byte-budget-exceeded")
            } catch (_: Exception) {
                finish(operation, "failed", "native-io-unavailable")
            }
        }
    }

    private fun launch(operation: Operation, intent: Intent, callback: String) {
        activity.runOnUiThread {
            if (operation.completed.get()) return@runOnUiThread
            val shareGuardWithFallbackVpn = vpnPrepareLauncher == null
            if (shareGuardWithFallbackVpn && !sharedTauriActivityResultInFlight.compareAndSet(false, true)) {
                finish(operation, "failed", "native-io-busy")
                return@runOnUiThread
            }
            try {
                operation.awaitingSystemResult.set(true)
                startActivityForResult(operation.invoke, intent, callback)
            } catch (_: Exception) {
                if (shareGuardWithFallbackVpn) sharedTauriActivityResultInFlight.set(false)
                operation.awaitingSystemResult.set(false)
                finish(operation, "failed", "system-picker-unavailable")
            }
        }
    }

    @ActivityCallback
    fun pickReadResult(invoke: Invoke, result: ActivityResult) {
        sharedTauriActivityResultInFlight.set(false)
        val operation = matching(invoke, "pickRead") ?: return
        operation.awaitingSystemResult.set(false)
        if (result.resultCode == Activity.RESULT_CANCELED) {
            result.data?.data?.let { releaseDocument(it) }
            finish(operation, "cancelled")
            return
        }
        val uri = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || uri == null || uri.scheme != "content") {
            uri?.let { releaseDocument(it) }
            finish(operation, "failed", "invalid-document-result")
            return
        }
        work(operation) {
            try {
                val bytes = activity.contentResolver.openInputStream(uri)?.use {
                    NativeIoPolicy.readBounded(it, operation.args.maximumBytes)
                } ?: throw java.io.FileNotFoundException()
                finish(operation, "read", bytes = bytes)
            } catch (_: ByteBudgetExceeded) { finish(operation, "failed", "byte-budget-exceeded") }
            catch (_: SecurityException) { finish(operation, "failed", "document-permission-denied") }
            catch (_: Exception) { finish(operation, "failed", "document-read-failed") }
            finally { releaseDocument(uri) }
        }
    }

    @ActivityCallback
    fun saveResult(invoke: Invoke, result: ActivityResult) {
        sharedTauriActivityResultInFlight.set(false)
        val operation = matching(invoke, "save") ?: return
        operation.awaitingSystemResult.set(false)
        if (result.resultCode == Activity.RESULT_CANCELED) {
            result.data?.data?.let { releaseDocument(it) }
            finish(operation, "cancelled")
            return
        }
        val uri = result.data?.data
        if (result.resultCode != Activity.RESULT_OK || uri == null || uri.scheme != "content") {
            uri?.let { releaseDocument(it) }
            finish(operation, "result-unknown", "invalid-document-result")
            return
        }
        work(operation) {
            try {
                val bytes = operation.payload ?: throw IllegalStateException()
                val stream = activity.contentResolver.openOutputStream(uri, "wt")
                    ?: throw java.io.FileNotFoundException()
                stream.use { it.write(bytes); it.flush() }
                try {
                    val reread = activity.contentResolver.openInputStream(uri)?.use {
                        NativeIoPolicy.readBounded(it, operation.args.maximumBytes)
                    }
                    if (reread != null && bytes.contentEquals(reread)) finish(operation, "saved")
                    else finish(operation, "result-unknown", "save-verification-unconfirmed")
                } catch (_: Exception) { finish(operation, "result-unknown", "save-verification-unconfirmed") }
            } catch (_: Exception) {
                // CREATE_DOCUMENT may already have created a file, even if opening its stream fails.
                finish(operation, "result-unknown", "document-write-unconfirmed")
            } finally { releaseDocument(uri) }
        }
    }

    private fun launchShare(operation: Operation) {
        val (file, uri) = ShareFiles.stage(activity.applicationContext, operation.args.fileName!!, operation.payload!!)
        operation.payload = null
        if (operation.completed.get()) {
            ShareFiles.remove(activity.applicationContext, file.parentFile!!)
            return
        }
        val token = UUID.randomUUID().toString()
        operation.shareToken = token
        ShareFiles.selections[token] = {
            if (!ShareFiles.expired(file.parentFile!!)) finish(operation, "share-accepted")
            else finish(operation, "result-unknown", "share-expired")
        }
        val callback = Intent(activity, ShareSelectionReceiver::class.java).apply {
            action = "${activity.packageName}.nativeio.SHARE_SELECTED"
            data = Uri.parse("nativeio://selection/$token")
        }
        val flags = PendingIntent.FLAG_CANCEL_CURRENT or PendingIntent.FLAG_ONE_SHOT or
            (if (Build.VERSION.SDK_INT >= 31) PendingIntent.FLAG_MUTABLE else 0)
        val pendingIntent = PendingIntent.getBroadcast(activity, 0, callback, flags)
        operation.selectionIntent = pendingIntent
        if (operation.completed.get()) {
            ShareFiles.selections.remove(token)
            pendingIntent.cancel()
            ShareFiles.remove(activity.applicationContext, file.parentFile!!)
            return
        }
        val send = Intent(Intent.ACTION_SEND).apply {
            type = operation.args.mimeType
            putExtra(Intent.EXTRA_STREAM, uri)
            clipData = ClipData.newUri(activity.contentResolver, operation.args.fileName, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        val chooser = Intent.createChooser(send, null, pendingIntent.intentSender).apply {
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        operation.selectionTimeout = ShareFiles.scheduler.schedule({ finish(operation, "result-unknown", "share-selection-unconfirmed") },
            NativeIoPolicy.SHARE_TTL_MS, TimeUnit.MILLISECONDS)
        launch(operation, chooser, "shareResult")
    }

    @ActivityCallback
    fun shareResult(invoke: Invoke, result: ActivityResult) {
        sharedTauriActivityResultInFlight.set(false)
        val operation = active.get()?.takeIf { it.invoke.id == invoke.id && it.action == "share" } ?: return
        operation.awaitingSystemResult.set(false)
        if (operation.completed.get()) {
            active.compareAndSet(operation, null)
            return
        }
        // ACTION_SEND targets and OEM choosers do not provide a dependable cancel/delivery result.
        // Give the chooser's separate broadcast a small native dispatch window, then report unknown.
        ShareFiles.scheduler.schedule({ finish(operation, "result-unknown", "share-selection-unconfirmed") },
            500, TimeUnit.MILLISECONDS)
    }

    private fun matching(invoke: Invoke, action: String): Operation? = active.get()?.takeIf {
        it.invoke.id == invoke.id && it.action == action && !it.completed.get()
    }

    private fun releaseDocument(uri: Uri) {
        // Never takePersistableUriPermission. Revoke our transient grant after IO completion.
        try { activity.revokeUriPermission(uri, Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION) }
        catch (_: Exception) { /* Permission cleanup has no content-bearing error output. */ }
    }

    private fun finish(operation: Operation, status: String, reason: String? = null, bytes: ByteArray? = null) {
        if (!operation.completed.compareAndSet(false, true)) return
        operation.shareToken?.let { ShareFiles.selections.remove(it) }
        operation.selectionIntent?.cancel()
        operation.selectionTimeout?.cancel(false)
        operation.payload = null
        operation.args.payloadBase64 = null
        if (!operation.awaitingSystemResult.get() || destroyed.get()) active.compareAndSet(operation, null)
        respond(operation.invoke, operation.args.operationId, status, reason, bytes)
    }

    private fun respond(invoke: Invoke, id: String, status: String, reason: String? = null, bytes: ByteArray? = null) {
        val response = JSObject().apply {
            put("operationId", if (NativeIoPolicy.validOperation(id)) id else "")
            put("status", status)
            if (reason != null) put("reason", reason)
            if (bytes != null) {
                put("bytesRead", bytes.size)
                put("contentBase64", Base64.encodeToString(bytes, Base64.NO_WRAP))
            }
        }
        // Never reject with an Exception: Tauri logs exception text, which can contain a URI.
        invoke.resolve(response)
    }
}
