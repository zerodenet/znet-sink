package org.zerodenet.znetsink.nativeio

import java.net.Inet6Address
import java.net.InetAddress
import java.net.InetSocketAddress

internal object TunPackageOwner {
    class Identity(val name: String, val uid: Int?, val sharedId: String?, val uidName: String?)

    private fun endpoint(bytes: ByteArray, port: Int, scope: Int): InetSocketAddress? {
        if (port !in 1..65535 || scope < 0) return null
        val address = when {
            bytes.size == 4 && scope == 0 -> InetAddress.getByAddress(bytes)
            bytes.size == 16 -> Inet6Address.getByAddress(null, bytes, scope)
            else -> return null
        }
        return InetSocketAddress(address, port)
    }

    fun lookup(
        protocol: Int,
        local: ByteArray, localPort: Int, localScope: Int,
        remote: ByteArray, remotePort: Int, remoteScope: Int,
        active: () -> Boolean,
        owner: (InetSocketAddress, InetSocketAddress) -> Int?,
        packages: (Int) -> Array<out String>?,
        identity: (Int, String) -> Identity,
    ): String? {
        if (protocol != 6 && protocol != 17 || local.size != remote.size) return null
        return try {
            val src = endpoint(local, localPort, localScope) ?: return null
            val dst = endpoint(remote, remotePort, remoteScope) ?: return null
            if (!active()) return null
            val uid = owner(src, dst)?.takeIf { it >= 0 } ?: return null
            val name = packages(uid)?.singleOrNull()?.takeIf { it.isNotBlank() } ?: return null
            val info = identity(uid, name)
            if (info.uid != uid || info.name != name || info.sharedId != null || info.uidName != name) return null
            if (!active()) return null
            name.takeIf { owner(src, dst) == uid && active() }
        } catch (_: Exception) {
            null
        }
    }
}
