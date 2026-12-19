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
import android.net.ProxyInfo
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import android.os.SystemClock
import android.util.Log
import androidx.annotation.Keep
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import org.json.JSONObject
import java.net.Inet4Address
import java.net.Inet6Address
import java.util.concurrent.CompletableFuture
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

/**
 * Dedicated :vpn process Android `VpnService` that owns the TUN descriptor, foreground notification,
 * physical network callback, and lifecycle of the embedded Zero Core runtime.
 *
 * All start / stop / revoke / destroy transitions are serialized on the single-threaded
 * `vpnExecutor` and fenced by a monotonic `lifecycleGate` epoch so stale starts or
 * timeouts can never leave an orphaned tunnel or overwrite an `onRevoke()` signal.
 */
@Keep
class ZNetVpnService : VpnService() {
    /** Optional JNI metadata for original TUN flows only. Never a process name. */
    @Keep
    @Suppress("DEPRECATION") // Read the shared UID declaration, including on API 29.
    fun tunPackageName(
        protocol: Int,
        local: ByteArray, localPort: Int, localScope: Int,
        remote: ByteArray, remotePort: Int, remoteScope: Int,
    ): String? {
        if (Build.VERSION.SDK_INT < 29) return null
        val epoch = lifecycleGate.currentEpoch()
        return TunPackageOwner.lookup(
            protocol, local, localPort, localScope, remote, remotePort, remoteScope,
            active = {
                activeService.get() === this && lifecycleGate.isEstablished() &&
                    !lifecycleGate.isRevoked() && lifecycleGate.isEpochCurrent(epoch)
            },
            owner = { src, dst ->
                getSystemService(ConnectivityManager::class.java)
                    ?.getConnectionOwnerUid(protocol, src, dst)
                    ?.takeIf { uid ->
                        android.os.Process.isApplicationUid(uid) &&
                            android.os.UserHandle.getUserHandleForUid(uid) == android.os.Process.myUserHandle()
                    }
            },
            packages = { uid -> packageManager.getPackagesForUid(uid) },
            identity = { uid, name ->
                // Visibility can hide siblings. Require the reverse UID identity
                // and an installed standalone package, not just a singleton list.
                val info = packageManager.getPackageInfo(name, 0)
                TunPackageOwner.Identity(
                    info.packageName, info.applicationInfo?.uid,
                    info.sharedUserId, packageManager.getNameForUid(uid),
                )
            },
        )
    }

