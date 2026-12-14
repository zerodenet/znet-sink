package org.zerodenet.znetsink.nativeio

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.VpnService
import android.os.Build
import android.os.ParcelFileDescriptor
import android.os.Process
import android.os.SystemClock
import android.util.Log
import androidx.annotation.Keep
import java.io.IOException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

@Keep
class DefaultNetworkProtector(context: Context) {
    private val observer = ProtectNetworkObserver.get(context)
    private val lastError = AtomicReference<String?>(null)

    private fun recordReject(code: String) {
        if (lastError.getAndSet(code) != code) Log.w("ZNetProtect", code)
    }

    /**
     * Non-blocking JNI entry point (`protectStatus(I)I`) per contract-protect-retry.md.
     * Returns [PROTECT_OK] (0), [PROTECT_RETRY_OWN_VPN_REVOKING] (1), or [PROTECT_FAIL_CLOSED] (-1).
     * Never calls `SystemClock.sleep`; Rust handles bounded async backoff retries.
     */
    @Keep
    fun protectStatus(fd: Int): Int {
        val observer = observer
        return NativeVpnPolicy.evaluateProtectStatus(
            fd = fd,
            protectActiveVpn = { socketFd -> ZNetVpnService.protectActiveVpnSocket(socketFd) },
            readSnapshot = {
                observer?.snapshot()?.let { NativeVpnPolicy.ProtectNetworkSnapshot(it.active, it.all) }
            },
            refreshSnapshot = {
                observer?.refresh()?.let { NativeVpnPolicy.ProtectNetworkSnapshot(it.active, it.all) }
            },
            decisionOf = { snap ->
                NativeVpnPolicy.protectDecision(
                    snap.active,
                    snap.all,
                    ZNetVpnService.millisSinceOwnVpnRevoke(),
                    ZNetVpnService.legacyVpnOwnership.revokingHandle(SystemClock.elapsedRealtime()),
                )
            },
            bindNetwork = { network ->
                try {
                    ParcelFileDescriptor.fromFd(fd).use { network.bindSocket(it.fileDescriptor) }
                    true
                } catch (_: IOException) {
                    false
                }
            },
            onBindFailed = {
                // Refresh immediately for the next socket. A second bind on this
                // descriptor would exceed the one-bind contract or bypass a VPN
                // which appeared after the first snapshot.
                observer?.invalidateAndRefresh()
            },
            onReject = { code -> recordReject(code) },
            onSuccess = { lastError.set(null) },
        )
    }

    /**
     * Legacy boolean ABI wrapper (`protect(I)Z`). Shares the exact same single
     * non-blocking policy check as [protectStatus] and never sleeps.
     */
    @Keep
    fun protect(fd: Int): Boolean = protectStatus(fd) == PROTECT_OK

    companion object {
        const val PROTECT_OK = NativeVpnPolicy.PROTECT_OK
        const val PROTECT_RETRY_OWN_VPN_REVOKING = NativeVpnPolicy.PROTECT_RETRY_OWN_VPN_REVOKING
        const val PROTECT_FAIL_CLOSED = NativeVpnPolicy.PROTECT_FAIL_CLOSED
    }
}

/** One process-wide passive callback, not one callback per native session. */
internal class ProtectNetworkObserver(private val connectivity: ConnectivityManager) {
    data class Snapshot(
        val active: NativeVpnPolicy.ProtectNetworkCandidate<Network>?,
        val all: List<NativeVpnPolicy.ProtectNetworkCandidate<Network>>,
    ) {
        fun decision() = NativeVpnPolicy.protectDecision(
            active, all, ZNetVpnService.millisSinceOwnVpnRevoke(),
            ZNetVpnService.legacyVpnOwnership.revokingHandle(SystemClock.elapsedRealtime()),
        )
    }

