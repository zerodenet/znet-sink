package org.zerodenet.znetsink.nativeio

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.VpnService
import android.os.Build
import androidx.annotation.Keep
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import org.json.JSONObject
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/**
 * In-process Android `VpnService` that owns the TUN descriptor, foreground notification,
 * physical network callback, and lifecycle of the embedded Zero Core runtime.
 *
 * All start / stop / revoke / destroy transitions are serialized on the single-threaded
 * `vpnExecutor` and fenced by a monotonic `lifecycleGate` epoch so stale starts or
 * timeouts can never leave an orphaned tunnel or overwrite an `onRevoke()` signal.
 */
@Keep
class ZNetVpnService : VpnService() {
    private val networkCallback = AtomicReference<ConnectivityManager.NetworkCallback?>(null)
    private val lastPhysicalNetworkHandle = AtomicLong(-1L)

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        activeService.set(this)
        return when (intent?.action) {
            ACTION_STOP -> {
                val stopEpoch = lifecycleGate.invalidateForStop()
                cancelPendingStart("cancelled-by-stop", "VPN 启动已被停止请求取消")
                val pending = pendingStop.getAndSet(null)
                vpnExecutor.execute {
                    val stopJson = stopTunnelAndCore(revoked = false)
                    if (lifecycleGate.isEpochCurrent(stopEpoch)) {
                        stopForegroundCompat()
                        stopSelf()
                    }
                    pending?.complete(stopJson)
                }
                START_NOT_STICKY
            }
            ACTION_START -> {
                val request = pendingStart.getAndSet(null)
                if (request == null) {
                    // Always fulfill the API 26+ startForegroundService() fgRequired contract
                    // for ACTION_START even when another session is already starting/established.
                    val alreadyActive = starting.get() || lifecycleGate.isEstablished()
                    val fgOk = runCatching {
                        startForegroundCompat(
                            if (alreadyActive) "正在保护网络流量…" else "正在同步 VPN 状态…",
                        )
                    }.getOrDefault(false)
                    if (!fgOk) {
                        if (alreadyActive) {
                            failClosedForegroundStart()
                        } else {
                            stopForegroundCompat()
                            stopSelf()
                        }
                    } else if (!starting.get() && !lifecycleGate.isEstablished()) {
                        stopForegroundCompat()
                        stopSelf()
                    }
                    START_NOT_STICKY
                } else {
                    // Enter foreground immediately on API 26+ before blocking work.
                    val fgOk = runCatching {
                        startForegroundCompat("正在建立安全隧道…")
                    }.getOrDefault(false)
                    if (!fgOk) {
                        val expectedEpoch = request.epoch
                        failStart(
                            request,
                            expectedEpoch,
                            "foreground-service-start-not-allowed",
                            "系统拒绝启动 VPN 前台服务，请回到应用前台重试",
                        )
                        stopForegroundCompat()
                        stopSelf()
                        return START_NOT_STICKY
                    }
                    starting.set(true)
                    vpnExecutor.execute {
                        handleStartRequest(request)
                    }
                    START_NOT_STICKY
                }
            }
            null -> {
                // System restart with null intent: NEVER invoke startForegroundCompat here
                // (Android 12+ forbids background FGS starts). Pure in-memory pendingStart
                // cannot self-heal without payload, so stop self if inactive.
                if (!starting.get() && !lifecycleGate.isEstablished()) {
                    stopSelf()
                }
                START_NOT_STICKY
            }
            else -> {
                if (!starting.get() && !lifecycleGate.isEstablished()) {
                    stopSelf()
                }
                START_NOT_STICKY
            }
        }
    }

    override fun onRevoke() {
        // Immediate revocation signal: atomically advance epoch, set revoked = true,
        // clear established = false and identity under the same gate lock as tryCommitStart.
        val revokeEpoch = lifecycleGate.recordRevoke {
            authorized.set(false)
            starting.set(false)
            activeIdentity.set(null)
        }
        cancelPendingStart("vpn-revoked", "系统已回收 VPN 授权")
        vpnExecutor.execute {
            detachTunnelOnly(revoked = true)
            if (lifecycleGate.isEpochCurrent(revokeEpoch)) {
                stopForegroundCompat()
                stopSelf()
            }
        }
        super.onRevoke()
    }

    override fun onDestroy() {
        // Never block the Android main thread waiting on native teardown.
        // Only detach the VPN TUN interface owned by this service; an independently
        // started local proxy runtime remains alive until explicit disconnect.
        val destroyEpoch = lifecycleGate.invalidateForDestroy {
            starting.set(false)
            activeIdentity.set(null)
        }
        cancelPendingStart("service-destroyed", "VPN 服务已销毁")
        activeService.compareAndSet(this, null)
        unregisterPhysicalNetworkCallback()
        stopForegroundCompat()
        vpnExecutor.execute {
            if (lifecycleGate.isEpochCurrent(destroyEpoch)) {
                NativeVpnRuntime.safeDetachTun()
            }
        }
        super.onDestroy()
    }

    private fun handleStartRequest(request: PendingStart) {
        val expectedEpoch = request.epoch
        var reuseRunningProxy = false
        try {
            if (!lifecycleGate.isStartCurrent(expectedEpoch)) {
                abortStaleStart(request, expectedEpoch)
                return
            }
            if (!NativeVpnRuntime.isAvailable()) {
                failStart(request, expectedEpoch, "bundled-kernel-unavailable", "内置 Zero Core 动态库不可用")
                return
            }
            val planResult = NativeVpnPolicy.buildBuilderPlan(request.spec)
            val plan = planResult.getOrElse { error ->
                failStart(
                    request,
                    expectedEpoch,
                    NativeVpnPolicy.sanitizeVpnStartReason(error.message, "invalid-vpn-spec"),
                    "VPN 启动参数无效",
                )
                return
            }

            // Inspect whether the embedded proxy runtime is already running without
            // an attached TUN for the same profile so TUN can be attached independently
            // without restarting Zero Core.
            val currentSnap = try {
                NativeVpnRuntime.safeSnapshot()?.let { JSONObject(it) }
            } catch (_: Exception) {
                null
            }
            val existingProxyRunning = currentSnap?.optBoolean("proxyRunning", false) ?: false
            val existingExternalTun = currentSnap?.optBoolean("externalTunAttached", false) ?: false
            val existingProfileId = currentSnap?.optString("profileId")?.takeIf { it.isNotEmpty() }
            reuseRunningProxy = existingProxyRunning && !existingExternalTun && existingProfileId == request.spec.profileId

            // Cleanly detach any prior tunnel before establishing a fresh TUN descriptor.
            unregisterPhysicalNetworkCallback()
            if (lifecycleGate.isEstablished()) {
                lifecycleGate.clearEstablished()
                val priorStop = if (reuseRunningProxy) {
                    NativeVpnRuntime.safeDetachTun()
                } else {
                    NativeVpnRuntime.safeStop()
                }
                val parsedStop = NativeVpnPolicy.parseStopReceipt(priorStop).getOrNull()
                if (parsedStop == null || !parsedStop.ok || !parsedStop.stopped) {
                    val safePriorError = NativeVpnPolicy.sanitizeSnapshotLastError(parsedStop?.error)
                    failStart(
                        request,
                        expectedEpoch,
                        "prior-runtime-stop-unconfirmed",
                        safePriorError ?: "旧内核实例尚未确认停止，已拒绝重叠启动",
                    )
                    return
                }
            }

            if (!lifecycleGate.isStartCurrent(expectedEpoch)) {
                abortStaleStart(request, expectedEpoch)
                return
            }

            val builder = Builder()
                .setSession(plan.sessionName)
                .setMtu(plan.mtu)
                .addAddress(plan.ipv4.address, plan.ipv4.prefixLength)
                .addRoute("0.0.0.0", 0)

            plan.ipv6?.let { v6 ->
                builder.addAddress(v6.address, v6.prefixLength)
                builder.addRoute("::", 0)
            }
            for (dns in plan.dnsServers) {
                builder.addDnsServer(dns)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                builder.setMetered(false)
            }

            // Apply per-app routing only when configured; never unconditionally disallow
            // our own package so in-app leak checks traverse the real TUN interface while
            // Zero Core outbound sockets bypass via VpnService.protect(fd).
            if (plan.allowedPackages.isNotEmpty()) {
                for (pkg in plan.allowedPackages) {
                    try {
                        builder.addAllowedApplication(pkg)
                    } catch (_: PackageManager.NameNotFoundException) {
                        // Ignore uninstalled package entries.
                    }
                }
            } else {
                for (pkg in plan.disallowedPackages) {
                    try {
                        builder.addDisallowedApplication(pkg)
                    } catch (_: PackageManager.NameNotFoundException) {
                        // Ignore uninstalled package entries.
                    }
                }
            }

            if (!lifecycleGate.isStartCurrent(expectedEpoch)) {
                abortStaleStart(request, expectedEpoch)
                return
            }

            val parcelFd = try {
                builder.establish()
            } catch (_: SecurityException) {
                authorized.set(false)
                failStart(request, expectedEpoch, "vpn-not-authorized", "系统拒绝建立 VPN 隧道，请重新授权")
                return
            } catch (_: Exception) {
                failStart(request, expectedEpoch, "vpn-establish-failed", "无法创建系统 TUN 接口")
                return
            }

            if (parcelFd == null) {
                authorized.set(false)
                failStart(request, expectedEpoch, "vpn-not-authorized", "VPN 权限未授予或已被系统回收")
                return
            }

            // Hold `ParcelFileDescriptor` across JNI handoff so Kotlin `.use` closes it
            // automatically if symbol resolution or JNI throws before Rust calls `detachFd()`.
            val rawReceipt = try {
                parcelFd.use { pfd ->
                    if (!lifecycleGate.isStartCurrent(expectedEpoch)) {
                        abortStaleStart(request, expectedEpoch)
                        return
                    }
                    if (reuseRunningProxy) {
                        NativeVpnRuntime.nativeAttachTun(
                            this,
                            pfd,
                            plan.mtu,
                            plan.ipv4.cidr,
                            plan.ipv6?.cidr,
                            NativeVpnPolicy.encodeDnsHijackFlag(request.spec.dnsHijack),
                        )
                    } else {
                        NativeVpnRuntime.nativeStart(
                            this,
                            pfd,
                            request.spec.profileId,
                            request.spec.configJson,
                            plan.mtu,
                            plan.ipv4.cidr,
                            plan.ipv6?.cidr,
                            NativeVpnPolicy.encodeDnsHijackFlag(request.spec.dnsHijack),
                        )
                    }
                }
            } catch (_: Throwable) {
                failStart(request, expectedEpoch, "native-start-exception", "Zero Core 启动异常")
                return
            }

            val rollbackNative = {
                if (reuseRunningProxy) {
                    NativeVpnRuntime.safeDetachTun()
                } else {
                    NativeVpnRuntime.safeStop()
                }
            }

            // Check epoch & revocation IMMEDIATELY after native call returns: if stopped
            // or revoked while nativeStart/nativeAttachTun was running, roll back without
            // touching `revoked` or setting `tunnelEstablished = true`.
            if (!lifecycleGate.isStartCurrent(expectedEpoch)) {
                rollbackNative()
                abortStaleStart(request, expectedEpoch)
                return
            }

            val parsed = NativeVpnPolicy.parseStartReceipt(rawReceipt).getOrElse {
                rollbackNative()
                failStart(request, expectedEpoch, "invalid-start-receipt", "Zero Core 返回了无效的启动回执")
                return
            }

            if (!parsed.ok || !parsed.externalTunAttached || !parsed.protectedEgress || parsed.coreInstanceId.isNullOrBlank()) {
                rollbackNative()
                failStart(
                    request,
                    expectedEpoch,
                    "core-start-failed",
                    parsed.error ?: "Zero Core 未能确认外部 TUN 与出站保护就绪",
                )
                return
            }

            // Atomically serialize physical network callback registration, connected
            // foreground notification update, `established = true`, and `StartOutcome(ok = true)`
            // under the exact same gate lock used by `onRevoke()`.
            // `ok = true` is NEVER emitted until EVERY rollback-capable step succeeds.
            physicalNetworkAvailable.set(hasPhysicalInternetNetwork(this))
            lifecycleGate.finalizeStart(
                expectedEpoch = expectedEpoch,
                registerCallback = { registerPhysicalNetworkCallback() },
                unregisterCallback = { unregisterPhysicalNetworkCallback() },
                updateConnectedNotification = { startForegroundCompat("已连接 · 正在保护网络流量") },
                onCommit = {
                    authorized.set(true)
                    starting.set(false)
                    activeIdentity.set(
                        PlatformIdentity(
                            coreInstanceId = parsed.coreInstanceId,
                            profileId = parsed.profileId ?: request.spec.profileId,
                            configRevision = parsed.configRevision ?: "0",
                        ),
                    )
                    request.result.complete(
                        StartOutcome(
                            ok = true,
                            reason = null,
                            message = null,
                            rawReceipt = rawReceipt,
                        ),
                    )
                },
                onRollback = { status ->
                    unregisterPhysicalNetworkCallback()
                    rollbackNative()
                    when (status) {
                        NativeVpnPolicy.StartFinalizeStatus.STALE_OR_REVOKED -> {
                            abortStaleStart(request, expectedEpoch)
                        }
                        NativeVpnPolicy.StartFinalizeStatus.CALLBACK_FAILED -> {
                            failStart(
                                request,
                                expectedEpoch,
                                "vpn-network-callback-failed",
                                "无法注册物理网络状态监听",
                            )
                        }
                        NativeVpnPolicy.StartFinalizeStatus.NOTIFICATION_FAILED -> {
                            failStart(
                                request,
                                expectedEpoch,
                                "foreground-service-start-not-allowed",
                                "系统拒绝更新 VPN 前台通知",
                            )
                        }
                        NativeVpnPolicy.StartFinalizeStatus.COMMITTED -> Unit
                    }
                },
            )
        } catch (_: Throwable) {
            unregisterPhysicalNetworkCallback()
            if (reuseRunningProxy) {
                NativeVpnRuntime.safeDetachTun()
            } else {
                NativeVpnRuntime.safeStop()
            }
            failStart(request, expectedEpoch, "vpn-start-failed", "启动 VPN 服务失败")
        } finally {
            if (lifecycleGate.isEpochCurrent(expectedEpoch)) {
                starting.set(false)
            }
        }
    }

    private fun abortStaleStart(request: PendingStart, expectedEpoch: Long) {
        val wasRevoked = lifecycleGate.wasRevokedSince(expectedEpoch)
        val reason = if (wasRevoked) "vpn-revoked" else "cancelled-by-stop"
        val message = if (wasRevoked) "系统已回收 VPN 授权" else "VPN 启动已取消或超时"
        failStart(request, expectedEpoch, reason, message)
    }

    private fun failStart(
        request: PendingStart,
        expectedEpoch: Long,
        reason: String,
        message: String,
    ) {
        lifecycleGate.clearInFlightStart(expectedEpoch)
        if (lifecycleGate.isEpochCurrent(expectedEpoch)) {
            lifecycleGate.clearEstablished()
            starting.set(false)
            activeIdentity.set(null)
            unregisterPhysicalNetworkCallback()
        }
        request.result.complete(
            StartOutcome(
                ok = false,
                reason = reason,
                message = message,
                rawReceipt = null,
            ),
        )
        if (lifecycleGate.isEpochCurrent(expectedEpoch) && !lifecycleGate.isEstablished() && pendingStart.get() == null) {
            stopForegroundCompat()
            stopSelf()
        }
    }

    private fun stopTunnelAndCore(revoked: Boolean): String {
        unregisterPhysicalNetworkCallback()
        if (revoked) {
            authorized.set(false)
        }
        lifecycleGate.clearEstablished()
        starting.set(false)
        activeIdentity.set(null)
        return NativeVpnRuntime.safeStop()
    }

    private fun detachTunnelOnly(revoked: Boolean): String {
        unregisterPhysicalNetworkCallback()
        if (revoked) {
            authorized.set(false)
        }
        lifecycleGate.clearEstablished()
        starting.set(false)
        activeIdentity.set(null)
        return NativeVpnRuntime.safeDetachTun()
    }

    private fun registerPhysicalNetworkCallback(): Boolean {
        unregisterPhysicalNetworkCallback()
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return false
        val request = NetworkRequest.Builder()
            .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            .build()
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                physicalNetworkAvailable.set(true)
                val handle = network.networkHandle
                val previous = lastPhysicalNetworkHandle.getAndSet(handle)
                if (previous != -1L && previous != handle) {
                    notifyNativeNetworkChanged()
                }
            }

            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
                physicalNetworkAvailable.set(true)
                val handle = network.networkHandle
                val previous = lastPhysicalNetworkHandle.getAndSet(handle)
                if (previous != -1L && previous != handle) {
                    notifyNativeNetworkChanged()
                }
            }

            override fun onLost(network: Network) {
                val stillOnline = hasPhysicalInternetNetwork(this@ZNetVpnService)
                physicalNetworkAvailable.set(stillOnline)
                if (lastPhysicalNetworkHandle.get() == network.networkHandle) {
                    lastPhysicalNetworkHandle.set(-1L)
                }
                notifyNativeNetworkChanged()
            }
        }
        return try {
            cm.registerNetworkCallback(request, callback)
            networkCallback.set(callback)
            true
        } catch (_: Exception) {
            networkCallback.set(null)
            false
        }
    }

    private fun unregisterPhysicalNetworkCallback() {
        val callback = networkCallback.getAndSet(null) ?: return
        lastPhysicalNetworkHandle.set(-1L)
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return
        try {
            cm.unregisterNetworkCallback(callback)
        } catch (_: Exception) {
            // Already unregistered.
        }
    }

    private fun ensureNotificationChannel() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        val manager = getSystemService(NotificationManager::class.java) ?: return
        val existing = manager.getNotificationChannel(NOTIFICATION_CHANNEL_ID)
        if (existing != null) return
        val channel = NotificationChannel(
            NOTIFICATION_CHANNEL_ID,
            "VPN 连接状态",
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            description = "显示 ZNet Sink VPN 隧道运行状态"
            setShowBadge(false)
            enableLights(false)
            enableVibration(false)
        }
        manager.createNotificationChannel(channel)
    }

    private fun buildForegroundNotification(contentText: String): Notification {
        ensureNotificationChannel()
        val launchIntent = packageManager.getLaunchIntentForPackage(packageName)?.apply {
            addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        }
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or
            (if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) PendingIntent.FLAG_IMMUTABLE else 0)
        val pendingIntent = launchIntent?.let {
            PendingIntent.getActivity(this, 0, it, flags)
        }
        val icon = applicationInfo.icon.takeIf { it != 0 } ?: android.R.drawable.stat_sys_warning
        return NotificationCompat.Builder(this, NOTIFICATION_CHANNEL_ID)
            .setSmallIcon(icon)
            .setContentTitle("ZNet Sink")
            .setContentText(contentText)
            .setOngoing(true)
            .setSilent(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .setCategory(NotificationCompat.CATEGORY_SERVICE)
            .apply { if (pendingIntent != null) setContentIntent(pendingIntent) }
            .build()
    }

    private fun notifyNativeNetworkChanged() {
        vpnExecutor.execute {
            val generation = NativeVpnRuntime.safeNotifyNetworkChanged()
            if (generation < 0L) {
                // Native notification panicked or timed out; do not treat as idle (0)
                // or advance optimistic state. Next snapshot will reconcile runtime state.
                return@execute
            }
        }
    }

    private fun startForegroundCompat(contentText: String): Boolean {
        return try {
            val notification = buildForegroundNotification(contentText)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                startForeground(
                    NOTIFICATION_ID,
                    notification,
                    ServiceInfo.FOREGROUND_SERVICE_TYPE_SPECIAL_USE,
                )
            } else {
                startForeground(NOTIFICATION_ID, notification)
            }
            true
        } catch (_: SecurityException) {
            false
        } catch (_: RuntimeException) {
            // Covers Android 12+ ForegroundServiceStartNotAllowedException (subclass of
            // IllegalStateException) and API 34+ MissingForegroundServiceTypeException.
            false
        }
    }

    private fun failClosedForegroundStart() {
        val stopEpoch = lifecycleGate.invalidateForStop {
            starting.set(false)
            activeIdentity.set(null)
        }
        cancelPendingStart("foreground-service-start-not-allowed", "系统拒绝启动 VPN 前台服务")
        unregisterPhysicalNetworkCallback()
        stopForegroundCompat()
        stopSelf()
        vpnExecutor.execute {
            if (lifecycleGate.isEpochCurrent(stopEpoch)) {
                NativeVpnRuntime.safeDetachTun()
            }
        }
    }

    private fun stopForegroundCompat() {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                stopForeground(STOP_FOREGROUND_REMOVE)
            } else {
                @Suppress("DEPRECATION")
                stopForeground(true)
            }
        } catch (_: Exception) {
            // Service may already be stopping.
        }
    }

    data class PlatformIdentity(
        val coreInstanceId: String,
        val profileId: String,
        val configRevision: String,
    )

    data class StartOutcome(
        val ok: Boolean,
        val reason: String?,
        val message: String?,
        val rawReceipt: String?,
    )

    private class PendingStart(
        val epoch: Long,
        val spec: NativeVpnPolicy.VpnStartSpec,
        val result: CompletableFuture<StartOutcome>,
    )

    companion object {
        const val ACTION_START = "org.zerodenet.znetsink.nativeio.VPN_START"
        const val ACTION_STOP = "org.zerodenet.znetsink.nativeio.VPN_STOP"
        const val NOTIFICATION_CHANNEL_ID = "znet_vpn_channel"
        private const val NOTIFICATION_ID = 0x5a4e5310
        private const val START_TIMEOUT_SECONDS = 35L
        private const val STOP_TIMEOUT_SECONDS = 20L

        private val vpnExecutor = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "znet-vpn-service").apply { isDaemon = true }
        }
        private val lifecycleGate = NativeVpnPolicy.VpnLifecycleGate()
        private val proxyOpEpoch = AtomicLong(0L)
        private val activeService = AtomicReference<ZNetVpnService?>(null)
        private val pendingStart = AtomicReference<PendingStart?>(null)
        private val pendingStop = AtomicReference<CompletableFuture<String>?>(null)

        private val authorized = AtomicBoolean(false)
        private val starting = AtomicBoolean(false)
        private val physicalNetworkAvailable = AtomicBoolean(true)
        private val activeIdentity = AtomicReference<PlatformIdentity?>(null)

        private fun cancelPendingStart(reason: String, message: String) {
            pendingStart.getAndSet(null)?.result?.complete(
                StartOutcome(
                    ok = false,
                    reason = reason,
                    message = message,
                    rawReceipt = null,
                ),
            )
        }

        /**
         * Start ONLY the embedded Zero Core proxy runtime (local mixed port, routing,
         * policy groups, stats) WITHOUT requesting Android VPN permission or creating
         * a TUN interface.
         */
        internal fun requestStartProxy(spec: NativeVpnPolicy.VpnStartSpec): StartOutcome {
            if (!NativeVpnRuntime.isAvailable()) {
                return StartOutcome(
                    ok = false,
                    reason = "bundled-kernel-unavailable",
                    message = "内置 Zero Core 动态库不可用",
                    rawReceipt = null,
                )
            }
            val plan = NativeVpnPolicy.buildBuilderPlan(spec).getOrElse { error ->
                return StartOutcome(
                    ok = false,
                    reason = NativeVpnPolicy.sanitizeVpnStartReason(error.message, "invalid-vpn-spec"),
                    message = "代理启动参数无效",
                    rawReceipt = null,
                )
            }
            val opEpoch = proxyOpEpoch.incrementAndGet()
            val future = CompletableFuture<StartOutcome>()
            vpnExecutor.execute {
                try {
                    if (proxyOpEpoch.get() != opEpoch) {
                        future.complete(
                            StartOutcome(
                                ok = false,
                                reason = "cancelled-by-stop",
                                message = "代理启动已被停止请求取消",
                                rawReceipt = null,
                            ),
                        )
                        return@execute
                    }
                    // If a previous VPN tunnel was somehow active, tear down its tunnel bookkeeping
                    // before replacing the runtime with a fresh proxy-only instance.
                    if (lifecycleGate.isEstablished()) {
                        val svc = activeService.get()
                        if (svc != null) {
                            svc.stopTunnelAndCore(revoked = false)
                            svc.stopForegroundCompat()
                            svc.stopSelf()
                        } else {
                            lifecycleGate.clearEstablished()
                            starting.set(false)
                            activeIdentity.set(null)
                            NativeVpnRuntime.safeStop()
                        }
                    }
                    if (proxyOpEpoch.get() != opEpoch) {
                        future.complete(
                            StartOutcome(
                                ok = false,
                                reason = "cancelled-by-stop",
                                message = "代理启动已被停止请求取消",
                                rawReceipt = null,
                            ),
                        )
                        return@execute
                    }
                    val rawReceipt = try {
                        NativeVpnRuntime.nativeStart(
                            null,
                            null,
                            spec.profileId,
                            spec.configJson,
                            plan.mtu,
                            plan.ipv4.cidr,
                            plan.ipv6?.cidr,
                            NativeVpnPolicy.encodeDnsHijackFlag(spec.dnsHijack),
                        )
                    } catch (_: Throwable) {
                        future.complete(
                            StartOutcome(
                                ok = false,
                                reason = "native-start-exception",
                                message = "Zero Core 启动异常",
                                rawReceipt = null,
                            ),
                        )
                        return@execute
                    }
                    if (proxyOpEpoch.get() != opEpoch) {
                        NativeVpnRuntime.safeStop()
                        future.complete(
                            StartOutcome(
                                ok = false,
                                reason = "cancelled-by-stop",
                                message = "代理启动已被停止请求取消",
                                rawReceipt = null,
                            ),
                        )
                        return@execute
                    }
                    val parsed = NativeVpnPolicy.parseStartReceipt(rawReceipt).getOrElse {
                        NativeVpnRuntime.safeStop()
                        future.complete(
                            StartOutcome(
                                ok = false,
                                reason = "invalid-start-receipt",
                                message = "Zero Core 返回了无效的启动回执",
                                rawReceipt = null,
                            ),
                        )
                        return@execute
                    }
                    if (!parsed.ok || parsed.coreInstanceId.isNullOrBlank()) {
                        NativeVpnRuntime.safeStop()
                        future.complete(
                            StartOutcome(
                                ok = false,
                                reason = "core-start-failed",
                                message = parsed.error ?: "Zero Core 启动失败",
                                rawReceipt = null,
                            ),
                        )
                        return@execute
                    }
                    future.complete(
                        StartOutcome(
                            ok = true,
                            reason = null,
                            message = null,
                            rawReceipt = rawReceipt,
                        ),
                    )
                } catch (_: Throwable) {
                    NativeVpnRuntime.safeStop()
                    future.complete(
                        StartOutcome(
                            ok = false,
                            reason = "core-start-failed",
                            message = "启动代理内核失败",
                            rawReceipt = null,
                        ),
                    )
                }
            }
            return try {
                future.get(START_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            } catch (_: Exception) {
                val rollbackEpoch = proxyOpEpoch.incrementAndGet()
                vpnExecutor.execute {
                    if (proxyOpEpoch.get() == rollbackEpoch) {
                        NativeVpnRuntime.safeStop()
                    }
                }
                StartOutcome(
                    ok = false,
                    reason = "vpn-start-timeout",
                    message = "等待代理内核启动超时",
                    rawReceipt = null,
                )
            }
        }

        internal fun requestStart(context: Context, spec: NativeVpnPolicy.VpnStartSpec): StartOutcome {
            val hadProxyBeforeStart = runCatching {
                NativeVpnRuntime.safeSnapshot()?.let { JSONObject(it).optBoolean("proxyRunning", false) } ?: false
            }.getOrDefault(false)
            val future = CompletableFuture<StartOutcome>()
            val epoch = lifecycleGate.beginStart { reason, message ->
                future.complete(
                    StartOutcome(
                        ok = false,
                        reason = reason,
                        message = message,
                        rawReceipt = null,
                    ),
                )
            }
            val pending = PendingStart(epoch, spec, future)
            pendingStart.getAndSet(pending)?.result?.complete(
                StartOutcome(
                    ok = false,
                    reason = "superseded",
                    message = "新的 VPN 启动请求已取代旧请求",
                    rawReceipt = null,
                ),
            )
            val intent = Intent(context.applicationContext, ZNetVpnService::class.java).apply {
                action = ACTION_START
            }
            try {
                ContextCompat.startForegroundService(context.applicationContext, intent)
            } catch (_: Exception) {
                pendingStart.compareAndSet(pending, null)
                lifecycleGate.invalidateForStop()
                return StartOutcome(
                    ok = false,
                    reason = "vpn-service-start-failed",
                    message = "无法启动系统 VPN 前台服务",
                    rawReceipt = null,
                )
            }
            return try {
                future.get(START_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            } catch (_: Exception) {
                // Advance epoch, drop any unconsumed pending start, and enqueue rollback
                // on vpnExecutor so a late start can never silently bring up the tunnel.
                val rollbackEpoch = lifecycleGate.invalidateForTimeout()
                pendingStart.compareAndSet(pending, null)
                vpnExecutor.execute {
                    if (lifecycleGate.isEpochCurrent(rollbackEpoch)) {
                        val svc = activeService.get()
                        if (svc != null) {
                            if (hadProxyBeforeStart) {
                                svc.detachTunnelOnly(revoked = false)
                            } else {
                                svc.stopTunnelAndCore(revoked = false)
                            }
                            svc.stopForegroundCompat()
                            svc.stopSelf()
                        } else {
                            lifecycleGate.clearEstablished()
                            starting.set(false)
                            activeIdentity.set(null)
                            if (hadProxyBeforeStart) {
                                NativeVpnRuntime.safeDetachTun()
                            } else {
                                NativeVpnRuntime.safeStop()
                            }
                        }
                    }
                }
                StartOutcome(
                    ok = false,
                    reason = "vpn-start-timeout",
                    message = "等待 VPN 隧道与内核启动超时",
                    rawReceipt = null,
                )
            }
        }

        /**
         * Detach ONLY the Android VPN TUN interface and stop `ZNetVpnService` while
         * leaving the embedded Zero Core proxy runtime running.
         */
        fun requestDetachTun(context: Context): String {
            val stopEpoch = lifecycleGate.invalidateForStop()
            cancelPendingStart("cancelled-by-stop", "VPN TUN 启动已被关闭请求取消")
            val future = CompletableFuture<String>()
            pendingStop.getAndSet(future)?.complete(
                """{"ok":false,"stopped":false,"wasRunning":true,"error":"superseded-by-newer-stop"}""",
            )
            vpnExecutor.execute {
                val svc = activeService.get()
                val detachJson = if (svc != null) {
                    svc.detachTunnelOnly(revoked = false)
                } else {
                    lifecycleGate.clearEstablished()
                    starting.set(false)
                    activeIdentity.set(null)
                    NativeVpnRuntime.safeDetachTun()
                }
                if (lifecycleGate.isEpochCurrent(stopEpoch)) {
                    svc?.stopForegroundCompat()
                    svc?.stopSelf()
                }
                pendingStop.compareAndSet(future, null)
                future.complete(detachJson)
            }
            return try {
                future.get(STOP_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            } catch (_: Exception) {
                pendingStop.compareAndSet(future, null)
                """{"ok":false,"stopped":false,"wasRunning":true,"error":"vpn-stop-timeout"}"""
            }
        }

        fun requestStop(context: Context): String {
            // Always advance epoch, cancel any pending start, and serialize stop onto
            // vpnExecutor (never bypass vpnExecutor even when tunnelEstablished is false).
            proxyOpEpoch.incrementAndGet()
            val stopEpoch = lifecycleGate.invalidateForStop()
            cancelPendingStart("cancelled-by-stop", "VPN 启动已被停止请求取消")
            val future = CompletableFuture<String>()
            pendingStop.getAndSet(future)?.complete(
                """{"ok":false,"stopped":false,"wasRunning":true,"error":"superseded-by-newer-stop"}""",
            )
            vpnExecutor.execute {
                val svc = activeService.get()
                val stopJson = if (svc != null) {
                    svc.stopTunnelAndCore(revoked = false)
                } else {
                    lifecycleGate.clearEstablished()
                    starting.set(false)
                    activeIdentity.set(null)
                    NativeVpnRuntime.safeStop()
                }
                if (lifecycleGate.isEpochCurrent(stopEpoch)) {
                    svc?.stopForegroundCompat()
                    svc?.stopSelf()
                }
                pendingStop.compareAndSet(future, null)
                future.complete(stopJson)
            }
            return try {
                future.get(STOP_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            } catch (_: Exception) {
                pendingStop.compareAndSet(future, null)
                """{"ok":false,"stopped":false,"wasRunning":true,"error":"vpn-stop-timeout"}"""
            }
        }

        fun hasPhysicalInternetNetwork(context: Context): Boolean {
            val cm = context.applicationContext.getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager
                ?: return false
            return try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                    @Suppress("DEPRECATION")
                    val networks = cm.allNetworks
                    networks.any { network ->
                        val caps = cm.getNetworkCapabilities(network) ?: return@any false
                        caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET) &&
                            caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
                    }
                } else {
                    @Suppress("DEPRECATION")
                    cm.activeNetworkInfo?.isConnected == true
                }
            } catch (_: Exception) {
                true
            }
        }

        /**
         * Build the authoritative combined runtime + platform evidence snapshot
         * consumed by Rust `mobile_host::snapshot()`.
         */
        fun snapshotJson(context: Context): JSONObject {
            val app = context.applicationContext
            val bundledAvailable = NativeVpnRuntime.isAvailable()
            val runtimeRaw = NativeVpnRuntime.safeSnapshot()
            val runtimeObj = try {
                if (runtimeRaw != null) JSONObject(runtimeRaw) else null
            } catch (_: Exception) {
                null
            }
            val coreVersion = runtimeObj?.optString("coreVersion")?.takeIf { it.isNotEmpty() }
                ?: NativeVpnRuntime.safeCoreVersion()

            val osAuthorized = try {
                VpnService.prepare(app) == null
            } catch (_: Exception) {
                false
            }
            val isRevoked = lifecycleGate.isRevoked()
            val effectiveAuthorized = osAuthorized && !isRevoked
            if (!osAuthorized) {
                authorized.set(false)
            } else if (!isRevoked) {
                authorized.set(true)
            }
            val physicalOnline = hasPhysicalInternetNetwork(app)
            physicalNetworkAvailable.set(physicalOnline)

            val runtimeProxyRunning = runtimeObj?.optBoolean("proxyRunning", false) ?: false
            val runtimeCoreInstanceId = runtimeObj?.optString("coreInstanceId")?.takeIf { it.isNotEmpty() }
            val runtimeProfileId = runtimeObj?.optString("profileId")?.takeIf { it.isNotEmpty() }
            val runtimeConfigRevision = runtimeObj?.optString("configRevision")?.takeIf { it.isNotEmpty() }

            // Keep platform identity in sync with live runtime config revisions
            // (for example after `mode.set` or `policies.select` advances revision).
            val platformId = activeIdentity.get()?.let { stored ->
                if (runtimeProxyRunning && runtimeCoreInstanceId == stored.coreInstanceId && runtimeConfigRevision != null) {
                    val updated = stored.copy(configRevision = runtimeConfigRevision)
                    activeIdentity.compareAndSet(stored, updated)
                    updated
                } else {
                    stored
                }
            }

            return JSONObject().apply {
                put("bundledKernelAvailable", bundledAvailable)
                if (coreVersion != null) put("coreVersion", coreVersion)
                put("authorized", effectiveAuthorized)
                put("tunnelEstablished", lifecycleGate.isEstablished())
                put("physicalNetworkAvailable", physicalOnline)
                put("proxyRunning", runtimeProxyRunning)
                put("externalTunAttached", runtimeObj?.optBoolean("externalTunAttached", false) ?: false)
                put("protectedEgress", runtimeObj?.optBoolean("protectedEgress", false) ?: false)
                put("dnsHijack", runtimeObj?.optBoolean("dnsHijack", false) ?: false)
                put("dnsConfirmed", runtimeObj?.optBoolean("dnsConfirmed", false) ?: false)
                put("networkGeneration", runtimeObj?.optLong("networkGeneration", 0L) ?: 0L)
                put("phase", runtimeObj?.optString("phase", "stopped") ?: "stopped")
                val managedPort = runtimeObj?.optInt("managedHttpProxyPort", 0) ?: 0
                if (managedPort in 1..65535) {
                    put("managedHttpProxyPort", managedPort)
                }
                if (runtimeCoreInstanceId != null) put("coreInstanceId", runtimeCoreInstanceId)
                if (runtimeProfileId != null) put("profileId", runtimeProfileId)
                if (runtimeConfigRevision != null) put("configRevision", runtimeConfigRevision)
                if (platformId != null) {
                    put("platformCoreInstanceId", platformId.coreInstanceId)
                    put("platformProfileId", platformId.profileId)
                    put("platformConfigRevision", platformId.configRevision)
                }
                val rawLastError = runtimeObj?.optString("lastError")?.takeIf { it.isNotEmpty() }
                    ?: NativeVpnRuntime.loadFailureReason()
                val lastError = NativeVpnPolicy.sanitizeSnapshotLastError(rawLastError)
                if (lastError != null) put("lastError", lastError)
            }
        }
    }
}
