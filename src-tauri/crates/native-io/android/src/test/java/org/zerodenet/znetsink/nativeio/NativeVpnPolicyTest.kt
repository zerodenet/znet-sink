package org.zerodenet.znetsink.nativeio

import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NativeVpnPolicyTest {
    @Test
    fun onlyExplicitWireModesAreAccepted() {
        for (mode in listOf("all", "blacklist", "whitelist")) {
            assertEquals(mode, NativeVpnPolicy.parseBypassMode(mode))
        }
        for (mode in listOf(null, "", "direct", "proxy", " ALL ", "Whitelist")) {
            assertNull(NativeVpnPolicy.parseBypassMode(mode))
        }
    }

    private val sampleConfig = """{"route":{"final":{"type":"direct"}}}"""

    @Test
    fun probeWorkerBoundsAdmissionAndDoesNotBlockControl() {
        val destroyed = AtomicBoolean(false)
        val workers = NativeVpnPolicy.VpnCommandWorkers(destroyed)
        val release = CountDownLatch(1)
        val probesStarted = CountDownLatch(24)
        val commandsStarted = CountDownLatch(8)
        val finished = CountDownLatch(32)
        val refused = AtomicInteger()
        val unexpected = AtomicInteger()
        val probe = "diagnostics.probe_outbound"
        val nonProbes = listOf(
            "diagnostics.probe_outbound_extra", "x$probe", " $probe", "$probe ",
            "diagnostics.PROBE_OUTBOUND", "runtime.reload", "", null,
        )
        try {
            repeat(24) {
                workers.submit(probe, { unexpected.incrementAndGet() }) {
                    probesStarted.countDown()
                    release.await()
                    finished.countDown()
                }
            }
            assertTrue(probesStarted.await(5, TimeUnit.SECONDS))
            repeat(24) {
                workers.submit(probe, { refused.incrementAndGet() }) { unexpected.incrementAndGet() }
            }
            assertEquals(0, refused.get())
            workers.submit(probe, { refused.incrementAndGet() }) { unexpected.incrementAndGet() }
            assertEquals(1, refused.get())

            for (method in nonProbes) {
                workers.submit(method, { unexpected.incrementAndGet() }) {
                    commandsStarted.countDown()
                    release.await()
                    finished.countDown()
                }
            }
            assertTrue(commandsStarted.await(5, TimeUnit.SECONDS))
            workers.submit(null, { refused.incrementAndGet() }) { unexpected.incrementAndGet() }
            for (control in listOf("query", "stop")) {
                assertEquals(control, workers.control.submit<String> { control }.get(5, TimeUnit.SECONDS))
            }
            assertEquals(1, refused.get())

            destroyed.set(true)
            workers.shutdown()
            assertEquals(26, refused.get()) // overflow + 24 queued probes + 1 queued command
            for (method in listOf(probe, null)) {
                workers.submit(method, { refused.incrementAndGet() }) { unexpected.incrementAndGet() }
            }
            assertEquals(28, refused.get())
            assertEquals(32L, finished.count) // In-flight calls still own their replies.
        } finally {
            destroyed.set(true)
            workers.shutdown()
            release.countDown()
        }
        assertTrue(finished.await(5, TimeUnit.SECONDS))
        assertEquals(0, unexpected.get())
    }

    @Test
    fun builderPlanClampsMtuDerivesDnsAndPreservesOwnPackageInTunnel() {
        val spec = NativeVpnPolicy.VpnStartSpec(
            profileId = "profile-1",
            configJson = sampleConfig,
            tunMtu = 100,
            tunIpv4 = "172.19.0.1/30",
            tunIpv6 = "fdfe:dcba:9876::1/126",
            bypassMode = "blacklist",
            bypassPackages = listOf("com.example.bank", "invalid pkg", "com.example.bank"),
        )
        val plan = NativeVpnPolicy.buildBuilderPlan(spec).getOrThrow()
        assertEquals(NativeVpnPolicy.MIN_TUN_MTU, plan.mtu)
        assertEquals("172.19.0.1", plan.ipv4.address)
        assertEquals(30, plan.ipv4.prefixLength)
        assertEquals("fdfe:dcba:9876::1", plan.ipv6?.address)
        assertEquals(126, plan.ipv6?.prefixLength)
        assertEquals(listOf("172.19.0.2", NativeVpnPolicy.DEFAULT_TUN_IPV6_DNS), plan.dnsServers)
        assertEquals(emptyList<String>(), plan.allowedPackages)
        assertEquals(listOf("com.example.bank"), plan.disallowedPackages)
        assertFalse(plan.disallowedPackages.contains("org.zerodenet.znetsink"))
        assertFalse(plan.disallowedPackages.contains("org.zerodenet.znetsink.debug"))
    }

    @Test
    fun builderPlanSupportsWhitelistModeAndClampsHighMtu() {
        val spec = NativeVpnPolicy.VpnStartSpec(
            profileId = "profile-wl",
            configJson = sampleConfig,
            tunMtu = 65535,
            tunIpv4 = "172.19.0.1/30",
            tunIpv6 = null,
            bypassMode = "whitelist",
            bypassPackages = listOf("org.mozilla.firefox", "com.android.chrome"),
        )
        val plan = NativeVpnPolicy.buildBuilderPlan(spec).getOrThrow()
        assertEquals(NativeVpnPolicy.MAX_TUN_MTU, plan.mtu)
        assertNull(plan.ipv6)
        assertEquals(listOf("172.19.0.2"), plan.dnsServers)
        assertEquals(listOf("org.mozilla.firefox", "com.android.chrome"), plan.allowedPackages)
        assertEquals(emptyList<String>(), plan.disallowedPackages)
    }

    @Test
    fun builderPlanRejectsInvalidProfileConfigAndAddresses() {
        assertTrue(
            NativeVpnPolicy.buildBuilderPlan(
                NativeVpnPolicy.VpnStartSpec(profileId = "   ", configJson = sampleConfig),
            ).isFailure,
        )
        assertTrue(
            NativeVpnPolicy.buildBuilderPlan(
                NativeVpnPolicy.VpnStartSpec(profileId = "p1", configJson = ""),
            ).isFailure,
        )
        assertTrue(
            NativeVpnPolicy.buildBuilderPlan(
                NativeVpnPolicy.VpnStartSpec(
                    profileId = "p1",
                    configJson = sampleConfig,
                    tunIpv4 = "172.19.0.1",
                ),
            ).isFailure,
        )
        assertTrue(
            NativeVpnPolicy.buildBuilderPlan(
                NativeVpnPolicy.VpnStartSpec(
                    profileId = "p1",
                    configJson = sampleConfig,
                    tunIpv4 = "fdfe::1/126",
                ),
            ).isFailure,
        )
        assertTrue(
            NativeVpnPolicy.buildBuilderPlan(
                NativeVpnPolicy.VpnStartSpec(
                    profileId = "p1",
                    configJson = sampleConfig,
                    tunIpv6 = "10.0.0.1/24",
                ),
            ).isFailure,
        )
    }

    @Test
    fun receiptParsersExtractStructuredFieldsAndRejectMalformedJson() {
        val startJson = """{"ok":true,"coreInstanceId":"inst-1","configRevision":"42","profileId":"p1","coreVersion":"0.0.3-dev.202612070823","managedHttpProxyPort":7890,"externalTunAttached":true,"protectedEgress":true,"dnsHijack":true,"dnsConfirmed":true,"networkGeneration":3}"""
        val start = NativeVpnPolicy.parseStartReceipt(startJson).getOrThrow()
        assertTrue(start.ok)
        assertEquals("inst-1", start.coreInstanceId)
        assertEquals("42", start.configRevision)
        assertEquals("p1", start.profileId)
        assertEquals("0.0.3-dev.202612070823", start.coreVersion)
        assertEquals(7890, start.managedHttpProxyPort)
        assertTrue(start.externalTunAttached)
        assertTrue(start.protectedEgress)
        assertTrue(start.dnsHijack)
        assertTrue(start.dnsConfirmed)
        assertEquals(3L, start.networkGeneration)

        val stopJson = """{"ok":true,"stopped":true,"wasRunning":true,"coreInstanceId":"inst-1","configRevision":"42"}"""
        val stop = NativeVpnPolicy.parseStopReceipt(stopJson).getOrThrow()
        assertTrue(stop.ok)
        assertTrue(stop.stopped)
        assertTrue(stop.wasRunning)

        val snapJson = """{"phase":"spawned","proxyRunning":true,"externalTunAttached":true,"protectedEgress":true,"dnsHijack":false,"dnsConfirmed":false,"coreInstanceId":"inst-1","profileId":"p1","configRevision":"42","coreVersion":"0.0.3-dev.202612070823","managedHttpProxyPort":7890,"networkGeneration":5}"""
        val snap = NativeVpnPolicy.parseSnapshotReceipt(snapJson).getOrThrow()
        assertEquals("spawned", snap.phase)
        assertTrue(snap.proxyRunning)
        assertFalse(snap.dnsHijack)
        assertFalse(snap.dnsConfirmed)
        assertEquals(7890, snap.managedHttpProxyPort)
        assertEquals(5L, snap.networkGeneration)

        assertTrue(NativeVpnPolicy.parseStartReceipt("not-json").isFailure)
        assertTrue(NativeVpnPolicy.parseStartReceipt("""{"coreInstanceId":"missing-ok"}""").isFailure)
    }

    @Test
    fun encodeDnsHijackFlagPreservesExplicitTriState() {
        assertEquals(1, NativeVpnPolicy.encodeDnsHijackFlag(true))
        assertEquals(0, NativeVpnPolicy.encodeDnsHijackFlag(false))
        assertEquals(-1, NativeVpnPolicy.encodeDnsHijackFlag(null))
    }

    @Test
    fun lifecycleGateInvalidatesInFlightStartsOnStopTimeoutDestroyAndRevoke() {
        val gate = NativeVpnPolicy.VpnLifecycleGate()

        val start1 = gate.beginStart()
        assertTrue(gate.isStartCurrent(start1))
        assertFalse(gate.wasRevokedSince(start1))

        // Stop supersedes in-flight start1.
        val stopEpoch = gate.invalidateForStop()
        assertFalse(gate.isStartCurrent(start1))
        assertTrue(gate.isEpochCurrent(stopEpoch))
        assertFalse(gate.wasRevokedSince(start1))

        // Timeout invalidates start2 so late completion cannot publish tunnelEstablished.
        val start2 = gate.beginStart()
        assertTrue(gate.isStartCurrent(start2))
        val timeoutEpoch = gate.invalidateForTimeout()
        assertFalse(gate.isStartCurrent(start2))
        assertTrue(gate.isEpochCurrent(timeoutEpoch))

        // Revocation during start3 permanently fences start3 while allowing a later
        // re-authorized start4 with a strictly newer epoch.
        val start3 = gate.beginStart()
        assertTrue(gate.isStartCurrent(start3))
        val revokeEpoch = gate.recordRevoke()
        assertFalse(gate.isStartCurrent(start3))
        assertTrue(gate.wasRevokedSince(start3))
        assertTrue(gate.isEpochCurrent(revokeEpoch))

        val start4 = gate.beginStart()
        assertTrue(gate.isStartCurrent(start4))
        assertFalse(gate.wasRevokedSince(start4))

        val destroyEpoch = gate.invalidateForDestroy()
        assertFalse(gate.isStartCurrent(start4))
        assertTrue(gate.isEpochCurrent(destroyEpoch))
    }

    @Test
    fun builderPlanWithDnsHijackFalseAvoidsVirtualPeerFakeDnsAndUsesReachableUpstreams() {
        val withExplicitUpstreams = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-no-hijack",
                configJson = sampleConfig,
                tunIpv4 = "10.66.0.1/24",
                tunIpv6 = "fdfe:dcba:9876::1/126",
                dnsHijack = false,
                dnsServers = listOf(
                    "10.66.0.2", // derived virtual peer must be stripped
                    "172.19.0.2", // known default virtual peer must ALSO be stripped even when tunIpv4 is 10.66.0.1/24
                    "fdfe:dcba:9876::2", // compressed IPv6 virtual peer must be stripped
                    "fdfe:dcba:9876:0:0:0:0:2", // expanded IPv6 virtual peer must be stripped
                    "127.0.0.1", // loopback must be stripped
                    "::1", // IPv6 loopback must be stripped
                    "0.0.0.0", // unspecified must be stripped
                    "169.254.1.1", // link-local must be stripped
                    "224.0.0.1", // multicast must be stripped
                    "8.8.8.8",
                    "2001:4860:4860::8888",
                    "dns.google", // hostname must be stripped
                ),
            ),
        ).getOrThrow()
        assertFalse(withExplicitUpstreams.dnsServers.contains("10.66.0.2"))
        assertFalse(withExplicitUpstreams.dnsServers.contains("172.19.0.2"))
        assertFalse(withExplicitUpstreams.dnsServers.contains(NativeVpnPolicy.DEFAULT_TUN_IPV6_DNS))
        assertFalse(withExplicitUpstreams.dnsServers.contains("fdfe:dcba:9876:0:0:0:0:2"))
        assertFalse(withExplicitUpstreams.dnsServers.contains("127.0.0.1"))
        assertFalse(withExplicitUpstreams.dnsServers.contains("::1"))
        assertFalse(withExplicitUpstreams.dnsServers.contains("0.0.0.0"))
        assertFalse(withExplicitUpstreams.dnsServers.contains("169.254.1.1"))
        assertFalse(withExplicitUpstreams.dnsServers.contains("224.0.0.1"))
        assertTrue(withExplicitUpstreams.dnsServers.contains("8.8.8.8"))
        assertTrue(withExplicitUpstreams.dnsServers.any { it.contains(':') })

        // When config only has DoH/DoT domains (no IP literals), fallback to reachable public IP DNS.
        val withFallback = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-fallback",
                configJson = sampleConfig,
                tunIpv4 = "10.66.0.1/24",
                tunIpv6 = "fdfe:dcba:9876::1/126",
                dnsHijack = false,
                dnsServers = emptyList(),
            ),
        ).getOrThrow()
        assertEquals(
            listOf(NativeVpnPolicy.FALLBACK_UPSTREAM_IPV4_DNS, NativeVpnPolicy.FALLBACK_UPSTREAM_IPV6_DNS),
            withFallback.dnsServers,
        )
        assertFalse(withFallback.dnsServers.contains("10.66.0.2"))
        assertFalse(withFallback.dnsServers.contains(NativeVpnPolicy.DEFAULT_TUN_IPV6_DNS))
    }

    @Test
    fun systemProxyCommitDoesNotClaimTunAndCannotCommitAfterRevocation() {
        val gate = NativeVpnPolicy.VpnLifecycleGate()
        val revoked = gate.beginStart()
        gate.recordRevoke()
        var commits = 0
        assertFalse(gate.tryCommitSystemProxy(revoked) { commits++ })
        assertEquals(0, commits)
        assertFalse(gate.isEstablished())

        val valid = gate.beginStart { _, _ -> error("committed start must be retired") }
        assertTrue(gate.tryCommitSystemProxy(valid) { commits++ })
        assertFalse(gate.tryCommitSystemProxy(valid) { commits++ })
        assertEquals(1, commits)
        assertFalse(gate.isEstablished())
        gate.recordRevoke()
        assertFalse(gate.tryCommitSystemProxy(valid) { commits++ })
    }

    @Test
    fun lifecycleGateTryCommitStartAndOnRevokeAreStrictlyAtomicUnderConcurrency() {
        val gate = NativeVpnPolicy.VpnLifecycleGate()

        // Sequential: revoke prevents commit; new start after revoke can commit.
        val e1 = gate.beginStart()
        gate.recordRevoke()
        assertFalse(gate.tryCommitStart(e1))
        assertFalse(gate.isEstablished())
        assertTrue(gate.isRevoked())

        val e2 = gate.beginStart()
        assertTrue(gate.tryCommitStart(e2))
        assertTrue(gate.isEstablished())
        assertFalse(gate.isRevoked())

        gate.recordRevoke()
        assertFalse(gate.isEstablished())
        assertTrue(gate.isRevoked())

        // Concurrent stress: race tryCommitStart (with atomic ok=true receipt completion)
        // vs recordRevoke (with atomic vpn-revoked cancellation) across 600 rounds.
        // Invariant: onRevoke() can NEVER happen before an ok=true start receipt!
        val executor = java.util.concurrent.Executors.newFixedThreadPool(2)
        try {
            repeat(600) {
                val seq = java.util.concurrent.atomic.AtomicInteger(0)
                val commitSeq = java.util.concurrent.atomic.AtomicInteger(-1)
                val revokeSeq = java.util.concurrent.atomic.AtomicInteger(-1)
                val resultFuture = java.util.concurrent.CompletableFuture<Pair<Boolean, String?>>()

                val epoch = gate.beginStart { reason, _ ->
                    resultFuture.complete(false to reason)
                }
                val latch = java.util.concurrent.CountDownLatch(1)
                val commitFuture = executor.submit<Boolean> {
                    latch.await()
                    gate.tryCommitStart(epoch) {
                        commitSeq.set(seq.incrementAndGet())
                        resultFuture.complete(true to null)
                    }
                }
                val revokeFuture = executor.submit<Long> {
                    latch.await()
                    gate.recordRevoke {
                        revokeSeq.set(seq.incrementAndGet())
                    }
                }
                latch.countDown()
                val committed = commitFuture.get()
                val revokeEpoch = revokeFuture.get()
                val (ok, reason) = resultFuture.get()
                assertTrue(revokeEpoch > epoch)
                if (committed) {
                    assertTrue("committed start must produce ok=true receipt", ok)
                    assertNull(reason)
                    assertTrue(
                        "onRevoke (seq=${revokeSeq.get()}) must NEVER precede ok=true commit (seq=${commitSeq.get()})",
                        commitSeq.get() in 1 until revokeSeq.get(),
                    )
                } else {
                    assertFalse("revoked start must NEVER produce ok=true receipt", ok)
                    assertEquals("vpn-revoked", reason)
                    assertEquals("onCommit callback must never run when revoked first", -1, commitSeq.get())
                }
                // After both finish, recordRevoke ALWAYS leaves established=false and revoked=true
                // regardless of whether tryCommitStart ran before or after recordRevoke.
                assertFalse("established must never remain true after revoke (committed=$committed)", gate.isEstablished())
                assertTrue("revoked must never be overwritten by commit (committed=$committed)", gate.isRevoked())
            }
        } finally {
            executor.shutdownNow()
        }
    }

    @Test
    fun finalizeStartNormalPathExecutesInStrictOrderBeforeEmittingOkTrue() {
        val gate = NativeVpnPolicy.VpnLifecycleGate()
        val steps = mutableListOf<String>()
        val resultFuture = java.util.concurrent.CompletableFuture<Pair<Boolean, String?>>()
        var callbackRegistered = false
        var connectedNotificationActive = false

        val epoch = gate.beginStart { reason, _ ->
            resultFuture.complete(false to reason)
        }
        val status = gate.finalizeStart(
            expectedEpoch = epoch,
            registerCallback = {
                assertFalse("established must still be false during registerCallback", gate.isEstablished())
                assertFalse("result must not be completed during registerCallback", resultFuture.isDone)
                callbackRegistered = true
                steps.add("registerCallback")
                true
            },
            unregisterCallback = {
                callbackRegistered = false
                steps.add("unregisterCallback")
            },
            updateConnectedNotification = {
                assertTrue("callback must be registered before updating notification", callbackRegistered)
                assertFalse("established must still be false during updateConnectedNotification", gate.isEstablished())
                assertFalse("result must not be completed before notification succeeds", resultFuture.isDone)
                connectedNotificationActive = true
                steps.add("updateConnectedNotification")
                true
            },
            onCommit = {
                assertTrue("established must be committed before onCommit completes ok=true", gate.isEstablished())
                steps.add("commitEstablishedAndCompleteOk")
                resultFuture.complete(true to null)
            },
            onRollback = {
                steps.add("rollback:$it")
            },
        )

        assertEquals(NativeVpnPolicy.StartFinalizeStatus.COMMITTED, status)
        assertEquals(
            listOf("registerCallback", "updateConnectedNotification", "commitEstablishedAndCompleteOk"),
            steps,
        )
        assertTrue(gate.isEstablished())
        assertTrue(callbackRegistered)
        assertTrue(connectedNotificationActive)
        assertEquals(true to null, resultFuture.get())
    }

    @Test
    fun finalizeStartNotificationFailureRollsBackCallbackAndRuntimeWithoutEmittingOkTrue() {
        val gate = NativeVpnPolicy.VpnLifecycleGate()
        val steps = mutableListOf<String>()
        val emittedOutcomes = mutableListOf<Boolean>()
        val resultFuture = java.util.concurrent.CompletableFuture<Pair<Boolean, String?>>()
        var callbackActive = false
        var nativeStopped = false

        val epoch = gate.beginStart { reason, _ ->
            emittedOutcomes.add(false)
            resultFuture.complete(false to reason)
        }
        val status = gate.finalizeStart(
            expectedEpoch = epoch,
            registerCallback = {
                callbackActive = true
                steps.add("registerCallback")
                true
            },
            unregisterCallback = {
                if (callbackActive) {
                    callbackActive = false
                    steps.add("unregisterCallback")
                }
            },
            updateConnectedNotification = {
                steps.add("updateConnectedNotification:fail")
                false
            },
            onCommit = {
                emittedOutcomes.add(true)
                steps.add("commit")
                resultFuture.complete(true to null)
            },
            onRollback = { failStatus ->
                assertEquals(NativeVpnPolicy.StartFinalizeStatus.NOTIFICATION_FAILED, failStatus)
                assertFalse("callback must already be unregistered on notification failure", callbackActive)
                nativeStopped = true
                steps.add("stopNativeRuntime")
                emittedOutcomes.add(false)
                resultFuture.complete(false to "foreground-service-start-not-allowed")
            },
        )

        assertEquals(NativeVpnPolicy.StartFinalizeStatus.NOTIFICATION_FAILED, status)
        assertFalse("established must remain false on notification failure", gate.isEstablished())
        assertFalse("callback must not leak after notification failure", callbackActive)
        assertTrue("native runtime must be stopped during rollback", nativeStopped)
        assertEquals(false to "foreground-service-start-not-allowed", resultFuture.get())
        assertFalse("ok=true must NEVER be emitted when notification update fails", emittedOutcomes.contains(true))
        assertEquals(
            listOf("registerCallback", "updateConnectedNotification:fail", "unregisterCallback", "stopNativeRuntime"),
            steps,
        )
    }

    @Test
    fun finalizeStartAndOnRevokeRaceNeverLeavesOrphanedCallbackOrConnectedNotification() {
        val gate = NativeVpnPolicy.VpnLifecycleGate()
        val racePool = java.util.concurrent.Executors.newFixedThreadPool(2)
        val serviceExecutor = java.util.concurrent.Executors.newSingleThreadExecutor()
        try {
            repeat(400) {
                val callbackRegistered = java.util.concurrent.atomic.AtomicBoolean(false)
                val connectedNotificationShown = java.util.concurrent.atomic.AtomicBoolean(false)
                val nativeRunning = java.util.concurrent.atomic.AtomicBoolean(true)
                val callbackEverRegistered = java.util.concurrent.atomic.AtomicBoolean(false)
                val notificationEverShown = java.util.concurrent.atomic.AtomicBoolean(false)
                val resultFuture = java.util.concurrent.CompletableFuture<Pair<Boolean, String?>>()
                val teardownDone = java.util.concurrent.CompletableFuture<Unit>()

                val epoch = gate.beginStart { reason, _ ->
                    resultFuture.complete(false to reason)
                }
                val latch = java.util.concurrent.CountDownLatch(1)

                val finalizeFuture = racePool.submit<NativeVpnPolicy.StartFinalizeStatus> {
                    latch.await()
                    gate.finalizeStart(
                        expectedEpoch = epoch,
                        registerCallback = {
                            callbackRegistered.set(true)
                            callbackEverRegistered.set(true)
                            true
                        },
                        unregisterCallback = {
                            callbackRegistered.set(false)
                        },
                        updateConnectedNotification = {
                            connectedNotificationShown.set(true)
                            notificationEverShown.set(true)
                            true
                        },
                        onCommit = {
                            resultFuture.complete(true to null)
                        },
                        onRollback = {
                            callbackRegistered.set(false)
                            nativeRunning.set(false)
                            resultFuture.complete(false to "vpn-revoked")
                        },
                    )
                }
                val revokeFuture = racePool.submit<Long> {
                    latch.await()
                    // Mirrors ZNetVpnService.onRevoke(): update state under gate lock,
                    // then enqueue teardown onto single-threaded serviceExecutor without blocking.
                    val revokeEpoch = gate.recordRevoke()
                    serviceExecutor.execute {
                        callbackRegistered.set(false)
                        nativeRunning.set(false)
                        if (gate.isEpochCurrent(revokeEpoch)) {
                            connectedNotificationShown.set(false)
                        }
                        teardownDone.complete(Unit)
                    }
                    revokeEpoch
                }
                latch.countDown()
                val status = finalizeFuture.get()
                revokeFuture.get()
                teardownDone.get()

                val (ok, reason) = resultFuture.get()
                if (status == NativeVpnPolicy.StartFinalizeStatus.COMMITTED) {
                    assertTrue("committed start must complete ok=true", ok)
                    assertNull(reason)
                    assertTrue(callbackEverRegistered.get())
                    assertTrue(notificationEverShown.get())
                } else {
                    assertEquals(NativeVpnPolicy.StartFinalizeStatus.STALE_OR_REVOKED, status)
                    assertFalse("revoked start must never complete ok=true", ok)
                    assertEquals("vpn-revoked", reason)
                    assertFalse("revoked-first must never register callback", callbackEverRegistered.get())
                    assertFalse("revoked-first must never post connected notification", notificationEverShown.get())
                }
                // Regardless of winner, after revoke + teardown NO callback, notification, or runtime may remain.
                assertFalse("no leftover network callback after revoke", callbackRegistered.get())
                assertFalse("no leftover connected notification after revoke", connectedNotificationShown.get())
                assertFalse("native runtime must be stopped after revoke", nativeRunning.get())
                assertFalse("established must be false after revoke", gate.isEstablished())
                assertTrue("revoked must remain true", gate.isRevoked())
            }
        } finally {
            racePool.shutdownNow()
            serviceExecutor.shutdownNow()
        }
    }

    @Test
    fun builderPlanRejectsAllNonGloballyRoutableReservedAddressesIncludingClassE240AndFallsBack() {
        val nonGlobalV4Candidates = listOf(
            "240.0.0.1",
            "255.255.255.255",
            "0.0.0.1",
            "10.0.0.1",
            "100.64.0.1",
            "127.0.0.1",
            "169.254.1.1",
            "172.16.0.1",
            "192.0.0.1",
            "192.0.2.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "224.0.0.1",
        )
        val nonGlobalV6Candidates = listOf(
            "fc00::1",
            "fd00::1",
            "fe80::1",
            "ff02::1",
            "::1",
            "::",
            "2001:db8::1",
            "2001:2::1",
            "2001:10::1",
            "2001:20::1",
        )
        for (badV4 in nonGlobalV4Candidates) {
            assertNull("IPv4 $badV4 must be rejected", NativeVpnPolicy.parseReachableDnsIp(badV4, true))
        }
        for (badV6 in nonGlobalV6Candidates) {
            assertNull("IPv6 $badV6 must be rejected", NativeVpnPolicy.parseReachableDnsIp(badV6, true))
        }

        // Single 240.0.0.1 candidate + non-public IPv6 -> falls back cleanly to 1.1.1.1 & 2606:4700:4700::1111
        val onlyReserved = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-reserved-only",
                configJson = sampleConfig,
                tunIpv4 = "172.19.0.1/30",
                tunIpv6 = "fdfe:dcba:9876::1/126",
                dnsHijack = false,
                dnsServers = listOf("240.0.0.1", "192.0.0.1", "100.64.0.1", "fc00::1", "2001:db8::1"),
            ),
        ).getOrThrow()
        assertEquals(
            listOf(NativeVpnPolicy.FALLBACK_UPSTREAM_IPV4_DNS, NativeVpnPolicy.FALLBACK_UPSTREAM_IPV6_DNS),
            onlyReserved.dnsServers,
        )

        // Single 240.0.0.1 only (IPv4-only mode) -> falls back to 1.1.1.1
        val only240 = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-240-only",
                configJson = sampleConfig,
                tunIpv4 = "172.19.0.1/30",
                tunIpv6 = null,
                dnsHijack = false,
                dnsServers = listOf("240.0.0.1"),
            ),
        ).getOrThrow()
        assertEquals(listOf(NativeVpnPolicy.FALLBACK_UPSTREAM_IPV4_DNS), only240.dnsServers)
    }

    @Test
    fun sanitizeSnapshotLastErrorAllowsExactStaticCodesAndRedactsRawLoaderPaths() {
        assertNull(NativeVpnPolicy.sanitizeSnapshotLastError(null))
        assertNull(NativeVpnPolicy.sanitizeSnapshotLastError(""))
        assertNull(NativeVpnPolicy.sanitizeSnapshotLastError("   "))

        // Exact allowlisted static codes pass through unchanged.
        val allowed = listOf(
            "runtime_executor_unavailable",
            "runtime_panicked",
            "runtime_config_invalid",
            "runtime_feature_disabled",
            "runtime_system_dns_disallowed",
            "runtime_protector_failed",
            "runtime_start_failed",
            "runtime_tun_failed",
            "runtime_tun_stop_failed",
            "runtime_stop_failed",
            "runtime_library_load_failed",
            "runtime_library_security_denied",
            "stop_timeout_in_progress",
            "start_timeout_in_progress",
            "previous_runtime_stop_in_progress",
            "native_panic",
            "runtime_error",
        )
        for (code in allowed) {
            assertEquals(code, NativeVpnPolicy.sanitizeSnapshotLastError(code))
        }

        // Dynamic linker paths, stack traces, IPs, and non-whitelisted strings fold to "runtime_error".
        val leakedSamples = listOf(
            """dlopen failed: library "/data/app/~~abc123==/org.zerodenet.znetsink-xyz==/lib/arm64/libznet_mobile_runtime.so" not found""",
            "java.lang.UnsatisfiedLinkError: /data/app/org.zerodenet.znetsink/lib/arm64/libznet_mobile_runtime.so",
            "dial tcp 192.168.1.5:8443: connection refused",
            "runtime_custom_leaked_path:/data/user/0/org.zerodenet.znetsink/files/config.json",
            "native panic in nativeSnapshot",
        )
        for (raw in leakedSamples) {
            assertEquals("runtime_error", NativeVpnPolicy.sanitizeSnapshotLastError(raw))
        }
    }

    @Test
    fun builderPlanSupportsAllModeAndRejectsEmptyWhitelistOrInvalidBypassMode() {
        val allPlan = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-all",
                configJson = sampleConfig,
                bypassMode = "all",
                bypassPackages = listOf("com.example.ignored"),
            ),
        ).getOrThrow()
        assertEquals(emptyList<String>(), allPlan.allowedPackages)
        assertEquals(emptyList<String>(), allPlan.disallowedPackages)

        val emptyWhitelist = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-empty-wl",
                configJson = sampleConfig,
                bypassMode = "whitelist",
                bypassPackages = emptyList(),
            ),
        )
        assertTrue(emptyWhitelist.isFailure)
        assertEquals("empty-whitelist-packages", emptyWhitelist.exceptionOrNull()?.message)

        val onlyInvalidWhitelist = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-invalid-wl",
                configJson = sampleConfig,
                bypassMode = "whitelist",
                bypassPackages = listOf("not a pkg", "123.bad"),
            ),
        )
        assertTrue(onlyInvalidWhitelist.isFailure)
        assertEquals("empty-whitelist-packages", onlyInvalidWhitelist.exceptionOrNull()?.message)

        val invalidMode = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-bad-mode",
                configJson = sampleConfig,
                bypassMode = "direct",
                bypassPackages = listOf("com.example.app"),
            ),
        )
        assertTrue(invalidMode.isFailure)
        assertEquals("invalid-bypass-mode", invalidMode.exceptionOrNull()?.message)
    }

    @Test
    fun installedAppsPolicyExcludesSelfDeduplicatesValidatesAndSortsUserAppsFirst() {
        val normalized = NativeInstalledAppsPolicy.normalizeAndSort(
            entries = listOf(
                InstalledAppEntry("org.zerodenet.znetsink.debug", "ZNet Sink", isSystem = false, iconDataUrl = null),
                InstalledAppEntry("com.android.settings", "Settings", isSystem = true, iconDataUrl = "data:image/webp;base64,AAA"),
                InstalledAppEntry("com.example.zeta", "Zeta", isSystem = false, iconDataUrl = "javascript:alert(1)"),
                InstalledAppEntry("com.example.alpha", "Alpha", isSystem = false, iconDataUrl = "data:image/png;base64,BBB"),
                InstalledAppEntry("com.example.alpha", "Alpha Dup", isSystem = true, iconDataUrl = null),
                InstalledAppEntry("invalid pkg", "Invalid", isSystem = false, iconDataUrl = null),
            ),
            ownPackageName = "org.zerodenet.znetsink.debug",
        )
        assertEquals(
            listOf("com.example.alpha", "com.example.zeta", "com.android.settings"),
            normalized.map { it.packageName },
        )
        assertFalse(normalized[0].isSystem)
        assertEquals("data:image/png;base64,BBB", normalized[0].iconDataUrl)
        assertNull(normalized[1].iconDataUrl)
        assertTrue(normalized[2].isSystem)
    }

    @Test
    fun systemProxySupportRequiresAndroidApi29OrHigher() {
        for (api in 24..28) {
            assertFalse("API $api must not advertise system proxy", NativeVpnPolicy.isSystemProxySupported(api))
        }
        for (api in 29..36) {
            assertTrue("API $api must support Android VpnService.setHttpProxy", NativeVpnPolicy.isSystemProxySupported(api))
        }
    }

    @Test
    fun httpProxyPortValidationEnforcesBoundsAndApiGate() {
        val baseSpec = NativeVpnPolicy.VpnStartSpec(
            profileId = "profile-sysproxy",
            configJson = """{"route":{"final":{"type":"direct"}}}""",
        )

        // Null httpProxyPort is valid on all supported Android API levels (TUN-only / proxy-only).
        assertNull(NativeVpnPolicy.buildBuilderPlan(baseSpec, sdkInt = 24).getOrThrow().httpProxyPort)
        assertNull(NativeVpnPolicy.buildBuilderPlan(baseSpec, sdkInt = 35).getOrThrow().httpProxyPort)

        // Valid port bounds (1..65535) succeed on Android 10+ (API 29+).
        for (port in listOf(1, 7890, 10808, 65535)) {
            val plan = NativeVpnPolicy.buildBuilderPlan(baseSpec.copy(httpProxyPort = port), sdkInt = 29).getOrThrow()
            assertEquals(port, plan.httpProxyPort)
        }

        // Out-of-range ports fail closed regardless of API level.
        for (badPort in listOf(-1, 0, 65536, 99999)) {
            val err = NativeVpnPolicy.buildBuilderPlan(baseSpec.copy(httpProxyPort = badPort), sdkInt = 34)
                .exceptionOrNull()
            assertEquals("invalid-http-proxy-port", err?.message)
        }

        // Valid port on Android < 10 (API 28) fails with system-proxy-unsupported.
        val apiErr = NativeVpnPolicy.buildBuilderPlan(baseSpec.copy(httpProxyPort = 7890), sdkInt = 28)
            .exceptionOrNull()
        assertEquals("system-proxy-unsupported", apiErr?.message)

        assertEquals(
            "invalid-http-proxy-port",
            NativeVpnPolicy.sanitizeVpnStartReason("invalid-http-proxy-port", "fallback"),
        )
        assertEquals(
            "system-proxy-unsupported",
            NativeVpnPolicy.sanitizeVpnStartReason("system-proxy-unsupported", "fallback"),
        )
    }

    @Test
    fun nativeIoVpnWorkerPoolsProvideDedicatedProbeConcurrency() {
        assertTrue(
            "vpnCommandWorker must allow at least 8 concurrent probes",
            NativeVpnPolicy.VPN_COMMAND_WORKER_THREADS >= 8,
        )
        assertTrue(
            "vpnWorker must remain dedicated and multi-threaded so queries/snapshots are never starved",
            NativeVpnPolicy.VPN_QUERY_WORKER_THREADS >= 2,
        )
    }

    @Test
    fun perAppBypassAndSystemProxyCoexistInBuilderPlan() {
        val blacklistPlan = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-coexist-bl",
                configJson = sampleConfig,
                bypassMode = "blacklist",
                bypassPackages = listOf("com.example.bank", "com.example.chat"),
                httpProxyPort = 7890,
            ),
            sdkInt = 34,
        ).getOrThrow()
        assertEquals(7890, blacklistPlan.httpProxyPort)
        assertEquals(emptyList<String>(), blacklistPlan.allowedPackages)
        assertEquals(listOf("com.example.bank", "com.example.chat"), blacklistPlan.disallowedPackages)

        val whitelistPlan = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-coexist-wl",
                configJson = sampleConfig,
                bypassMode = "whitelist",
                bypassPackages = listOf("com.example.browser"),
                httpProxyPort = 10808,
            ),
            sdkInt = 29,
        ).getOrThrow()
        assertEquals(10808, whitelistPlan.httpProxyPort)
        assertEquals(listOf("com.example.browser"), whitelistPlan.allowedPackages)
        assertEquals(emptyList<String>(), whitelistPlan.disallowedPackages)

        val emptyWhitelistWithProxy = NativeVpnPolicy.buildBuilderPlan(
            NativeVpnPolicy.VpnStartSpec(
                profileId = "p-coexist-empty-wl",
                configJson = sampleConfig,
                bypassMode = "whitelist",
                bypassPackages = emptyList(),
                httpProxyPort = 7890,
            ),
            sdkInt = 34,
        )
        assertTrue(emptyWhitelistWithProxy.isFailure)
        assertEquals("empty-whitelist-packages", emptyWhitelistWithProxy.exceptionOrNull()?.message)
    }

    @Test
    fun installedAppsPolicyKeepsNonLaunchableUpdatedSystemAppsAsSystem() {
        val flagSystem = android.content.pm.ApplicationInfo.FLAG_SYSTEM
        val flagUpdatedSystem = android.content.pm.ApplicationInfo.FLAG_UPDATED_SYSTEM_APP

        // User-installed app: always non-system regardless of launch intent
        assertFalse(NativeInstalledAppsPolicy.isSystemApp(0, hasLaunchIntent = true))
        assertFalse(NativeInstalledAppsPolicy.isSystemApp(0, hasLaunchIntent = false))

        // Pure system app (not updated): always system
        assertTrue(NativeInstalledAppsPolicy.isSystemApp(flagSystem, hasLaunchIntent = true))
        assertTrue(NativeInstalledAppsPolicy.isSystemApp(flagSystem, hasLaunchIntent = false))

        // Updated system component WITHOUT launcher intent (e.g. com.android.webview): MUST stay isSystem = true
        assertTrue(
            "Non-launchable updated system component like WebView must remain classified as system",
            NativeInstalledAppsPolicy.isSystemApp(flagSystem or flagUpdatedSystem, hasLaunchIntent = false),
        )

        // Updated system app WITH launcher intent (e.g. Chrome, Gmail, YouTube): user-facing (isSystem = false)
        assertFalse(
            "Launchable updated system app like Chrome/Gmail must remain classified as user app",
            NativeInstalledAppsPolicy.isSystemApp(flagSystem or flagUpdatedSystem, hasLaunchIntent = true),
        )
    }

    @Test
    fun vpnConsentStateMachineStartsOnFirstTapCancelRecoversAndReconcilesDroppedResult() {
        val sm = NativeVpnPolicy.VpnConsentStateMachine()

        // 1. Normal first-tap consent: begin -> pause (dialog shown) -> RESULT_OK -> GRANTED
        assertNull(sm.begin(101L))
        assertTrue(sm.isDialogInFlight())
        assertEquals("vpn-prepare-busy", sm.begin(102L))
        sm.onActivityPaused()
        assertEquals(101L to NativeVpnPolicy.VpnConsentOutcome.GRANTED, sm.onActivityResult(resultOk = true))
        assertFalse(sm.isDialogInFlight())
        assertNull(sm.activeId())
        assertNull(sm.onActivityResumed())

        // 2. Explicit cancel: RESULT_CANCELED -> CANCELLED and clears guard immediately
        assertNull(sm.begin(201L))
        sm.onActivityPaused()
        assertEquals(201L to NativeVpnPolicy.VpnConsentOutcome.CANCELLED, sm.onActivityResult(resultOk = false))
        assertFalse(sm.isDialogInFlight())
        assertEquals("已取消 VPN 授权，再次开启可重新申请", NativeVpnPolicy.VPN_NOT_AUTHORIZED_MESSAGE)

        // 3. Dropped ActivityResult after user tapped OK: onResume triggers reconcile -> alreadyPrepared=true -> GRANTED
        assertNull(sm.begin(301L))
        sm.onActivityPaused()
        assertEquals(301L, sm.onActivityResumed())
        assertEquals(
            NativeVpnPolicy.VpnConsentOutcome.GRANTED,
            sm.reconcileAfterResume(301L, alreadyPrepared = true),
        )
        assertFalse(sm.isDialogInFlight())
        assertNull(sm.activeId())

        // 4. Abandoned dialog (user dismissed without ActivityResult): onResume reconcile -> alreadyPrepared=false -> CANCELLED
        assertNull(sm.begin(401L))
        sm.onActivityPaused()
        assertEquals(401L, sm.onActivityResumed())
        assertEquals(
            NativeVpnPolicy.VpnConsentOutcome.CANCELLED,
            sm.reconcileAfterResume(401L, alreadyPrepared = false),
        )
        assertFalse(sm.isDialogInFlight())
        // Subsequent tap succeeds immediately without getting stuck behind a stale guard
        assertNull(sm.begin(402L))
        assertTrue(sm.abortLaunch(402L))
        assertFalse(sm.isDialogInFlight())

        // 5. Hard timeout ceiling is generous (>= 300s) and keeps dialog guard until resume clears it
        assertTrue(NativeVpnPolicy.VPN_PREPARE_HARD_TIMEOUT_SECONDS >= 300L)
        assertNull(sm.begin(501L))
        assertEquals(NativeVpnPolicy.VpnConsentOutcome.TIMED_OUT, sm.onHardTimeout(501L))
        assertTrue(sm.isDialogInFlight())
        assertEquals("vpn-prepare-dialog-still-active", sm.begin(502L))
        assertNull(sm.onActivityResumed())
        assertFalse(sm.isDialogInFlight())
        assertNull(sm.begin(503L))
    }
}