    private val cache = NativeVpnPolicy.ProtectSnapshotCache<Snapshot>()
    private val knownOwnVpnHandle = AtomicLong(-1L)
    private val callback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) { invalidateAndRefresh() }
        override fun onLost(network: Network) {
            knownOwnVpnHandle.compareAndSet(network.networkHandle, -1L)
            ZNetVpnService.legacyVpnOwnership.lost(network.networkHandle)
            invalidateAndRefresh()
        }
        override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) {
            rememberOwnVpn(network, caps)
            invalidateAndRefresh()
        }
    }
    private val defaultCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) { invalidateAndRefresh() }
        override fun onLost(network: Network) { invalidateAndRefresh() }
    }
    private val registered = runCatching {
        connectivity.registerNetworkCallback(NetworkRequest.Builder().clearCapabilities().build(), callback)
        try {
            connectivity.registerDefaultNetworkCallback(defaultCallback)
        } catch (error: RuntimeException) {
            connectivity.unregisterNetworkCallback(callback)
            throw error
        }
    }.isSuccess

    private fun rememberOwnVpn(network: Network, caps: NetworkCapabilities) {
        // getOwnerUid was not public in API 29; some vendor builds do not
        // have the method at all. Unknown ownership never gets a grace period.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R &&
            caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) &&
            runCatching { caps.ownerUid == Process.myUid() }.getOrDefault(false)
        ) {
            knownOwnVpnHandle.set(network.networkHandle)
        }
    }

    private fun snapshotNetwork(network: Network): NativeVpnPolicy.ProtectNetworkCandidate<Network>? {
        val caps = connectivity.getNetworkCapabilities(network) ?: return null
        rememberOwnVpn(network, caps)
        return NativeVpnPolicy.ProtectNetworkCandidate(
            network = network,
            handle = network.networkHandle,
            hasInternet = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET),
            notVpn = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN),
            validated = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED),
            transportRank = ZNetVpnService.transportRankOf(caps),
            // Positive ownership only. Older releases or redacted ownerUid
            // do not qualify for the grace period and remain fail-closed.
            ownedByApp = caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) &&
                knownOwnVpnHandle.get() == network.networkHandle,
            vpnTransport = caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN),
        )
    }

    @Suppress("DEPRECATION")
    fun vpnHandlesForAttribution(afterEstablish: Boolean): Set<Long>? = runCatching {
        connectivity.allNetworks.mapNotNullTo(mutableSetOf()) { network ->
            val caps = connectivity.getNetworkCapabilities(network) ?: return null
            val vpn = caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)
            val notVpn = caps.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN)
            if (afterEstablish && !vpn && !notVpn) return null
            network.networkHandle.takeIf { vpn || !notVpn }
        }
    }.getOrNull()

    fun snapshot(): Snapshot? = cache.read() ?: refresh()

    fun invalidateAndRefresh(): Snapshot? {
        cache.invalidate()
        return refresh()
    }

    @Suppress("DEPRECATION")
    fun refresh(): Snapshot? {
        val generation = cache.generation()
        val ownership = ZNetVpnService.legacyVpnOwnership
        val ownershipGeneration = ownership.generation()
        val result = runCatching {
            val active = connectivity.activeNetwork
            val all = connectivity.allNetworks.map { snapshotNetwork(it) ?: return null }
            val selected = active?.let { network ->
                all.firstOrNull { it.network == network } ?: snapshotNetwork(network) ?: return null
            }
            Snapshot(selected, all)
        }.getOrNull() ?: return null
        if (registered && !cache.install(generation, result)) return cache.read()
        if (Build.VERSION.SDK_INT == Build.VERSION_CODES.Q) {
            val vpns = result.all.filter { it.vpnTransport || !it.notVpn }
            val activeVpn = result.active?.takeIf { it.vpnTransport || !it.notVpn }
            // A contradictory active-network view is not reliable ownership evidence.
            if (vpns.isNotEmpty() && vpns.all { it.vpnTransport } &&
                (activeVpn == null || vpns.any { it.handle == activeVpn.handle })
            ) {
                ownership.observe(ownershipGeneration, vpns.mapTo(mutableSetOf()) { it.handle })
            }
        }
        return result
    }

    companion object {
        private var instance: ProtectNetworkObserver? = null

        @Synchronized fun get(context: Context): ProtectNetworkObserver? {
            return instance ?: context.applicationContext.getSystemService(ConnectivityManager::class.java)
                ?.let { ProtectNetworkObserver(it).also { observer -> instance = observer } }
        }
    }
}

/**
 * JNI bridge to the embedded Zero Core mobile runtime (`libznet_mobile_runtime.so`).
 * All native methods remain host-only and are never exposed directly to WebView JavaScript.
 */
@Keep
object NativeVpnRuntime {
    private val loadAttempted = AtomicBoolean(false)
    private val loadSucceeded = AtomicBoolean(false)
    private val loadError = AtomicReference<String?>(null)

