package org.zerodenet.znetsink.nativeio

import java.net.Inet6Address
import org.junit.Assert.*
import org.junit.Test

class TunPackageOwnerTest {
    private val uid = 10234
    private val name = "test.owner"

    private fun lookup(
        protocol: Int = 6,
        size: Int = 4,
        packages: Array<String>? = arrayOf(name),
        identity: TunPackageOwner.Identity = TunPackageOwner.Identity(name, uid, null, name),
        active: () -> Boolean = { true },
        owner: () -> Int? = { uid },
    ): String? {
        val local = ByteArray(size) { 1 }
        val remote = ByteArray(size) { 2 }
        val scope = if (size == 16) 7 else 0
        return TunPackageOwner.lookup(
            protocol, local, 12345, scope, remote, 443, 0, active,
            { src, dst ->
                assertArrayEquals(local, src.address.address)
                assertArrayEquals(remote, dst.address.address)
                assertEquals(12345, src.port)
                assertEquals(443, dst.port)
                if (size == 16) assertEquals(scope, (src.address as Inet6Address).scopeId)
                owner()
            }, { packages }, { _, _ -> identity },
        )
    }

    @Test fun originalTuplesOnly() {
        for (protocol in listOf(6, 17)) for (size in listOf(4, 16)) {
            assertEquals(name, lookup(protocol, size))
        }
        assertNull(lookup(protocol = 1) { throw AssertionError() })
        assertNull(lookup(size = 5) { throw AssertionError() })
    }

    @Test fun visibleSingletonAloneIsNotProof() {
        assertNull(lookup(packages = null))
        assertNull(lookup(packages = arrayOf(name, "test.other")))
        assertNull(lookup(identity = TunPackageOwner.Identity(name, uid, "shared", name)))
        assertNull(lookup(identity = TunPackageOwner.Identity(name, uid, null, null)))
        assertNull(lookup(identity = TunPackageOwner.Identity(name, uid + 1, null, name)))
        assertNull(lookup(identity = TunPackageOwner.Identity(name, uid, null, "other")))
    }

    @Test fun unavailableOrChangedOwnerIsUnknown() {
        assertNull(lookup(active = { false }) { throw AssertionError() })
        assertNull(lookup { throw SecurityException() })
        assertNull(lookup { null })
        assertNull(lookup { -1 })
        var id = uid
        assertNull(lookup { id++ })
        var active = true
        assertNull(lookup(active = { active }) { active = false; uid })
    }
}
