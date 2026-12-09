package org.zerodenet.znetsink.nativeio

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.VpnService
import android.os.ParcelFileDescriptor
import androidx.annotation.Keep
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicReference

@Keep
class DefaultNetworkProtector(context: Context) {
    private val connectivity = context.applicationContext.getSystemService(ConnectivityManager::class.java)

    // Bind only this socket, not the process. Never select a network underneath another app's VPN.
    fun protect(fd: Int): Boolean {
        ZNetVpnService.protectHttpProxySocket(fd)?.let { return it }
        val network = connectivity?.activeNetwork ?: return false
        if (connectivity.getNetworkCapabilities(network)
                ?.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_VPN) != true) return false
        // fromFd duplicates the descriptor; closing the duplicate leaves ownership with Rust.
        ParcelFileDescriptor.fromFd(fd).use { network.bindSocket(it.fileDescriptor) }
        return true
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
    @JvmStatic external fun nativeNotifyNetworkChanged(): Long
    @JvmStatic external fun nativeSnapshot(): String
    @JvmStatic external fun nativeQuery(requestJson: String): String
    @JvmStatic external fun nativeCommand(requestJson: String): String
    @JvmStatic external fun nativeProbeStart(profileId: String, configJson: String, defaultNetwork: DefaultNetworkProtector): String
    @JvmStatic external fun nativeProbeCommand(method: String, paramsJson: String): String
    @JvmStatic external fun nativeProbeStop(): String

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
}