    @JvmStatic external fun nativeCoreVersion(): String
    @JvmStatic external fun nativeStart(
        vpnService: VpnService?,
        tunPfd: ParcelFileDescriptor?,
        profileId: String,
        configJson: String,
        tunMtu: Int,
        tunIpv4: String,
        tunIpv6: String?,
        dnsHijack: Int,
        defaultNetwork: DefaultNetworkProtector,
    ): String
    @JvmStatic external fun nativeAttachTun(
        vpnService: VpnService,
        tunPfd: ParcelFileDescriptor,
        tunMtu: Int,
        tunIpv4: String,
        tunIpv6: String?,
        dnsHijack: Int,
    ): String
    @JvmStatic external fun nativeDetachTun(): String
    @JvmStatic external fun nativeStop(): String
    @JvmStatic external fun nativeStopExpected(coreInstanceId: String, configRevision: String): String
    @JvmStatic external fun nativeNotifyNetworkChanged(): Long
    @JvmStatic external fun nativeSnapshot(): String
    @JvmStatic external fun nativeQuery(requestJson: String): String
    @JvmStatic external fun nativeCommand(requestJson: String): String
    @JvmStatic external fun nativeProbeStart(profileId: String, configJson: String, defaultNetwork: DefaultNetworkProtector): String
    @JvmStatic external fun nativeProbeCommand(method: String, paramsJson: String): String
    @JvmStatic external fun nativeProbeStop(): String
    @JvmStatic external fun nativeFetchStart(
        profileId: String,
        configJson: String,
        defaultNetwork: Any?,
        ttlSeconds: Int,
    ): String
    @JvmStatic external fun nativeFetchStop(instance: String): String

    const val LOAD_ERROR_UNSATISFIED_LINK = "runtime_library_load_failed"
    const val LOAD_ERROR_SECURITY_DENIED = "runtime_library_security_denied"

    fun ensureLoaded(): Boolean {
        if (loadSucceeded.get()) return true
        synchronized(this) {
            if (loadSucceeded.get()) return true
            if (loadAttempted.get()) return false
            loadAttempted.set(true)
            return try {
                System.loadLibrary("znet_mobile_runtime")
                loadSucceeded.set(true)
                loadError.set(null)
                true
            } catch (_: UnsatisfiedLinkError) {
                loadError.set(LOAD_ERROR_UNSATISFIED_LINK)
                false
            } catch (_: SecurityException) {
                loadError.set(LOAD_ERROR_SECURITY_DENIED)
                false
            }
        }
    }

    fun isAvailable(): Boolean = ensureLoaded()

    fun isLoaded(): Boolean = loadSucceeded.get()

    fun hasLoadAttempted(): Boolean = loadAttempted.get()

    /**
     * Fast non-loading library presence probe for cold-start snapshots so checking
     * whether `libznet_mobile_runtime.so` is bundled never triggers an eager 40+ MiB
     * `System.loadLibrary` / Tokio initialization while the VPN is stopped.
     */
    fun isLibraryPresent(context: Context): Boolean {
        if (loadSucceeded.get()) return true
        if (loadAttempted.get()) return false
        val foundInLoader = runCatching {
            val loader = context.classLoader
            if (loader is dalvik.system.BaseDexClassLoader) {
                loader.findLibrary("znet_mobile_runtime") != null
            } else {
                false
            }
        }.getOrDefault(false)
        if (foundInLoader) return true
        val nativeDir = context.applicationInfo?.nativeLibraryDir
        if (!nativeDir.isNullOrBlank()) {
            if (java.io.File(nativeDir, "libznet_mobile_runtime.so").exists()) {
                return true
            }
        }
        return ensureLoaded()
    }

    fun loadFailureReason(): String? = loadError.get()

    fun safeCoreVersion(): String? {
        if (!ensureLoaded()) return null
        return try {
            nativeCoreVersion().trim().takeIf { it.isNotEmpty() }
        } catch (_: Throwable) {
            null
        }
    }

    fun safeSnapshot(): String? {
        if (!ensureLoaded()) return null
        return try {
            nativeSnapshot()
        } catch (_: Throwable) {
            null
        }
    }

    fun safeStop(): String {
        if (!ensureLoaded()) {
            return """{"ok":true,"stopped":true,"wasRunning":false}"""
        }
        return try {
            nativeStop()
        } catch (error: Throwable) {
            """{"ok":false,"stopped":false,"wasRunning":false,"error":"native-stop-failed"}"""
        }
    }