    private val networkCallback = AtomicReference<ConnectivityManager.NetworkCallback?>(null)
    private val networkCoalescer = AtomicReference<NativeVpnPolicy.NetworkChangeCoalescer?>(null)

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        activeService.set(this)
        return when (intent?.action) {
            ACTION_START -> {
                val request = pendingStart.getAndSet(null)
                if (request == null) {
                    // Always fulfill the API 26+ startForegroundService() fgRequired contract
                    // for ACTION_START even when another session is already starting/established.
                    val alreadyActive = isServiceActive()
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
                    } else if (!isServiceActive()) {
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
            ACTION_START_SYSTEM_PROXY -> {
                val request = pendingSystemProxyStart.getAndSet(null)
                if (request == null) {
                    val alreadyActive = isServiceActive()
                    val fgOk = runCatching {
                        startForegroundCompat(
                            if (alreadyActive) "系统代理运行中…" else "正在同步系统代理状态…",
                        )
                    }.getOrDefault(false)
                    if (!fgOk) {
                        if (alreadyActive) {
                            failClosedForegroundStart()
                        } else {
                            stopForegroundCompat()
                            stopSelf()
                        }
                    } else if (!isServiceActive()) {
                        stopForegroundCompat()
                        stopSelf()
                    }
                    START_NOT_STICKY
                } else {
                    val fgOk = runCatching {
                        startForegroundCompat("正在开启系统代理…")
                    }.getOrDefault(false)
                    if (!fgOk) {
                        failSystemProxyStart(
                            request,
                            request.epoch,
                            "foreground-service-start-not-allowed",
                            "系统拒绝启动前台服务，请回到应用前台重试",
                        )
                        return START_NOT_STICKY
                    }
                    starting.set(true)
                    vpnExecutor.execute {
                        handleEnableSystemProxyRequest(request)
                    }
                    START_NOT_STICKY
                }
            }
            null -> {
                // System restart with null intent: NEVER invoke startForegroundCompat here
                // (Android 12+ forbids background FGS starts). Pure in-memory pendingStart
                // cannot self-heal without payload, so stop self if inactive.
                if (!isServiceActive()) {
                    stopSelf()
                }
                START_NOT_STICKY
            }
            else -> {
                if (!isServiceActive()) {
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
            recordOwnVpnRevoke()
            starting.set(false)
            activeIdentity.set(null)
            clearSystemProxyBookkeeping()
        }
        cancelPendingStart("vpn-revoked", "系统已回收 VPN 授权")
        cancelPendingSystemProxyStart("vpn-revoked", "系统已回收 VPN 授权")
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
            if (activeService.get() === this) recordOwnVpnRevoke()
            starting.set(false)
            activeIdentity.set(null)
            clearSystemProxyBookkeeping()
        }
        cancelPendingStart("service-destroyed", "VPN 服务已销毁")
        cancelPendingSystemProxyStart("service-destroyed", "VPN 服务已销毁")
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

    private fun applyBypassPackages(
        builder: Builder,
        plan: NativeVpnPolicy.VpnBuilderPlan,
        bypassMode: String,
        contextLabel: String,
    ): Boolean {
        // Apply per-app routing only when configured; never unconditionally disallow
        // our own package so in-app leak checks traverse the real TUN interface while
        // Zero Core outbound sockets bypass via VpnService.protect(fd).
        val appliedAllowed = mutableListOf<String>()
        val appliedDisallowed = mutableListOf<String>()
        if (plan.allowedPackages.isNotEmpty()) {
            for (pkg in plan.allowedPackages) {
                try {
                    builder.addAllowedApplication(pkg)
                    appliedAllowed.add(pkg)
                } catch (_: PackageManager.NameNotFoundException) {
                    // Ignore uninstalled package entries.
                }
            }
            if (appliedAllowed.isEmpty()) {
                return false
            }
        } else {
            for (pkg in plan.disallowedPackages) {
                if (pkg == packageName) continue
                try {
                    builder.addDisallowedApplication(pkg)
                    appliedDisallowed.add(pkg)
                } catch (_: PackageManager.NameNotFoundException) {
                    // Ignore uninstalled package entries.
                }
            }
        }
        Log.i(
            "ZNetVpnService",
            "$contextLabel per-app policy: mode=${NativeVpnPolicy.normalizeBypassMode(bypassMode)} " +
                "allowed=${appliedAllowed.size}${if (appliedAllowed.isNotEmpty()) " $appliedAllowed" else ""} " +
                "disallowed=${appliedDisallowed.size}${if (appliedDisallowed.isNotEmpty()) " $appliedDisallowed" else ""}",
        )
        return true
    }

    /**
     * Establish a lightweight HTTP-Proxy-Only Android 10+ VpnService session:
     * - Registers an interface address + `setHttpProxy(127.0.0.1:port)` + `setMetered(false)` + per-app policy.
     * - Deliberately does NOT add `0.0.0.0/0` / `::/0` routes or attach a TUN fd to Zero Core,
     *   so non-HTTP traffic passes straight through the physical interface with zero blackhole.
     */
    private data class EstablishedVpn(val fd: ParcelFileDescriptor, val before: Set<Long>?)

    private fun establishTracked(builder: Builder): EstablishedVpn? {
        val before = if (Build.VERSION.SDK_INT == Build.VERSION_CODES.Q) {
            ProtectNetworkObserver.get(this)?.vpnHandlesForAttribution(afterEstablish = false)
        } else null
        return builder.establish()?.let { EstablishedVpn(it, before) }
    }

    private fun sampleEstablishedVpn(vpn: EstablishedVpn): Set<Long>? = if (vpn.before != null) {
        ProtectNetworkObserver.get(this)?.vpnHandlesForAttribution(afterEstablish = true)
    } else null

    private fun recordCommittedVpn(vpn: EstablishedVpn, after: Set<Long>?) {
        if (Build.VERSION.SDK_INT != Build.VERSION_CODES.Q) return
        legacyVpnOwnership.established(vpn.before)
        // The sample was collected outside the lifecycle lock, after establish.
        // The callback handles publication delayed beyond that sample.
        if (after != null) legacyVpnOwnership.observe(legacyVpnOwnership.generation(), after)
    }

    private fun establishHttpProxyOnlyInterface(
        plan: NativeVpnPolicy.VpnBuilderPlan,
        proxyPort: Int,
        bypassMode: String,
    ): EstablishedVpn? {
        val builder = Builder()
            .setSession(plan.sessionName)
            .setMtu(plan.mtu)
            .addAddress(plan.ipv4.address, plan.ipv4.prefixLength)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            builder.setHttpProxy(ProxyInfo.buildDirectProxy("127.0.0.1", proxyPort))
            builder.setMetered(false)
        }
        if (!applyBypassPackages(builder, plan, bypassMode, "SystemProxy")) {
            throw IllegalStateException("empty-whitelist-packages")
        }
        return establishTracked(builder)
    }

    private fun handleEnableSystemProxyRequest(request: PendingStart) {
        val expectedEpoch = request.epoch
        var startedProxyHere = false
        var uncommittedInterface: ParcelFileDescriptor? = null
        fun reject(reason: String, message: String) {
            runCatching { uncommittedInterface?.close() }
            uncommittedInterface = null
            if (startedProxyHere) {
                startedProxyHere = false
                NativeVpnRuntime.safeStop()
            }
            failSystemProxyStart(request, expectedEpoch, reason, message)
        }
        try {
            if (!lifecycleGate.isEpochCurrent(expectedEpoch)) {
                reject("cancelled-by-stop", "系统代理开启已取消")
                return
            }
            if (!NativeVpnPolicy.isSystemProxySupported(Build.VERSION.SDK_INT)) {
                failSystemProxyStart(
                    request,
                    expectedEpoch,
                    "system-proxy-unsupported",
                    "系统代理需要 Android 10 及以上版本",
                )
                return
            }
            if (!NativeVpnRuntime.isAvailable()) {
                failSystemProxyStart(
                    request,
                    expectedEpoch,
                    "bundled-kernel-unavailable",
                    "内置 Zero Core 动态库不可用",
                )
                return
            }
            val initialPlan = NativeVpnPolicy.buildBuilderPlan(request.spec, Build.VERSION.SDK_INT)
                .getOrElse { error ->
                    failSystemProxyStart(
                        request,
                        expectedEpoch,
                        NativeVpnPolicy.sanitizeVpnStartReason(error.message, "invalid-vpn-spec"),
                        "系统代理启动参数无效",
                    )
                    return
                }

            // Ensure the embedded Zero Core local mixed proxy is running so 127.0.0.1:<port>
            // is actively listening before advertising HttpProxy to Android ConnectivityManager.
            var currentSnap = try {
                NativeVpnRuntime.safeSnapshot()?.let { JSONObject(it) }
            } catch (_: Exception) {
                null
            }
            val existingProxyRunning = currentSnap?.optBoolean("proxyRunning", false) ?: false
            var existingExternalTun = currentSnap?.optBoolean("externalTunAttached", false) ?: false
            val existingProfileId = currentSnap?.optString("profileId")?.takeIf { it.isNotEmpty() }
            var managedPort = currentSnap?.optInt("managedHttpProxyPort", 0)?.takeIf { it in 1..65535 }

            if (request.spec.reloadConfig || !existingProxyRunning || (!existingExternalTun && existingProfileId != request.spec.profileId)) {
                val rawStart = try {
                    NativeVpnRuntime.nativeStart(
                        null,
                        null,
                        request.spec.profileId,
                        request.spec.configJson,
                        initialPlan.mtu,
                        initialPlan.ipv4.cidr,
                        initialPlan.ipv6?.cidr,
                        NativeVpnPolicy.encodeDnsHijackFlag(request.spec.dnsHijack),
                        DefaultNetworkProtector(this),
                    )
                } catch (_: Throwable) {
                    failSystemProxyStart(request, expectedEpoch, "native-start-exception", "Zero Core 启动异常")
                    return
                }
                val parsed = NativeVpnPolicy.parseStartReceipt(rawStart).getOrElse {
                    NativeVpnRuntime.safeStop()
                    failSystemProxyStart(request, expectedEpoch, "invalid-start-receipt", "Zero Core 返回了无效的启动回执")
                    return
                }
                if (!parsed.ok || parsed.coreInstanceId.isNullOrBlank()) {
                    NativeVpnRuntime.safeStop()
                    failSystemProxyStart(
                        request,
                        expectedEpoch,
                        "core-start-failed",
                        parsed.error ?: "无法启动本地代理服务",
                        NativeVpnPolicy.sanitizeFailureStage(parsed.failureStage),
                        parsed.failureStageMs,
                    )
                    return
                }
                startedProxyHere = true
                managedPort = parsed.managedHttpProxyPort
                existingExternalTun = parsed.externalTunAttached
                currentSnap = try {
                    NativeVpnRuntime.safeSnapshot()?.let { JSONObject(it) }
                } catch (_: Exception) {
                    null
                }
                if (currentSnap == null ||
                    currentSnap.optString("coreInstanceId") != parsed.coreInstanceId ||
                    currentSnap.optString("configRevision") != parsed.configRevision ||
                    currentSnap.optString("profileId") != request.spec.profileId ||
                    !currentSnap.optBoolean("proxyRunning", false)) {
                    reject("native-start-unconfirmed", "运行配置回读未确认")
                    return
                }
            }

            if (!lifecycleGate.isEpochCurrent(expectedEpoch)) {
                reject("cancelled-by-stop", "系统代理开启已取消")
                return
            }

            val resolvedPort = managedPort
            if (resolvedPort == null || resolvedPort != initialPlan.httpProxyPort ||
                currentSnap?.optInt("managedHttpProxyPort", 0) != resolvedPort ||
                resolvedPort !in NativeVpnPolicy.MIN_HTTP_PROXY_PORT..NativeVpnPolicy.MAX_HTTP_PROXY_PORT) {
                reject(
                    "invalid-http-proxy-port",
                    "未检测到有效的本地混合代理端口",
                )
                return
            }
            val effectiveSpec = request.spec.copy(httpProxyPort = resolvedPort)

            // If TUN is already established, rebuild the TUN interface seamlessly with
            // `setHttpProxy(127.0.0.1:resolvedPort)` and current per-app policy without restarting Zero Core.
            if (lifecycleGate.isEstablished() && existingExternalTun) {
                handleStartRequest(PendingStart(expectedEpoch, effectiveSpec, request.result))
                return
            }

            val effectivePlan = NativeVpnPolicy.buildBuilderPlan(effectiveSpec, Build.VERSION.SDK_INT)
                .getOrElse { error ->
                    reject(
                        NativeVpnPolicy.sanitizeVpnStartReason(error.message, "invalid-vpn-spec"),
                        "系统代理启动参数无效",
                    )
                    return
                }

            val vpn = try {
                establishHttpProxyOnlyInterface(effectivePlan, resolvedPort, effectiveSpec.bypassMode)
            } catch (error: IllegalStateException) {
                if (error.message == "empty-whitelist-packages") {
                    reject(
                        "empty-whitelist-packages",
                        "所选代理应用均未安装在当前设备上，请至少选择一个已安装应用",
                    )
                    return
                }
                reject(
                    "vpn-establish-failed",
                    "无法创建系统代理会话",
                )
                return
            } catch (_: SecurityException) {
                reject(
                    "vpn-not-authorized",
                    "未授予 VPN 权限，无法开启系统代理",
                )
                return
            } catch (_: Exception) {
                reject(
                    "vpn-establish-failed",
                    "无法创建系统代理会话",
                )
                return
            }

            if (vpn == null) {
                reject(
                    "vpn-not-authorized",
                    "VPN 权限未授予或已被系统回收",
                )
                return
            }
            uncommittedInterface = vpn.fd
            if (!startForegroundCompat("系统代理已开启")) {
                reject("foreground-service-start-not-allowed", "系统拒绝维护代理前台服务，请回到应用前台重试")
                return
            }

            val receiptJson = JSONObject().apply {
                put("ok", true)
                put("systemProxyAttached", true)
                put("httpProxyPort", resolvedPort)
                put("managedHttpProxyPort", resolvedPort)
                put("externalTunAttached", false)
                put("dnsConfirmed", currentSnap?.optBoolean("dnsConfirmed", false) ?: false)
                put("dnsHijack", currentSnap?.optBoolean("dnsHijack", false) ?: false)
                currentSnap?.optString("coreInstanceId")?.takeIf { it.isNotEmpty() }?.let { put("coreInstanceId", it) }
                currentSnap?.optString("profileId")?.takeIf { it.isNotEmpty() }?.let { put("profileId", it) }
                currentSnap?.optString("configRevision")?.takeIf { it.isNotEmpty() }?.let { put("configRevision", it) }
            }.toString()

            val vpnHandles = sampleEstablishedVpn(vpn)
            val accepted = lifecycleGate.tryCommitSystemProxy(expectedEpoch) {
                closeHttpProxyOnlyPfd()
                httpProxyOnlyPfd.set(vpn.fd)
                uncommittedInterface = null
                systemProxyAttached.set(true)
                activeHttpProxyPort.set(resolvedPort)
                lastActiveSpec.set(effectiveSpec.forRebuild())
                starting.set(false)
                recordCommittedVpn(vpn, vpnHandles)
                request.result.complete(StartOutcome(true, null, null, receiptJson))
            }
            if (!accepted) {
                reject("cancelled-by-stop", "系统代理开启已取消")
            }
        } catch (_: Throwable) {
            reject("vpn-start-failed", "系统代理会话启动失败，请重试")
        } finally {
            if (lifecycleGate.isEpochCurrent(expectedEpoch)) {
                starting.set(false)
            }
        }
    }

    private fun failSystemProxyStart(
        request: PendingStart,
        expectedEpoch: Long,
        reason: String,
        message: String,
        failureStage: String? = null,
        failureStageMs: Long? = null,
    ) {
        lifecycleGate.clearInFlightStart(expectedEpoch)
        if (lifecycleGate.isEpochCurrent(expectedEpoch)) {
            starting.set(false)
            if (!lifecycleGate.isEstablished() && httpProxyOnlyPfd.get() == null) {
                clearSystemProxyBookkeeping()
            }
        }
        request.result.complete(
            StartOutcome(
                ok = false,
                reason = reason,
                message = message,
                rawReceipt = null,
                failureStage = failureStage,
                failureStageMs = failureStageMs,
            ),
        )
        if (lifecycleGate.isEpochCurrent(expectedEpoch) && !isServiceActive() &&
            pendingStart.get() == null && pendingSystemProxyStart.get() == null
        ) {
            stopForegroundCompat()
            stopSelf()
        }
    }

    private fun handleStartRequest(request: PendingStart, preserveSystemProxy: Boolean = true) {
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
            val effectiveHttpProxyPort = request.spec.httpProxyPort ?: if (preserveSystemProxy) {
                activeHttpProxyPort.get().takeIf { systemProxyAttached.get() && it in 1..65535 }
            } else {
                null
            }
            val effectiveSpec = request.spec.copy(httpProxyPort = effectiveHttpProxyPort)
            val planResult = NativeVpnPolicy.buildBuilderPlan(effectiveSpec, Build.VERSION.SDK_INT)
            val plan = planResult.getOrElse { error ->
                failStart(
                    request,
                    expectedEpoch,
                    NativeVpnPolicy.sanitizeVpnStartReason(error.message, "invalid-vpn-spec"),
                    "VPN 启动参数无效",
                )
                return
            }

            // Inspect whether the embedded proxy runtime is already running for the
            // same profile so TUN can be attached or rebuilt (e.g. after per-app
            // split-tunnel or system-proxy changes) without restarting or dropping the local proxy.
            val currentSnap = try {
                NativeVpnRuntime.safeSnapshot()?.let { JSONObject(it) }
            } catch (_: Exception) {
                null
            }
            val existingProxyRunning = currentSnap?.optBoolean("proxyRunning", false) ?: false
            val existingExternalTun = currentSnap?.optBoolean("externalTunAttached", false) ?: false
            val existingProfileId = currentSnap?.optString("profileId")?.takeIf { it.isNotEmpty() }
            reuseRunningProxy = !effectiveSpec.reloadConfig && existingProxyRunning && existingProfileId == effectiveSpec.profileId

            // Close any lightweight HTTP-Proxy-Only interface before establishing full TUN.
            closeHttpProxyOnlyPfd()

            // Cleanly detach any prior tunnel before establishing a fresh TUN descriptor
            // so no zombie tun0 interface remains and the local proxy stays alive when reused.
            unregisterPhysicalNetworkCallback()
            if (lifecycleGate.isEstablished() || existingExternalTun) {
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
                plan.httpProxyPort?.let { proxyPort ->
                    builder.setHttpProxy(ProxyInfo.buildDirectProxy("127.0.0.1", proxyPort))
                }
            }

            if (!applyBypassPackages(builder, plan, effectiveSpec.bypassMode, "TUN")) {
                failStart(
                    request,
                    expectedEpoch,
                    "empty-whitelist-packages",
                    "所选代理应用均未安装在当前设备上，请至少选择一个已安装应用",
                )
                return
            }

            if (!lifecycleGate.isStartCurrent(expectedEpoch)) {
                abortStaleStart(request, expectedEpoch)
                return
            }

            val vpn = try {
                establishTracked(builder)
            } catch (_: SecurityException) {
                failStart(request, expectedEpoch, "vpn-not-authorized", "系统拒绝建立 VPN 隧道，请重新授权")
                return
            } catch (_: Exception) {
                failStart(request, expectedEpoch, "vpn-establish-failed", "无法创建系统 TUN 接口")
                return
            }

            if (vpn == null) {
                failStart(request, expectedEpoch, "vpn-not-authorized", "VPN 权限未授予或已被系统回收")
                return
            }

            // Hold `ParcelFileDescriptor` across JNI handoff so Kotlin `.use` closes it
            // automatically if symbol resolution or JNI throws before Rust calls `detachFd()`.
            val rawReceipt = try {
                vpn.fd.use { pfd ->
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
                            DefaultNetworkProtector(this),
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

            if (!parsed.ok || !parsed.externalTunAttached || !parsed.protectedEgress ||
                parsed.coreInstanceId.isNullOrBlank() ||
                (plan.httpProxyPort != null && parsed.managedHttpProxyPort != plan.httpProxyPort)) {
                rollbackNative()
                failStart(
                    request,
                    expectedEpoch,
                    "core-start-failed",
                    parsed.error ?: "Zero Core 未能确认外部 TUN 与出站保护就绪",
                    NativeVpnPolicy.sanitizeFailureStage(parsed.failureStage),
                    parsed.failureStageMs,
                )
                return
            }

            // Atomically serialize physical network callback registration, connected
            // foreground notification update, `established = true`, and `StartOutcome(ok = true)`
            // under the exact same gate lock used by `onRevoke()`.
            // `ok = true` is NEVER emitted until EVERY rollback-capable step succeeds.
            val connectedNotificationText = if (plan.httpProxyPort != null) {
                "已连接 · TUN 与系统代理运行中"
            } else {
                "已连接 · 正在保护网络流量"
            }
            val vpnHandles = sampleEstablishedVpn(vpn)
            lifecycleGate.finalizeStart(
                expectedEpoch = expectedEpoch,
                registerCallback = { registerPhysicalNetworkCallback() },
                unregisterCallback = { unregisterPhysicalNetworkCallback() },
                updateConnectedNotification = { startForegroundCompat(connectedNotificationText) },
                onCommit = {
                    starting.set(false)
                    lastActiveSpec.set(effectiveSpec.forRebuild())
                    if (plan.httpProxyPort != null) {
                        systemProxyAttached.set(true)
                        activeHttpProxyPort.set(plan.httpProxyPort)
                    } else {
                        systemProxyAttached.set(false)
                        activeHttpProxyPort.set(0)
                    }
                    activeIdentity.set(
                        PlatformIdentity(
                            coreInstanceId = parsed.coreInstanceId,
                            profileId = parsed.profileId ?: effectiveSpec.profileId,
                            configRevision = parsed.configRevision ?: "0",
                        ),
                    )
                    recordCommittedVpn(vpn, vpnHandles)
                    request.result.complete(
                        StartOutcome(
                            ok = true,
                            reason = null,
                            message = null,
                            rawReceipt = JSONObject(rawReceipt).apply {
                                put("systemProxyAttached", plan.httpProxyPort != null)
                                if (plan.httpProxyPort != null) put("httpProxyPort", plan.httpProxyPort)
                            }.toString(),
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
        failureStage: String? = null,
        failureStageMs: Long? = null,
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
                failureStage = failureStage,
                failureStageMs = failureStageMs,
            ),
        )
        if (lifecycleGate.isEpochCurrent(expectedEpoch) && !isServiceActive() &&
            pendingStart.get() == null && pendingSystemProxyStart.get() == null
        ) {
            stopForegroundCompat()
            stopSelf()
        }
    }

    private fun stopTunnelAndCore(revoked: Boolean): String {
        releaseStoppedPlatform()
        return NativeVpnRuntime.safeStop()
    }

    private fun releaseStoppedPlatform() {
        if (isOwnVpnActive()) recordOwnVpnRevoke()
        unregisterPhysicalNetworkCallback()
        clearSystemProxyBookkeeping()
        lifecycleGate.clearEstablished()
        starting.set(false)
        activeIdentity.set(null)
    }

    private fun detachTunnelOnly(revoked: Boolean): String {
        if (lifecycleGate.isEstablished()) recordOwnVpnRevoke()
        unregisterPhysicalNetworkCallback()
        if (revoked) {
            clearSystemProxyBookkeeping()
        }
        lifecycleGate.clearEstablished()
        starting.set(false)
        activeIdentity.set(null)
        return NativeVpnRuntime.safeDetachTun()
    }

    private fun transportRankOf(caps: NetworkCapabilities): Int =
        Companion.transportRankOf(caps)

    private fun extractLinkFingerprintParts(
        linkProperties: LinkProperties,
    ): Triple<Set<String>, Set<String>, Set<String>> {
        val defaultRoutes = linkedSetOf<String>()
        for (route in linkProperties.routes) {
            if (route.isDefaultRoute) {
                val dest = route.destination.toString()
                val gw = route.gateway?.hostAddress ?: ""
                defaultRoutes.add("$dest->$gw")
            }
        }
        val families = linkedSetOf<String>()
        for (la in linkProperties.linkAddresses) {
            val addr = la.address
            when (addr) {
                is Inet4Address -> {
                    if (!addr.isLoopbackAddress && !addr.isLinkLocalAddress) {
                        families.add("v4:${addr.hostAddress}/${la.prefixLength}")
                    }
                }
                is Inet6Address -> {
                    if (!addr.isLoopbackAddress && !addr.isLinkLocalAddress) {
                        families.add("v6:${addr.hostAddress}/${la.prefixLength}")
                    }
                }
            }
        }
        val dnsServers = linkProperties.dnsServers
            .mapNotNull { it.hostAddress }
            .toSet()
        return Triple(defaultRoutes, families, dnsServers)
    }

    private fun buildPhysicalSnapshot(
        cm: ConnectivityManager,
        network: Network,
        capsOverride: NetworkCapabilities? = null,
        linkOverride: LinkProperties? = null,
    ): NativeVpnPolicy.PhysicalNetworkSnapshot? {
        val caps = capsOverride ?: runCatching { cm.getNetworkCapabilities(network) }.getOrNull() ?: return null
        val hasInternet = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
        val notVpn = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
        if (!hasInternet || !notVpn) return null
        val validated = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
        val link = linkOverride ?: runCatching { cm.getLinkProperties(network) }.getOrNull()
        val (routes, families, dns) = if (link != null) {
            extractLinkFingerprintParts(link)
        } else {
            Triple(emptySet(), emptySet(), emptySet())
        }
        return NativeVpnPolicy.PhysicalNetworkSnapshot(
            handle = network.networkHandle,
            hasInternet = true,
            notVpn = true,
            validated = validated,
            transportRank = transportRankOf(caps),
            interfaceName = link?.interfaceName,
            defaultRoutes = routes,
            addressFamilies = families,
            dnsServers = dns,
        )
    }

    private fun registerPhysicalNetworkCallback(): Boolean {
        unregisterPhysicalNetworkCallback()
        val cm = getSystemService(Context.CONNECTIVITY_SERVICE) as? ConnectivityManager ?: return false
        val coalescer = NativeVpnPolicy.NetworkChangeCoalescer(
            debounceMs = NativeVpnPolicy.NETWORK_CHANGE_DEBOUNCE_MS,
            maxDelayMs = NativeVpnPolicy.NETWORK_CHANGE_MAX_DELAY_MS,
            scheduler = NativeVpnPolicy.ExecutorDebounceScheduler(networkDebounceExecutor),
            nowNs = { SystemClock.elapsedRealtimeNanos() },
            onNetworkChangedWithDetail = { dispatch -> notifyNativeNetworkChanged(dispatch) },
        )
        @Suppress("DEPRECATION")
        val initial = runCatching {
            cm.allNetworks.mapNotNull { net -> buildPhysicalSnapshot(cm, net) }
        }.getOrDefault(emptyList())
        coalescer.seedBaseline(initial)
        networkCoalescer.set(coalescer)

        val request = NetworkRequest.Builder()
            .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
            .addCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            .build()
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) {
                val eventElapsedNs = SystemClock.elapsedRealtimeNanos()
                val snapshot = buildPhysicalSnapshot(cm, network) ?: return
                coalescer.onLinkPropertiesUpdated(
                    handle = snapshot.handle,
                    interfaceName = snapshot.interfaceName,
                    defaultRoutes = snapshot.defaultRoutes,
                    addressFamilies = snapshot.addressFamilies,
                    dnsServers = snapshot.dnsServers,
                    hasInternet = snapshot.hasInternet,
                    notVpn = snapshot.notVpn,
                    validated = snapshot.validated,
                    transportRank = snapshot.transportRank,
                    eventElapsedNs = eventElapsedNs,
                )
            }

            override fun onCapabilitiesChanged(network: Network, networkCapabilities: NetworkCapabilities) {
                val eventElapsedNs = SystemClock.elapsedRealtimeNanos()
                val hasInternet = networkCapabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                val notVpn = networkCapabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
                val validated = networkCapabilities.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                coalescer.onCapabilitiesUpdated(
                    handle = network.networkHandle,
                    hasInternet = hasInternet,
                    notVpn = notVpn,
                    validated = validated,
                    transportRank = transportRankOf(networkCapabilities),
                    eventElapsedNs = eventElapsedNs,
                )
            }

            override fun onLinkPropertiesChanged(network: Network, linkProperties: LinkProperties) {
                val eventElapsedNs = SystemClock.elapsedRealtimeNanos()
                val caps = runCatching { cm.getNetworkCapabilities(network) }.getOrNull() ?: return
                val hasInternet = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                val notVpn = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
                val validated = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
                val (routes, families, dns) = extractLinkFingerprintParts(linkProperties)
                coalescer.onLinkPropertiesUpdated(
                    handle = network.networkHandle,
                    interfaceName = linkProperties.interfaceName,
                    defaultRoutes = routes,
                    addressFamilies = families,
                    dnsServers = dns,
                    hasInternet = hasInternet,
                    notVpn = notVpn,
                    validated = validated,
                    transportRank = transportRankOf(caps),
                    eventElapsedNs = eventElapsedNs,
                )
            }

            override fun onLost(network: Network) {
                val eventElapsedNs = SystemClock.elapsedRealtimeNanos()
                coalescer.onNetworkLost(network.networkHandle, eventElapsedNs = eventElapsedNs)
            }
        }
        return try {
            cm.registerNetworkCallback(request, callback)
            networkCallback.set(callback)
            true
        } catch (_: Exception) {
            networkCallback.set(null)
            networkCoalescer.getAndSet(null)?.reset()
            false
        }
    }

    private fun unregisterPhysicalNetworkCallback() {
        networkCoalescer.getAndSet(null)?.reset()
        pendingNetworkDispatch.set(null)
        val callback = networkCallback.getAndSet(null) ?: return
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

    private fun notifyNativeNetworkChanged(dispatch: NativeVpnPolicy.NetworkChangeDispatch) {
        // Coalesce onto a dedicated control executor so network generation updates
        // never wait behind unrelated VPN lifecycle tasks while still preserving
        // single-owner ordering and submitting the latest generation once.
        val hadPending = pendingNetworkDispatch.getAndSet(dispatch) != null
        if (hadPending) return
        networkNotifyExecutor.execute {
            while (true) {
                val current = pendingNetworkDispatch.getAndSet(null) ?: break
                val notifyStartNs = SystemClock.elapsedRealtimeNanos()
                val generation = NativeVpnRuntime.safeNotifyNetworkChanged()
                val ackElapsedNs = SystemClock.elapsedRealtimeNanos()
                if (generation < 0L) {
                    // Native notification panicked or timed out; do not treat as idle (0)
                    // or advance optimistic state. Next snapshot will reconcile runtime state.
                    continue
                }
                val sample = NativeVpnPolicy.NetworkSwitchTraceSample(
                    eventElapsedNs = current.eventElapsedNs,
                    notifyElapsedNs = notifyStartNs,
                    ackElapsedNs = ackElapsedNs,
                    networkGeneration = generation,
                    trigger = current.trigger,
                    primaryHandle = current.primaryHandle,
                )
                networkSwitchTrace.record(sample)
                if (generation > 0L) {
                    // Best-effort backward-compatible nativeCommand JSON with `event_elapsed_ns`
                    // so N0 telemetry can correlate Kotlin callback -> notify -> ACK timings
                    // without modifying any of the 14 frozen runtime JNI exports.
                    NativeVpnRuntime.safeCommand(sample.toNativeCommandJson())
                }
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
            clearSystemProxyBookkeeping()
        }
        cancelPendingStart("foreground-service-start-not-allowed", "系统拒绝启动 VPN 前台服务")
        cancelPendingSystemProxyStart("foreground-service-start-not-allowed", "系统拒绝启动系统代理前台服务")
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
        val failureStage: String? = null,
        val failureStageMs: Long? = null,
    )

    private class PendingStart(
        val epoch: Long,
        val spec: NativeVpnPolicy.VpnStartSpec,
        val result: CompletableFuture<StartOutcome>,
    )

    companion object {
        const val ACTION_START = "org.zerodenet.znetsink.nativeio.VPN_START"
        const val ACTION_START_SYSTEM_PROXY = "org.zerodenet.znetsink.nativeio.VPN_START_SYSTEM_PROXY"
        const val NOTIFICATION_CHANNEL_ID = "znet_vpn_channel"
        private const val NOTIFICATION_ID = 0x5a4e5310
        private const val START_TIMEOUT_SECONDS = 35L
        private const val STOP_TIMEOUT_SECONDS = 20L

        private val vpnExecutor = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "znet-vpn-service").apply { isDaemon = true }
        }
        private val networkDebounceExecutor = Executors.newSingleThreadScheduledExecutor { runnable ->
            Thread(runnable, "znet-vpn-net-debounce").apply { isDaemon = true }
        }
        private val networkNotifyExecutor = Executors.newSingleThreadExecutor { runnable ->
            Thread(runnable, "znet-vpn-net-notify").apply { isDaemon = true }
        }
        private val pendingNetworkDispatch = AtomicReference<NativeVpnPolicy.NetworkChangeDispatch?>(null)
        internal val networkSwitchTrace = NativeVpnPolicy.NetworkSwitchTraceBuffer()
        private val lifecycleGate = NativeVpnPolicy.VpnLifecycleGate()
        private val proxyOpEpoch = AtomicLong(0L)
        private val activeService = AtomicReference<ZNetVpnService?>(null)
        private val pendingStart = AtomicReference<PendingStart?>(null)
        private val pendingSystemProxyStart = AtomicReference<PendingStart?>(null)
        private val pendingStop = AtomicReference<CompletableFuture<String>?>(null)

        private val starting = AtomicBoolean(false)
        private val activeIdentity = AtomicReference<PlatformIdentity?>(null)
        private val systemProxyAttached = AtomicBoolean(false)
        private val activeHttpProxyPort = AtomicInteger(0)
        private val httpProxyOnlyPfd = AtomicReference<ParcelFileDescriptor?>(null)
        private val lastActiveSpec = AtomicReference<NativeVpnPolicy.VpnStartSpec?>(null)
        private val lastOwnVpnRevokeMs = AtomicLong(-1L)
        internal val legacyVpnOwnership = NativeVpnPolicy.LegacyVpnOwnership()

        private fun recordOwnVpnRevoke() {
            val now = SystemClock.elapsedRealtime()
            lastOwnVpnRevokeMs.set(now)
            legacyVpnOwnership.revoked(now)
        }

        internal fun millisSinceOwnVpnRevoke(): Long? = lastOwnVpnRevokeMs.get()
            .takeIf { it >= 0 }?.let { SystemClock.elapsedRealtime() - it }

        // Protect sockets against ZNet's own active VpnService (either HTTP-proxy-only or TUN VPN).
        // Returns null when ZNet does not own an active VpnService so DefaultNetworkProtector
        // resolves a fresh live non-VPN upstream from ConnectivityManager.
        internal fun protectActiveVpnSocket(fd: Int): Boolean? =
            if ((systemProxyAttached.get() && httpProxyOnlyPfd.get() != null) ||
                lifecycleGate.isEstablished()
            ) {
                activeService.get()?.protect(fd) ?: false
            } else {
                null
            }

        internal fun isOwnVpnActive(): Boolean =
            (systemProxyAttached.get() && httpProxyOnlyPfd.get() != null) ||
                lifecycleGate.isEstablished()

        internal fun transportRankOf(caps: NetworkCapabilities): Int = when {
            caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> 3
            caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> 2
            caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> 1
            else -> 0
        }

        private fun isServiceActive(): Boolean =
            starting.get() || lifecycleGate.isEstablished() || systemProxyAttached.get()

        private fun closeHttpProxyOnlyPfd() {
            val pfd = httpProxyOnlyPfd.getAndSet(null) ?: return
            recordOwnVpnRevoke()
            try {
                pfd.close()
            } catch (_: Exception) {
                // Best-effort descriptor close.
            }
        }

        private fun clearSystemProxyBookkeeping() {
            closeHttpProxyOnlyPfd()
            systemProxyAttached.set(false)
            activeHttpProxyPort.set(0)
        }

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

        private fun cancelPendingSystemProxyStart(reason: String, message: String) {
            pendingSystemProxyStart.getAndSet(null)?.result?.complete(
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
        internal fun requestStartProxy(context: Context, spec: NativeVpnPolicy.VpnStartSpec): StartOutcome {
            if (!NativeVpnRuntime.isAvailable()) {
                return StartOutcome(
                    ok = false,
                    reason = "bundled-kernel-unavailable",
                    message = "内置 Zero Core 动态库不可用",
                    rawReceipt = null,
                )
            }
            val plan = NativeVpnPolicy.buildBuilderPlan(spec, Build.VERSION.SDK_INT).getOrElse { error ->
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
                    // If a previous VPN tunnel or system proxy session was active, tear it down
                    // before replacing the runtime with a fresh proxy-only instance.
                    if (lifecycleGate.isEstablished() || systemProxyAttached.get() || httpProxyOnlyPfd.get() != null) {
                        val svc = activeService.get()
                        if (svc != null) {
                            svc.stopTunnelAndCore(revoked = false)
                            svc.stopForegroundCompat()
                            svc.stopSelf()
                        } else {
                            clearSystemProxyBookkeeping()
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
                            DefaultNetworkProtector(context),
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
                                failureStage = NativeVpnPolicy.sanitizeFailureStage(parsed.failureStage),
                                failureStageMs = parsed.failureStageMs,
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
                            failureStage = "native_start_exception",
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

        internal fun requestEnableSystemProxy(
            context: Context,
            spec: NativeVpnPolicy.VpnStartSpec,
        ): StartOutcome {
            if (!NativeVpnPolicy.isSystemProxySupported(Build.VERSION.SDK_INT)) {
                return StartOutcome(
                    ok = false,
                    reason = "system-proxy-unsupported",
                    message = "系统代理需要 Android 10 及以上版本",
                    rawReceipt = null,
                )
            }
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
            pendingSystemProxyStart.getAndSet(pending)?.result?.complete(
                StartOutcome(
                    ok = false,
                    reason = "superseded",
                    message = "新的系统代理启动请求已取代旧请求",
                    rawReceipt = null,
                ),
            )
            val intent = Intent(context.applicationContext, ZNetVpnService::class.java).apply {
                action = ACTION_START_SYSTEM_PROXY
            }
            try {
                ContextCompat.startForegroundService(context.applicationContext, intent)
            } catch (_: Exception) {
                pendingSystemProxyStart.compareAndSet(pending, null)
                lifecycleGate.clearInFlightStart(epoch)
                return StartOutcome(
                    ok = false,
                    reason = "vpn-service-start-failed",
                    message = "无法启动系统代理前台服务",
                    rawReceipt = null,
                )
            }
            return try {
                future.get(START_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            } catch (_: Exception) {
                val rollbackEpoch = lifecycleGate.invalidateForTimeout()
                pendingSystemProxyStart.compareAndSet(pending, null)
                vpnExecutor.execute {
                    if (lifecycleGate.isEpochCurrent(rollbackEpoch) && !lifecycleGate.isEstablished()) {
                        clearSystemProxyBookkeeping()
                        activeService.get()?.let { svc ->
                            svc.stopForegroundCompat()
                            svc.stopSelf()
                        }
                    }
                }
                StartOutcome(
                    ok = false,
                    reason = "vpn-start-timeout",
                    message = "等待开启系统代理超时",
                    rawReceipt = null,
                )
            }
        }

        /**
         * Disable Android system HTTP proxy cleanly:
         * - If TUN is currently active, rebuild the TUN interface WITHOUT `setHttpProxy`
         *   while keeping TUN, per-app policy, and Zero Core running.
         * - If TUN is off, close the lightweight HTTP-Proxy-Only VPN interface and stop
         *   `ZNetVpnService` while leaving the embedded Zero Core local proxy running.
         */
        fun requestDisableSystemProxy(context: Context): String {
            cancelPendingSystemProxyStart("cancelled-by-stop", "系统代理开启已被关闭请求取消")
            val future = CompletableFuture<String>()
            vpnExecutor.execute {
                val wasAttached = systemProxyAttached.get() || httpProxyOnlyPfd.get() != null
                if (!wasAttached) {
                    clearSystemProxyBookkeeping()
                    if (!lifecycleGate.isEstablished() && !starting.get()) {
                        activeService.get()?.let { svc ->
                            svc.stopForegroundCompat()
                            svc.stopSelf()
                        }
                    }
                    future.complete("""{"ok":true,"stopped":true,"wasRunning":false}""")
                    return@execute
                }
                val svc = activeService.get()
                if (lifecycleGate.isEstablished() && svc != null) {
                    val baseSpec = lastActiveSpec.get()
                    if (baseSpec != null) {
                        clearSystemProxyBookkeeping()
                        val rebuildFuture = CompletableFuture<StartOutcome>()
                        val rebuildEpoch = lifecycleGate.beginStart { reason, message ->
                            rebuildFuture.complete(StartOutcome(false, reason, message, null))
                        }
                        svc.handleStartRequest(
                            PendingStart(rebuildEpoch, baseSpec.copy(httpProxyPort = null), rebuildFuture),
                            preserveSystemProxy = false,
                        )
                        val outcome = try {
                            rebuildFuture.get(START_TIMEOUT_SECONDS, TimeUnit.SECONDS)
                        } catch (_: Exception) {
                            StartOutcome(false, "vpn-start-timeout", "重建 TUN 接口超时", null)
                        }
                        if (outcome.ok) {
                            future.complete("""{"ok":true,"stopped":true,"wasRunning":true}""")
                        } else {
                            val err = NativeVpnPolicy.sanitizeVpnStartReason(outcome.reason, "tun-rebuild-failed")
                            future.complete("""{"ok":false,"stopped":false,"wasRunning":true,"error":"$err"}""")
                        }
                        return@execute
                    }
                }
                // TUN is off: tear down HTTP-Proxy-Only VPN service while keeping local Zero Core running.
                clearSystemProxyBookkeeping()
                if (!lifecycleGate.isEstablished()) {
                    svc?.stopForegroundCompat()
                    svc?.stopSelf()
                }
                future.complete("""{"ok":true,"stopped":true,"wasRunning":true}""")
            }
            return try {
                future.get(STOP_TIMEOUT_SECONDS, TimeUnit.SECONDS)
            } catch (_: Exception) {
                """{"ok":false,"stopped":false,"wasRunning":true,"error":"vpn-stop-timeout"}"""
            }
        }

        /**
         * Detach ONLY the Android VPN TUN interface while leaving the embedded Zero Core
         * proxy runtime running. If Android System Proxy is enabled, seamlessly transition
         * `ZNetVpnService` to a lightweight HTTP-Proxy-Only session (preserving per-app policy)
         * instead of stopping it.
         */
        fun requestDetachTun(context: Context): String {
            val stopEpoch = lifecycleGate.invalidateForStop { recordOwnVpnRevoke() }
            cancelPendingStart("cancelled-by-stop", "VPN TUN 启动已被关闭请求取消")
            val future = CompletableFuture<String>()
            pendingStop.getAndSet(future)?.complete(
                """{"ok":false,"stopped":false,"wasRunning":true,"error":"superseded-by-newer-stop"}""",
            )
            vpnExecutor.execute {
                val svc = activeService.get()
                val keepSystemProxy = systemProxyAttached.get() &&
                    activeHttpProxyPort.get() in NativeVpnPolicy.MIN_HTTP_PROXY_PORT..NativeVpnPolicy.MAX_HTTP_PROXY_PORT &&
                    NativeVpnPolicy.isSystemProxySupported(Build.VERSION.SDK_INT)
                val detachJson = if (svc != null) {
                    svc.detachTunnelOnly(revoked = false)
                } else {
                    lifecycleGate.clearEstablished()
                    starting.set(false)
                    activeIdentity.set(null)
                    NativeVpnRuntime.safeDetachTun()
                }
                if (lifecycleGate.isEpochCurrent(stopEpoch)) {
                    val savedSpec = lastActiveSpec.get()
                    val proxyPort = activeHttpProxyPort.get()
                    val transitioned = if (keepSystemProxy && svc != null && savedSpec != null) {
                        val plan = NativeVpnPolicy.buildBuilderPlan(
                            savedSpec.copy(httpProxyPort = proxyPort),
                            Build.VERSION.SDK_INT,
                        ).getOrNull()
                        val vpn = if (plan != null) {
                            runCatching {
                                svc.establishHttpProxyOnlyInterface(plan, proxyPort, savedSpec.bypassMode)
                            }.getOrNull()
                        } else {
                            null
                        }
                        if (vpn != null) {
                            val vpnHandles = svc.sampleEstablishedVpn(vpn)
                            val committed = lifecycleGate.runIfEpochCurrent(stopEpoch) {
                                closeHttpProxyOnlyPfd()
                                httpProxyOnlyPfd.set(vpn.fd)
                                systemProxyAttached.set(true)
                                activeHttpProxyPort.set(proxyPort)
                                svc.recordCommittedVpn(vpn, vpnHandles)
                                svc.startForegroundCompat("系统代理已开启 · 127.0.0.1:$proxyPort")
                            }
                            if (!committed) runCatching { vpn.fd.close() }
                            committed
                        } else {
                            clearSystemProxyBookkeeping()
                            false
                        }
                    } else {
                        clearSystemProxyBookkeeping()
                        false
                    }
                    if (!transitioned && lifecycleGate.isEpochCurrent(stopEpoch)) {
                        svc?.stopForegroundCompat()
                        svc?.stopSelf()
                    }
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
            val stopEpoch = lifecycleGate.invalidateForStop { recordOwnVpnRevoke() }
            cancelPendingStart("cancelled-by-stop", "VPN 启动已被停止请求取消")
            cancelPendingSystemProxyStart("cancelled-by-stop", "系统代理启动已被停止请求取消")
            val future = CompletableFuture<String>()
            pendingStop.getAndSet(future)?.complete(
                """{"ok":false,"stopped":false,"wasRunning":true,"error":"superseded-by-newer-stop"}""",
            )
            vpnExecutor.execute {
                val svc = activeService.get()
                val stopJson = if (svc != null) {
                    svc.stopTunnelAndCore(revoked = false)
                } else {
                    clearSystemProxyBookkeeping()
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

        // The executor orders platform release with starts; JNI validates the
        // expected owner under the RuntimeSlot transition lock before stopping.
        fun requestStopExpected(instance: String, revision: String): String {
            val admittedEpoch = lifecycleGate.currentEpoch()
            val future = CompletableFuture<String>()
            vpnExecutor.execute {
                if (!lifecycleGate.isEpochCurrent(admittedEpoch)) {
                    future.complete("""{"ok":false,"stopped":false,"wasRunning":false,"error":"stale_identity"}""")
                    return@execute
                }
                val raw = NativeVpnRuntime.safeStopExpected(instance, revision)
                val receipt = NativeVpnPolicy.parseStopReceipt(raw).getOrNull()
                if (receipt != null && receipt.ok && receipt.stopped && receipt.wasRunning &&
                    receipt.coreInstanceId == instance && receipt.configRevision == revision) {
                    val svc = activeService.get()
                    if (svc != null) svc.releaseStoppedPlatform() else {
                        clearSystemProxyBookkeeping()
                        lifecycleGate.clearEstablished()
                        starting.set(false)
                        activeIdentity.set(null)
                    }
                    if (lifecycleGate.isEpochCurrent(admittedEpoch)) {
                        svc?.stopForegroundCompat()
                        svc?.stopSelf()
                    }
                }
                future.complete(raw)
            }
            return try { future.get(STOP_TIMEOUT_SECONDS, TimeUnit.SECONDS) } catch (_: Exception) {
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
            val runtimeLoaded = NativeVpnRuntime.isLoaded()
            val bundledAvailable = if (runtimeLoaded) {
                true
            } else if (NativeVpnRuntime.hasLoadAttempted()) {
                false
            } else {
                NativeVpnRuntime.isLibraryPresent(app)
            }
            val runtimeRaw = if (runtimeLoaded) NativeVpnRuntime.safeSnapshot() else null
            val runtimeObj = try {
                if (runtimeRaw != null) JSONObject(runtimeRaw) else null
            } catch (_: Exception) {
                null
            }
            if (runtimeLoaded && (runtimeRaw == null ||
                NativeVpnPolicy.parseSnapshotReceipt(runtimeRaw).isFailure)) {
                throw IllegalStateException("vpn-snapshot-unavailable")
            }
            val coreVersion = runtimeObj?.optString("coreVersion")?.takeIf { it.isNotEmpty() }
                ?: if (runtimeLoaded) NativeVpnRuntime.safeCoreVersion() else null

            val osAuthorized = try {
                VpnService.prepare(app) == null
            } catch (_: Exception) {
                false
            }
            val isRevoked = lifecycleGate.isRevoked()
            val effectiveAuthorized = osAuthorized && !isRevoked
            val physicalOnline = hasPhysicalInternetNetwork(app)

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

            val systemProxySupported = NativeVpnPolicy.isSystemProxySupported(Build.VERSION.SDK_INT)
            val effectiveSystemProxyAttached =
                systemProxySupported && effectiveAuthorized && runtimeProxyRunning && systemProxyAttached.get()
            val effectiveHttpProxyPort = activeHttpProxyPort.get()
                .takeIf { effectiveSystemProxyAttached && it in NativeVpnPolicy.MIN_HTTP_PROXY_PORT..NativeVpnPolicy.MAX_HTTP_PROXY_PORT }

            return JSONObject().apply {
                put("bundledKernelAvailable", bundledAvailable)
                if (coreVersion != null) put("coreVersion", coreVersion)
                put("authorized", effectiveAuthorized)
                put("tunnelEstablished", lifecycleGate.isEstablished())
                put("systemProxySupported", systemProxySupported)
                put("systemProxyAttached", effectiveSystemProxyAttached)
                if (effectiveHttpProxyPort != null) {
                    put("httpProxyPort", effectiveHttpProxyPort)
                }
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
