package org.zerodenet.znetsink.nativeio

import org.junit.Assert.*
import org.junit.Test

class KernelPolicyTest {
    @Test fun completeSignerSetRequired() {
        val a = "a".repeat(64)
        val b = "b".repeat(64)
        assertTrue(KernelPolicy.trusted(setOf(a, b), setOf(b, a)))
        assertFalse(KernelPolicy.trusted(setOf(a, b), setOf(a)))
        assertFalse(KernelPolicy.trusted(setOf(a), setOf(b)))
        assertFalse(KernelPolicy.trusted(emptySet(), emptySet()))
        assertFalse(KernelPolicy.trusted(setOf(""), setOf("")))
    }

    @Test fun packageContractAndAbiAreBound() {
        fun accepts(pkg: String, contract: Int, abi: String?) =
            KernelPolicy.compatible("trusted", pkg, contract, abi, listOf("arm64-v8a"))
        assertTrue(accepts("trusted", 1, "arm64-v8a"))
        assertFalse(accepts("trusted.debug", 1, "arm64-v8a"))
        assertFalse(accepts("trusted", 2, "arm64-v8a"))
        assertFalse(accepts("trusted", 1, "x86"))
        assertFalse(accepts("trusted", 1, null))
    }

    @Test fun failedOrUnconfirmedStopNeverSwitches() {
        val stop = NativeVpnPolicy.StopReceipt(true, true, true, null, null, null)
        assertTrue(KernelPolicy.canSwitch(stop))
        assertFalse(KernelPolicy.canSwitch(stop.copy(stopped = false)))
        assertFalse(KernelPolicy.canSwitch(stop.copy(ok = false)))
        assertFalse(KernelPolicy.canSwitch(stop.copy(error = "timeout")))
    }
}