    fun safeStopExpected(instance: String, revision: String): String {
        if (!isLoaded()) return """{"ok":false,"stopped":false,"wasRunning":false,"error":"snapshot-unavailable"}"""
        return try {
            nativeStopExpected(instance, revision)
        } catch (_: Throwable) {
            """{"ok":false,"stopped":false,"wasRunning":false,"error":"native-stop-unconfirmed"}"""
        }
    }

    fun safeDetachTun(): String {
        if (!ensureLoaded()) {
            return """{"ok":true,"stopped":true,"wasRunning":false}"""
        }
        return try {
            nativeDetachTun()
        } catch (_: Throwable) {
            """{"ok":false,"stopped":false,"wasRunning":false,"error":"native-detach-tun-failed"}"""
        }
    }

    const val NOTIFY_NETWORK_CHANGED_ERROR = -1L

    fun safeNotifyNetworkChanged(): Long {
        if (!ensureLoaded()) return 0L
        return try {
            val generation = nativeNotifyNetworkChanged()
            if (generation < 0L) NOTIFY_NETWORK_CHANGED_ERROR else generation
        } catch (_: Throwable) {
            NOTIFY_NETWORK_CHANGED_ERROR
        }
    }

    fun safeQuery(requestJson: String): String {
        if (!ensureLoaded()) {
            return """{"ok":false,"error":{"code":"unavailable","message":"mobile runtime library is unavailable"}}"""
        }
        return try {
            nativeQuery(requestJson)
        } catch (_: Throwable) {
            """{"ok":false,"error":{"code":"internal","message":"native query call failed"}}"""
        }
    }

    fun safeCommand(requestJson: String): String {
        if (!ensureLoaded()) {
            return """{"ok":false,"error":{"code":"unavailable","message":"mobile runtime library is unavailable"}}"""
        }
        return try {
            nativeCommand(requestJson)
        } catch (_: Throwable) {
            """{"ok":false,"error":{"code":"internal","message":"native command call failed"}}"""
        }
    }

    fun safeProbeStart(context: Context, profileId: String, configJson: String): String {
        if (!ensureLoaded()) {
            return """{"ok":false,"reason":"bundled-kernel-unavailable","error":"mobile runtime library is unavailable"}"""
        }
        return try {
            nativeProbeStart(profileId, configJson, DefaultNetworkProtector(context))
        } catch (_: Throwable) {
            """{"ok":false,"error":"native-probe-start-failed"}"""
        }
    }

    fun safeProbeCommand(method: String, paramsJson: String): String {
        if (!ensureLoaded()) {
            return """{"ok":false,"error":{"code":"unavailable","message":"mobile runtime library is unavailable"}}"""
        }
        return try {
            nativeProbeCommand(method, paramsJson)
        } catch (_: Throwable) {
            """{"ok":false,"error":{"code":"internal","message":"native probe command call failed"}}"""
        }
    }

    fun safeProbeStop(): String {
        if (!ensureLoaded()) {
            return """{"ok":true,"stopped":true,"wasRunning":false}"""
        }
        return try {
            nativeProbeStop()
        } catch (_: Throwable) {
            """{"ok":false,"stopped":false,"wasRunning":false,"error":"native-probe-stop-failed"}"""
        }
    }

    fun safeFetchStart(
        context: Context,
        profileId: String,
        configJson: String,
        ttlSeconds: Int,
    ): String {
        if (!ensureLoaded()) {
            return """{"ok":false,"instance":null,"httpProxyUrl":null,"port":null,"error":"bundled-kernel-unavailable"}"""
        }
        return try {
            nativeFetchStart(profileId, configJson, DefaultNetworkProtector(context), ttlSeconds)
        } catch (_: UnsatisfiedLinkError) {
            """{"ok":false,"instance":null,"httpProxyUrl":null,"port":null,"error":"native-fetch-unsupported"}"""
        } catch (_: Throwable) {
            """{"ok":false,"instance":null,"httpProxyUrl":null,"port":null,"error":"native-fetch-start-failed"}"""
        }
    }

    fun safeFetchStop(instance: String): String {
        if (!ensureLoaded()) {
            return """{"ok":true,"stopped":true,"wasRunning":false,"instance":null,"error":null}"""
        }
        return try {
            nativeFetchStop(instance)
        } catch (_: UnsatisfiedLinkError) {
            """{"ok":true,"stopped":true,"wasRunning":false,"instance":null,"error":null}"""
        } catch (_: Throwable) {
            """{"ok":false,"stopped":false,"wasRunning":false,"instance":null,"error":"native-fetch-stop-failed"}"""
        }
    }
}
