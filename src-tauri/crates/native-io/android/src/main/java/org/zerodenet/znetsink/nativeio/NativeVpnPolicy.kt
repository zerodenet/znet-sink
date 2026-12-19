package org.zerodenet.znetsink.nativeio

import java.net.Inet4Address
import java.net.Inet6Address
import java.net.InetAddress
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.BlockingQueue
import java.util.concurrent.Executors
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.ScheduledExecutorService
import java.util.concurrent.ScheduledFuture
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

/** Pure JVM-testable VPN configuration policy, CIDR validation, and receipt parsing. */
internal object NativeVpnPolicy {
    const val DEFAULT_TUN_MTU = 1500
    const val MIN_TUN_MTU = 1280
    const val MAX_TUN_MTU = 9000
    const val DEFAULT_TUN_IPV4 = "172.19.0.1/30"
    const val DEFAULT_TUN_IPV4_DNS = "172.19.0.2"
    const val DEFAULT_TUN_IPV6 = "fdfe:dcba:9876::1/126"
    const val DEFAULT_TUN_IPV6_DNS = "fdfe:dcba:9876::2"
    const val FALLBACK_UPSTREAM_IPV4_DNS = "1.1.1.1"
    const val FALLBACK_UPSTREAM_IPV6_DNS = "2606:4700:4700::1111"
    const val DEFAULT_SESSION_NAME = "ZNet Sink"
    const val MAX_CONFIG_BYTES = 4 * 1024 * 1024
    const val MAX_CONTROL_JSON_BYTES = 2 * 1024 * 1024
    const val MAX_BYPASS_PACKAGES = 512
    const val MAX_DNS_SERVERS = 8
    const val MIN_SYSTEM_PROXY_API = 29
    const val MIN_HTTP_PROXY_PORT = 1
    const val MAX_HTTP_PROXY_PORT = 65535
    const val VPN_QUERY_WORKER_THREADS = 4
    const val VPN_COMMAND_WORKER_THREADS = 8
    const val VPN_PROBE_WORKER_THREADS = 24
    const val VPN_PROBE_QUEUE_CAPACITY = 24
    const val VPN_PROBE_IDLE_TIMEOUT_SECONDS = 30L
    const val MIN_FETCH_TTL_SECONDS = 10
    const val DEFAULT_FETCH_TTL_SECONDS = 120
    const val MAX_FETCH_TTL_SECONDS = 120
    const val NETWORK_CHANGE_DEBOUNCE_MS = 200L
    const val NETWORK_CHANGE_MAX_DELAY_MS = 500L
    const val NETWORK_SWITCH_TRACE_CAPACITY = 64
    const val VPN_OUTBOUND_PROBE_METHOD = "diagnostics.probe_outbound"
    const val VPN_PREPARE_HARD_TIMEOUT_SECONDS = 300L
    const val VPN_PREPARE_RESUME_RECONCILE_MS = 1000L
    const val VPN_NOT_AUTHORIZED_MESSAGE = "已取消 VPN 授权，再次开启可重新申请"

    class VpnCommandWorkers(private val destroyed: AtomicBoolean) {
        val control = Executors.newFixedThreadPool(VPN_QUERY_WORKER_THREADS) { runnable ->
            Thread(runnable, "znet-native-io-vpn").apply { isDaemon = true }
        }
        private val commands = worker(VPN_COMMAND_WORKER_THREADS, LinkedBlockingQueue(), "znet-native-io-vpn-cmd")
        private val probes = worker(
            VPN_PROBE_WORKER_THREADS,
            ArrayBlockingQueue(VPN_PROBE_QUEUE_CAPACITY),
            "znet-native-io-vpn-probe",
            keepAliveSeconds = VPN_PROBE_IDLE_TIMEOUT_SECONDS,
            allowCoreTimeout = true,
        )

        fun submit(method: String?, reject: () -> Unit, execute: () -> Unit) {
            val pool = if (method == VPN_OUTBOUND_PROBE_METHOD) probes else commands
            if (destroyed.get()) {
                reject()
                return
            }
            try {
                pool.execute(PendingCommand(reject) {
                    if (destroyed.get() || pool.isShutdown) reject() else execute()
                })
            } catch (_: RejectedExecutionException) {
                reject()
            }
        }

        fun shutdown() {
            control.shutdown()
            commands.shutdown()
            probes.shutdown()
            // Reject queued invokes without interrupting a JNI call that already owns its reply.
            for (pool in listOf(commands, probes)) {
                for (pending in pool.queue) {
                    if (pool.remove(pending)) (pending as PendingCommand).reject()
                }
            }
        }

        private class PendingCommand(val reject: () -> Unit, private val execute: () -> Unit) : Runnable {
            override fun run() = execute()
        }

        private fun worker(
            threads: Int,
            queue: BlockingQueue<Runnable>,
            name: String,
            keepAliveSeconds: Long = 0L,
            allowCoreTimeout: Boolean = false,
        ) = ThreadPoolExecutor(
            threads,
            threads,
            keepAliveSeconds,
            TimeUnit.SECONDS,
            queue,
            { runnable -> Thread(runnable, name).apply { isDaemon = true } },
            ThreadPoolExecutor.AbortPolicy(),
        ).apply {
            if (allowCoreTimeout && keepAliveSeconds > 0L) {
                allowCoreThreadTimeOut(true)
            }
        }
    }

    /**
     * Pure JVM-testable physical upstream network fingerprint & debounce coalescer (P2-07).
     *
     * Rules:
     * - Tracks each physical (non-VPN, internet-capable) network by its `networkHandle`.
     * - VPN networks (`notVpn == false`) and non-internet networks are ignored/removed.
     * - Selects one authoritative primary upstream deterministically (validated > unvalidated,
     *   Ethernet > Wi-Fi > Cellular > Other, sticky tie-break on current primary handle) so
     *   standby secondary network callbacks or drops never trigger false notifications.
     * - Same-handle changes to interface, default routes, address families, or DNS servers
     *   change the fingerprint and emit exactly one debounced notification.
     * - Bursts within `debounceMs` (200ms) coalesce into at most one notification; transient
     *   bounces back to the last notified fingerprint emit zero notifications.
     */
    data class PhysicalNetworkFingerprint(
        val handle: Long,
        val interfaceName: String?,
        val defaultRoutes: Set<String>,
        val addressFamilies: Set<String>,
        val dnsServers: Set<String>,
    )

    data class PhysicalNetworkSnapshot(
        val handle: Long,
        val hasInternet: Boolean,
        val notVpn: Boolean,
        val validated: Boolean,
        val transportRank: Int,
        val interfaceName: String? = null,
        val defaultRoutes: Set<String> = emptySet(),
        val addressFamilies: Set<String> = emptySet(),
        val dnsServers: Set<String> = emptySet(),
    ) {
        fun isEligiblePhysical(): Boolean = hasInternet && notVpn

        fun fingerprint(): PhysicalNetworkFingerprint = PhysicalNetworkFingerprint(
            handle = handle,
            interfaceName = interfaceName?.takeIf { it.isNotBlank() },
            defaultRoutes = defaultRoutes,
            addressFamilies = addressFamilies,
            dnsServers = dnsServers,
        )
    }

    /**
     * Live network candidate snapshot evaluated on every `DefaultNetworkProtector.protect(fd)` call.
     */
    data class ProtectNetworkCandidate<T>(
        val network: T,
        val handle: Long,
        val hasInternet: Boolean,
        val notVpn: Boolean,
        val validated: Boolean,
        val transportRank: Int,
        val ownedByApp: Boolean = false,
        val vpnTransport: Boolean = false,
    )

    const val OWN_VPN_REVOKE_GRACE_MS = 2_000L

    /** API 29 has no public owner UID. Learn only a new, unambiguous handle while our VPN is active. */
    class LegacyVpnOwnership {
        private var generation = 0L
        private var beforeEstablish: Set<Long>? = null
        private var handle: Long? = null
        private var revokedAt: Long? = null

        @Synchronized fun established(before: Set<Long>?) {
            generation++
            beforeEstablish = before
            handle = null
            revokedAt = null
        }

        @Synchronized fun generation(): Long = generation

        @Synchronized fun observe(expectedGeneration: Long, vpnHandles: Set<Long>) {
            val before = beforeEstablish ?: return
            if (generation != expectedGeneration || revokedAt != null || vpnHandles.isEmpty()) return
            val only = vpnHandles.singleOrNull()
            if (only == null || (handle != null && handle != only)) {
                // Once ambiguous, do not trade one handle for another in the same session.
                beforeEstablish = null
                handle = null
            } else if (only !in before) {
                handle = only
            }
        }

        @Synchronized fun lost(networkHandle: Long) {
            // Retire even a lookup that started before this callback.
            generation++
            if (handle == networkHandle) {
                beforeEstablish = null
                handle = null
            }
        }

        @Synchronized fun revoked(now: Long) {
            generation++
            beforeEstablish = null
            if (revokedAt == null) revokedAt = now
        }

        @Synchronized fun revokingHandle(now: Long): Long? = revokedAt
            ?.takeIf { now - it in 0 until OWN_VPN_REVOKE_GRACE_MS }
            ?.let { handle }
    }

    const val PROTECT_OK = 0
    const val PROTECT_RETRY_OWN_VPN_REVOKING = 1
    const val PROTECT_FAIL_CLOSED = -1

    enum class ProtectDecision(val errorCode: String?) {
        BIND(null),
        FOREIGN_VPN("protect_foreign_vpn"),
        OWN_VPN_REVOKING("protect_own_vpn_revoke_pending"),
        NO_UPSTREAM("protect_no_upstream"),
    }

    data class ProtectNetworkSnapshot<T>(
        val active: ProtectNetworkCandidate<T>?,
        val all: List<ProtectNetworkCandidate<T>>,
    )

    /**
     * Single non-blocking socket protection attempt per contract-protect-retry.md.
     * Never sleeps. On `OWN_VPN_REVOKING`, refreshes the snapshot at most once
     * immediately; if still revoking, returns `PROTECT_RETRY_OWN_VPN_REVOKING`
     * without binding so Rust can retry asynchronously on Tokio timers.
     */
    fun <T> evaluateProtectStatus(
        fd: Int,
        protectActiveVpn: (Int) -> Boolean?,
        readSnapshot: () -> ProtectNetworkSnapshot<T>?,
        refreshSnapshot: () -> ProtectNetworkSnapshot<T>?,
        decisionOf: (ProtectNetworkSnapshot<T>) -> ProtectDecision,
        bindNetwork: (T) -> Boolean,
        onBindFailed: () -> Unit,
        onReject: (String) -> Unit,
        onSuccess: () -> Unit,
    ): Int {
        if (fd < 0) {
            onReject("protect_invalid_fd")
            return PROTECT_FAIL_CLOSED
        }
        protectActiveVpn(fd)?.let { protected ->
            if (protected) {
                onSuccess()
                return PROTECT_OK
            }
            onReject("protect_active_vpn_rejected")
            return PROTECT_FAIL_CLOSED
        }
        var candidate = readSnapshot() ?: run {
            onReject("protect_snapshot_unavailable")
            return PROTECT_FAIL_CLOSED
        }
        var decision = decisionOf(candidate)
        if (decision == ProtectDecision.OWN_VPN_REVOKING) {
            // Re-evaluate live network state at most once without sleeping.
            candidate = refreshSnapshot() ?: run {
                onReject("protect_snapshot_unavailable")
                return PROTECT_FAIL_CLOSED
            }
            decision = decisionOf(candidate)
            if (decision == ProtectDecision.OWN_VPN_REVOKING) {
                onReject(decision.errorCode ?: "protect_own_vpn_revoke_pending")
                return PROTECT_RETRY_OWN_VPN_REVOKING
            }
        }
        decision.errorCode?.let { code ->
            onReject(code)
            return PROTECT_FAIL_CLOSED
        }
        val network = selectProtectNetworkCandidates(candidate.active, candidate.all, false)
            .firstOrNull() ?: run {
            onReject("protect_no_upstream")
            return PROTECT_FAIL_CLOSED
        }
        return if (bindNetwork(network)) {
            onSuccess()
            PROTECT_OK
        } else {
            onBindFailed()
            onReject("protect_bind_failed")
            PROTECT_FAIL_CLOSED
        }
    }

    fun <T> protectDecision(
        active: ProtectNetworkCandidate<T>?,
        all: Collection<ProtectNetworkCandidate<T>>,
        sinceOwnRevokeMs: Long?,
        legacyRevokingHandle: Long? = null,
    ): ProtectDecision {
        val vpns = (all.asSequence() + listOfNotNull(active).asSequence())
            .filter { !it.notVpn || it.vpnTransport }.toList()
        if (vpns.any { !it.ownedByApp && !(it.vpnTransport && it.handle == legacyRevokingHandle) } ||
            vpns.map { it.handle }.distinct().size > 1
        ) return ProtectDecision.FOREIGN_VPN
        if (vpns.isNotEmpty()) {
            return if (vpns.first().handle == legacyRevokingHandle ||
                (sinceOwnRevokeMs != null && sinceOwnRevokeMs in 0 until OWN_VPN_REVOKE_GRACE_MS)
            ) {
                ProtectDecision.OWN_VPN_REVOKING
            } else ProtectDecision.NO_UPSTREAM
        }
        return if (all.any { it.hasInternet } || active?.hasInternet == true) ProtectDecision.BIND
        else ProtectDecision.NO_UPSTREAM
    }

    /** A callback invalidation during a live lookup must not publish a stale cache entry. */
    class ProtectSnapshotCache<T> {
        private var epoch = 0L
        private var cached: T? = null

        @Synchronized fun invalidate() { epoch++; cached = null }
        @Synchronized fun generation(): Long = epoch
        @Synchronized fun read(): T? = cached
        @Synchronized fun install(expected: Long, value: T): Boolean {
            if (expected != epoch) return false
            cached = value
            return true
        }
    }

    /**
     * Selects ordered live non-VPN upstream candidates for `DefaultNetworkProtector.protect(fd)`.
     *
     * Security invariant:
     * - Never bypasses another app's VPN. If `activeNetwork` is a VPN (`notVpn == false`) or any
     *   VPN network is active while ZNet's own VpnService is not running, returns an empty list
     *   (fail closed).
     *
     * Reliability invariant (P0-3):
     * - Always resolves from fresh ConnectivityManager snapshots (never relies on stale cached
     *   Network handles across idle/Doze periods).
     * - Prefers `activeNetwork` when it is a live non-VPN internet network, then falls back to
     *   other live non-VPN `NET_CAPABILITY_INTERNET` networks from `allNetworks` ordered by
     *   `validated DESC`, `transportRank DESC` (Ethernet > Wi-Fi > Cellular > Other).
     */
    fun <T> selectProtectNetworkCandidates(
        activeNetwork: ProtectNetworkCandidate<T>?,
        allNetworks: Collection<ProtectNetworkCandidate<T>>,
        ownVpnActive: Boolean,
    ): List<T> {
        if (!ownVpnActive) {
            if (activeNetwork != null && !activeNetwork.notVpn) {
                return emptyList()
            }
            if (allNetworks.any { !it.notVpn }) {
                return emptyList()
            }
        }

        val ordered = ArrayList<T>(allNetworks.size + 1)
        val seenHandles = HashSet<Long>(allNetworks.size + 1)

        if (activeNetwork != null && activeNetwork.hasInternet && activeNetwork.notVpn) {
            ordered.add(activeNetwork.network)
            seenHandles.add(activeNetwork.handle)
        }

        val fallbacks = allNetworks
            .filter { it.hasInternet && it.notVpn && seenHandles.add(it.handle) }
            .sortedWith(
                compareByDescending<ProtectNetworkCandidate<T>> { it.validated }
                    .thenByDescending { it.transportRank },
            )
        for (candidate in fallbacks) {
            ordered.add(candidate.network)
        }
        return ordered
    }

    interface DebounceHandle {
        fun cancel()
    }

    fun interface DebounceScheduler {
        fun schedule(delayMs: Long, action: () -> Unit): DebounceHandle
    }

    class ExecutorDebounceScheduler(
        private val executor: ScheduledExecutorService,
    ) : DebounceScheduler {
        override fun schedule(delayMs: Long, action: () -> Unit): DebounceHandle {
            val future: ScheduledFuture<*> = executor.schedule(action, delayMs, TimeUnit.MILLISECONDS)
            return object : DebounceHandle {
                override fun cancel() {
                    future.cancel(false)
                }
            }
        }
    }

    enum class NetworkChangeTrigger(val wireName: String) {
        PRIMARY_LOST_FAST_PATH("primary_lost_fast_path"),
        MAX_DELAY_CAP("max_delay_cap"),
        DEBOUNCED("debounced"),
    }

    data class NetworkChangeDispatch(
        val trigger: NetworkChangeTrigger,
        val fastPath: Boolean,
        val eventElapsedNs: Long,
        val primaryHandle: Long?,
    )

    data class NetworkSwitchTraceSample(
        val eventElapsedNs: Long,
        val notifyElapsedNs: Long,
        val ackElapsedNs: Long,
        val networkGeneration: Long,
        val trigger: NetworkChangeTrigger,
        val primaryHandle: Long?,
    ) {
        val eventToNotifyNs: Long get() = (notifyElapsedNs - eventElapsedNs).coerceAtLeast(0L)
        val notifyToAckNs: Long get() = (ackElapsedNs - notifyElapsedNs).coerceAtLeast(0L)
        val eventToAckNs: Long get() = (ackElapsedNs - eventElapsedNs).coerceAtLeast(0L)

        /** Backward-compatible nativeCommand JSON payload with `event_elapsed_ns` for N0 trace alignment. */
        fun toNativeCommandJson(): String {
            val handlePart = primaryHandle?.toString() ?: "null"
            return """{"method":"diagnostics.net_switch_trace","event_elapsed_ns":$eventElapsedNs,"params":{"event_elapsed_ns":$eventElapsedNs,"notify_elapsed_ns":$notifyElapsedNs,"ack_elapsed_ns":$ackElapsedNs,"event_to_notify_ns":$eventToNotifyNs,"notify_to_ack_ns":$notifyToAckNs,"event_to_ack_ns":$eventToAckNs,"network_generation":$networkGeneration,"fast_path":${trigger == NetworkChangeTrigger.PRIMARY_LOST_FAST_PATH},"trigger":"${trigger.wireName}","primary_handle":$handlePart}}"""
        }
    }

    /** Bounded zero-I/O in-memory ring buffer for network switch trace samples. */
    class NetworkSwitchTraceBuffer(private val capacity: Int = NETWORK_SWITCH_TRACE_CAPACITY) {
        private val lock = Any()
        private val ring = ArrayDeque<NetworkSwitchTraceSample>(capacity)

        fun record(sample: NetworkSwitchTraceSample) {
            synchronized(lock) {
                while (ring.size >= capacity) {
                    ring.removeFirst()
                }
                ring.addLast(sample)
            }
        }

        fun snapshot(): List<NetworkSwitchTraceSample> = synchronized(lock) { ring.toList() }

        fun clear() = synchronized(lock) { ring.clear() }
    }

    class NetworkChangeCoalescer(
        private val debounceMs: Long = NETWORK_CHANGE_DEBOUNCE_MS,
        private val maxDelayMs: Long = NETWORK_CHANGE_MAX_DELAY_MS,
        private val scheduler: DebounceScheduler,
        private val nowNs: () -> Long = { System.nanoTime() },
        private val onNetworkChangedWithDetail: (NetworkChangeDispatch) -> Unit,
    ) {
        constructor(
            debounceMs: Long = NETWORK_CHANGE_DEBOUNCE_MS,
            scheduler: DebounceScheduler,
            onNetworkChanged: () -> Unit,
        ) : this(
            debounceMs = debounceMs,
            maxDelayMs = NETWORK_CHANGE_MAX_DELAY_MS,
            scheduler = scheduler,
            nowNs = { System.nanoTime() },
            onNetworkChangedWithDetail = { onNetworkChanged() },
        )

        private val lock = Any()
        private val tracked = LinkedHashMap<Long, PhysicalNetworkSnapshot>()
        private var currentPrimaryHandle: Long? = null
        private var baselineEstablished: Boolean = false
        private var lastNotifiedFingerprint: PhysicalNetworkFingerprint? = null
        private var confirmedPrimaryLost: Boolean = false
        private var batchStartNs: Long? = null
        private var batchEventElapsedNs: Long? = null
        private var pendingTask: DebounceHandle? = null
        private var closed: Boolean = false

        fun seedBaseline(initialNetworks: Collection<PhysicalNetworkSnapshot>) {
            synchronized(lock) {
                if (closed) return
                tracked.clear()
                for (net in initialNetworks) {
                    if (net.isEligiblePhysical()) {
                        tracked[net.handle] = net
                    }
                }
                val primary = selectPrimaryLocked()
                currentPrimaryHandle = primary?.handle
                lastNotifiedFingerprint = primary?.fingerprint()
                baselineEstablished = primary != null
                confirmedPrimaryLost = false
                batchStartNs = null
                batchEventElapsedNs = null
                pendingTask?.cancel()
                pendingTask = null
            }
        }

        fun onCapabilitiesUpdated(
            handle: Long,
            hasInternet: Boolean,
            notVpn: Boolean,
            validated: Boolean,
            transportRank: Int,
            eventElapsedNs: Long = nowNs(),
        ) {
            val dispatch = synchronized(lock) {
                if (closed) return
                if (!hasInternet || !notVpn) {
                    val wasPrimary = handle == currentPrimaryHandle || handle == lastNotifiedFingerprint?.handle
                    if (tracked.remove(handle) != null) {
                        return@synchronized evaluateLocked(primaryLost = wasPrimary, eventElapsedNs = eventElapsedNs)
                    }
                    return
                }
                val existing = tracked[handle]
                tracked[handle] = if (existing != null) {
                    existing.copy(
                        hasInternet = true,
                        notVpn = true,
                        validated = validated,
                        transportRank = transportRank,
                    )
                } else {
                    PhysicalNetworkSnapshot(
                        handle = handle,
                        hasInternet = true,
                        notVpn = true,
                        validated = validated,
                        transportRank = transportRank,
                    )
                }
                evaluateLocked(primaryLost = false, eventElapsedNs = eventElapsedNs)
            }
            dispatch?.let(onNetworkChangedWithDetail)
        }

        fun onLinkPropertiesUpdated(
            handle: Long,
            interfaceName: String?,
            defaultRoutes: Set<String>,
            addressFamilies: Set<String>,
            dnsServers: Set<String>,
            hasInternet: Boolean = true,
            notVpn: Boolean = true,
            validated: Boolean? = null,
            transportRank: Int? = null,
            eventElapsedNs: Long = nowNs(),
        ) {
            val dispatch = synchronized(lock) {
                if (closed) return
                if (!hasInternet || !notVpn) {
                    val wasPrimary = handle == currentPrimaryHandle || handle == lastNotifiedFingerprint?.handle
                    if (tracked.remove(handle) != null) {
                        return@synchronized evaluateLocked(primaryLost = wasPrimary, eventElapsedNs = eventElapsedNs)
                    }
                    return
                }
                val existing = tracked[handle]
                tracked[handle] = PhysicalNetworkSnapshot(
                    handle = handle,
                    hasInternet = true,
                    notVpn = true,
                    validated = validated ?: existing?.validated ?: false,
                    transportRank = transportRank ?: existing?.transportRank ?: 0,
                    interfaceName = interfaceName,
                    defaultRoutes = defaultRoutes.toSet(),
                    addressFamilies = addressFamilies.toSet(),
                    dnsServers = dnsServers.toSet(),
                )
                evaluateLocked(primaryLost = false, eventElapsedNs = eventElapsedNs)
            }
            dispatch?.let(onNetworkChangedWithDetail)
        }

        fun onNetworkLost(handle: Long, eventElapsedNs: Long = nowNs()) {
            val dispatch = synchronized(lock) {
                if (closed) return
                val wasPrimary = handle == currentPrimaryHandle || handle == lastNotifiedFingerprint?.handle
                if (tracked.remove(handle) == null) return
                evaluateLocked(primaryLost = wasPrimary, eventElapsedNs = eventElapsedNs)
            }
            dispatch?.let(onNetworkChangedWithDetail)
        }

        fun reset() {
            synchronized(lock) {
                closed = true
                tracked.clear()
                currentPrimaryHandle = null
                baselineEstablished = false
                lastNotifiedFingerprint = null
                confirmedPrimaryLost = false
                batchStartNs = null
                batchEventElapsedNs = null
                pendingTask?.cancel()
                pendingTask = null
            }
        }

        private fun selectPrimaryLocked(): PhysicalNetworkSnapshot? {
            var best: PhysicalNetworkSnapshot? = null
            for (candidate in tracked.values) {
                if (!candidate.isEligiblePhysical()) continue
                if (best == null) {
                    best = candidate
                    continue
                }
                val cmp = comparePriorityLocked(candidate, best)
                if (cmp > 0) {
                    best = candidate
                }
            }
            return best
        }

        private fun comparePriorityLocked(
            a: PhysicalNetworkSnapshot,
            b: PhysicalNetworkSnapshot,
        ): Int {
            if (a.validated != b.validated) return if (a.validated) 1 else -1
            if (a.transportRank != b.transportRank) return a.transportRank.compareTo(b.transportRank)
            if (a.handle == currentPrimaryHandle && b.handle != currentPrimaryHandle) return 1
            if (b.handle == currentPrimaryHandle && a.handle != currentPrimaryHandle) return -1
            return a.handle.compareTo(b.handle)
        }

        private fun evaluateLocked(
            primaryLost: Boolean,
            eventElapsedNs: Long,
        ): NetworkChangeDispatch? {
            val primary = selectPrimaryLocked()
            currentPrimaryHandle = primary?.handle
            val nextFingerprint = primary?.fingerprint()

            if (!baselineEstablished) {
                if (nextFingerprint != null) {
                    lastNotifiedFingerprint = nextFingerprint
                    baselineEstablished = true
                }
                return null
            }

            if (primaryLost) {
                confirmedPrimaryLost = true
            }

            if (nextFingerprint == lastNotifiedFingerprint) {
                pendingTask?.cancel()
                pendingTask = null
                batchStartNs = null
                batchEventElapsedNs = null
                if (nextFingerprint != null) {
                    confirmedPrimaryLost = false
                }
                return null
            }

            // Fast path: confirmed primary network lost (or recovering from offline) and
            // an eligible non-VPN Internet primary is already available -> bypass debounce.
            if ((confirmedPrimaryLost || lastNotifiedFingerprint == null) &&
                primary != null &&
                primary.isEligiblePhysical()
            ) {
                pendingTask?.cancel()
                pendingTask = null
                val dispatchEventNs = if (primaryLost) {
                    eventElapsedNs
                } else {
                    batchEventElapsedNs ?: eventElapsedNs
                }
                batchStartNs = null
                batchEventElapsedNs = null
                confirmedPrimaryLost = false
                lastNotifiedFingerprint = nextFingerprint
                return NetworkChangeDispatch(
                    trigger = NetworkChangeTrigger.PRIMARY_LOST_FAST_PATH,
                    fastPath = true,
                    eventElapsedNs = dispatchEventNs,
                    primaryHandle = primary.handle,
                )
            }

            val now = nowNs()
            val startedNs = batchStartNs ?: now.also {
                batchStartNs = it
                batchEventElapsedNs = eventElapsedNs
            }
            val elapsedMs = ((now - startedNs).coerceAtLeast(0L)) / 1_000_000L
            val remainingMs = (maxDelayMs - elapsedMs).coerceAtLeast(0L)
            val effectiveDelayMs = minOf(debounceMs, remainingMs)

            if (effectiveDelayMs <= 0L) {
                pendingTask?.cancel()
                pendingTask = null
                val dispatchEventNs = batchEventElapsedNs ?: eventElapsedNs
                batchStartNs = null
                batchEventElapsedNs = null
                if (nextFingerprint != null) {
                    confirmedPrimaryLost = false
                }
                lastNotifiedFingerprint = nextFingerprint
                return NetworkChangeDispatch(
                    trigger = NetworkChangeTrigger.MAX_DELAY_CAP,
                    fastPath = false,
                    eventElapsedNs = dispatchEventNs,
                    primaryHandle = primary?.handle,
                )
            }

            val cappedTrigger = if (effectiveDelayMs < debounceMs) {
                NetworkChangeTrigger.MAX_DELAY_CAP
            } else {
                NetworkChangeTrigger.DEBOUNCED
            }
            pendingTask?.cancel()
            pendingTask = scheduler.schedule(effectiveDelayMs) {
                var dispatch: NetworkChangeDispatch? = null
                synchronized(lock) {
                    if (closed) return@synchronized
                    pendingTask = null
                    val currentPrimary = selectPrimaryLocked()
                    val current = currentPrimary?.fingerprint()
                    val dispatchEventNs = batchEventElapsedNs ?: nowNs()
                    batchStartNs = null
                    batchEventElapsedNs = null
                    if (current != lastNotifiedFingerprint) {
                        lastNotifiedFingerprint = current
                        if (current != null) {
                            confirmedPrimaryLost = false
                        }
                        dispatch = NetworkChangeDispatch(
                            trigger = cappedTrigger,
                            fastPath = false,
                            eventElapsedNs = dispatchEventNs,
                            primaryHandle = currentPrimary?.handle,
                        )
                    }
                }
                dispatch?.let(onNetworkChangedWithDetail)
            }
            return null
        }
    }

    enum class VpnConsentOutcome {
        GRANTED,
        CANCELLED,
        TIMED_OUT,
        IGNORED,
    }

    /**
     * Pure JVM-testable state machine for Android's `VpnService.prepare` consent dialog.
     *
     * Rules:
     * - While the Activity is paused behind `com.android.vpndialogs/.ConfirmDialog`, the
     *   pending consent request remains alive up to `VPN_PREPARE_HARD_TIMEOUT_SECONDS` (300s)
     *   so users who read the dialog for > 60s still start TUN on the VERY FIRST tap.
     * - `ActivityResult(RESULT_OK)` transitions immediately to `GRANTED` and releases the
     *   in-flight dialog guard.
     * - `ActivityResult(RESULT_CANCELED)` transitions to `CANCELLED` (`vpn-not-authorized`)
     *   and releases the in-flight dialog guard.
     * - If `Activity.onResume()` fires after the dialog paused the Activity without delivering
     *   an `ActivityResult` (e.g., OEM drops/delays the callback or the user abandons the dialog),
     *   a short post-resume reconciliation re-checks `VpnService.prepare(activity)`:
     *   - `alreadyPrepared == true` -> `GRANTED` (starts TUN immediately on first tap).
     *   - `alreadyPrepared == false` -> `CANCELLED` (non-blocking recovery).
     */
    class VpnConsentStateMachine {
        private val lock = Any()
        private var activeRequestId: Long? = null
        private var dialogInFlight: Boolean = false
        private var activityPausedAfterLaunch: Boolean = false

        fun isDialogInFlight(): Boolean = synchronized(lock) { dialogInFlight }

        fun activeId(): Long? = synchronized(lock) { activeRequestId }

        fun begin(requestId: Long): String? = synchronized(lock) {
            if (activeRequestId != null) return@synchronized "vpn-prepare-busy"
            if (dialogInFlight) return@synchronized "vpn-prepare-dialog-still-active"
            activeRequestId = requestId
            dialogInFlight = true
            activityPausedAfterLaunch = false
            null
        }

        fun clearStaleDialogGuardIfIdle() = synchronized(lock) {
            if (activeRequestId == null) {
                dialogInFlight = false
                activityPausedAfterLaunch = false
            }
        }

        fun abortLaunch(requestId: Long): Boolean = synchronized(lock) {
            if (activeRequestId != requestId) return@synchronized false
            activeRequestId = null
            dialogInFlight = false
            activityPausedAfterLaunch = false
            true
        }

        fun onActivityPaused() = synchronized(lock) {
            if (activeRequestId != null) {
                activityPausedAfterLaunch = true
            }
        }

        fun onActivityResumed(): Long? = synchronized(lock) {
            val active = activeRequestId
            if (active == null) {
                dialogInFlight = false
                activityPausedAfterLaunch = false
                return@synchronized null
            }
            if (activityPausedAfterLaunch) active else null
        }

        fun onActivityResult(
            resultOk: Boolean,
            expectedRequestId: Long? = null,
        ): Pair<Long?, VpnConsentOutcome> = synchronized(lock) {
            dialogInFlight = false
            val active = activeRequestId ?: return@synchronized (null to VpnConsentOutcome.IGNORED)
            if (expectedRequestId != null && active != expectedRequestId) {
                return@synchronized (null to VpnConsentOutcome.IGNORED)
            }
            activeRequestId = null
            activityPausedAfterLaunch = false
            active to if (resultOk) VpnConsentOutcome.GRANTED else VpnConsentOutcome.CANCELLED
        }

        fun reconcileAfterResume(
            requestId: Long,
            alreadyPrepared: Boolean,
        ): VpnConsentOutcome = synchronized(lock) {
            if (activeRequestId != requestId) return@synchronized VpnConsentOutcome.IGNORED
            activeRequestId = null
            dialogInFlight = false
            activityPausedAfterLaunch = false
            if (alreadyPrepared) VpnConsentOutcome.GRANTED else VpnConsentOutcome.CANCELLED
        }

        fun onHardTimeout(requestId: Long): VpnConsentOutcome = synchronized(lock) {
            if (activeRequestId != requestId) return@synchronized VpnConsentOutcome.IGNORED
            activeRequestId = null
            activityPausedAfterLaunch = false
            VpnConsentOutcome.TIMED_OUT
        }

        fun cancel(requestId: Long, clearDialogGuard: Boolean = false): Boolean = synchronized(lock) {
            if (activeRequestId != requestId) return@synchronized false
            activeRequestId = null
            activityPausedAfterLaunch = false
            if (clearDialogGuard) {
                dialogInFlight = false
            }
            true
        }

        fun resetForDestroy() = synchronized(lock) {
            activeRequestId = null
            dialogInFlight = false
            activityPausedAfterLaunch = false
        }
    }

    private val PACKAGE_NAME_PATTERN = Regex("[A-Za-z][A-Za-z0-9_]*(\\.[A-Za-z][A-Za-z0-9_]*)+")
    private val KNOWN_VIRTUAL_TUN_PEER_DNS = listOf(
        "10.66.0.2",
        DEFAULT_TUN_IPV4_DNS,
        DEFAULT_TUN_IPV6_DNS,
    )
    private val ALLOWED_SNAPSHOT_LAST_ERRORS: Set<String> = setOf(
        // Defined in mobile-runtime/src/owner.rs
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
        // Defined in mobile-runtime/src/android_bridge.rs & android_jni.rs
        "unsupported",
        "forbidden",
        "stale_identity",
        "busy",
        "not_running",
        "result_unknown",
        "api_error",
        "runtime_error",
        "runtime_start_in_progress",
        "previous_runtime_stop_in_progress",
        "previous_runtime_stop_unconfirmed",
        "previous_runtime_still_running",
        "stop_timeout_in_progress",
        "start_timeout_in_progress",
        "stop_task_terminated_unexpectedly",
        "start_task_panicked",
        "native_panic",
        // Defined in NativeVpnRuntime.kt
        NativeVpnRuntime.LOAD_ERROR_UNSATISFIED_LINK,
        NativeVpnRuntime.LOAD_ERROR_SECURITY_DENIED,
    )
    private val ALLOWED_VPN_START_REASONS: Set<String> = setOf(
        "invalid-profile-id",
        "invalid-config-json",
        "invalid-tun-ipv4",
        "invalid-tun-ipv6",
        "unexpected-vpn-start-field",
        "missing-profile-id",
        "missing-config-json",
        "invalid-tun-mtu",
        "invalid-bypass-mode",
        "empty-whitelist-packages",
        "invalid-bypass-packages",
        "invalid-bypass-package-entry",
        "invalid-dns-hijack",
        "invalid-dns-servers",
        "invalid-dns-server-entry",
        "invalid-http-proxy-port",
        "system-proxy-unsupported",
    )

    /**
     * Exact allowlist sanitizer for snapshot `lastError` values.
     * Only static error codes defined in `owner.rs`, `android_bridge.rs`, or
     * `NativeVpnRuntime.kt` are permitted; any dynamic linker path, stack trace,
     * IP address, or local path is folded to `"runtime_error"`.
     */
    fun sanitizeSnapshotLastError(raw: String?): String? {
        val trimmed = raw?.trim()?.takeIf { it.isNotEmpty() } ?: return null
        return if (trimmed in ALLOWED_SNAPSHOT_LAST_ERRORS) trimmed else "runtime_error"
    }

    /** Closed-set failure-stage tokens only; never returns arbitrary native text. */
    internal val FAILURE_STAGES: Set<String> = setOf(
        "executor_unavailable", "system_dns_disallowed", "proxy_new", "protector",
        "wait_ready_timeout", "wait_ready_failed", "tun_attach", "runtime_panicked",
        "start_verified", "start_verified_proxy", "start_verified_tun", "bridge_timeout",
        "native_start_exception", "invalid_start_receipt",
    )

    fun sanitizeFailureStage(raw: String?): String? = raw?.trim()?.takeIf { FAILURE_STAGES.contains(it) }

    fun sanitizeVpnStartReason(raw: String?, fallback: String): String {
        val trimmed = raw?.trim()?.takeIf { it.isNotEmpty() } ?: return fallback
        return if (trimmed in ALLOWED_VPN_START_REASONS) trimmed else fallback
    }

    data class CidrAddress(val address: String, val prefixLength: Int) {
        val cidr: String get() = "$address/$prefixLength"
    }

    data class VpnStartSpec(
        val profileId: String,
        val configJson: String,
        val tunMtu: Int = DEFAULT_TUN_MTU,
        val tunIpv4: String = DEFAULT_TUN_IPV4,
        val tunIpv6: String? = null,
        val bypassMode: String = "all",
        val bypassPackages: List<String> = emptyList(),
        val sessionName: String = DEFAULT_SESSION_NAME,
        val dnsHijack: Boolean? = null,
        val dnsDisabled: Boolean = false,
        val reloadConfig: Boolean = false,
        val dnsServers: List<String> = emptyList(),
        val httpProxyPort: Int? = null,
    ) {
        // Reload is an operation, never part of the retained interface policy.
        fun forRebuild(): VpnStartSpec = copy(reloadConfig = false)
    }

    fun isSharingAddress(address: java.net.InetAddress): Boolean =
        address is java.net.Inet4Address && address.isSiteLocalAddress

    fun isSystemProxySupported(sdkInt: Int): Boolean = sdkInt >= MIN_SYSTEM_PROXY_API

    fun validateHttpProxyPort(port: Int?, sdkInt: Int = MIN_SYSTEM_PROXY_API): Result<Int?> {
        if (port == null) return Result.success(null)
        if (port !in MIN_HTTP_PROXY_PORT..MAX_HTTP_PROXY_PORT) {
            return Result.failure(IllegalArgumentException("invalid-http-proxy-port"))
        }
        if (!isSystemProxySupported(sdkInt)) {
            return Result.failure(IllegalArgumentException("system-proxy-unsupported"))
        }
        return Result.success(port)
    }

    fun encodeDnsHijackFlag(dnsHijack: Boolean?): Int = when (dnsHijack) {
        true -> 1
        false -> 0
        null -> -1
    }

    enum class StartFinalizeStatus {
        COMMITTED,
        STALE_OR_REVOKED,
        CALLBACK_FAILED,
        NOTIFICATION_FAILED,
    }

    /**
     * Pure JVM-testable lifecycle epoch & revocation gate shared by `ZNetVpnService`.
     * All transitions (`epoch`, `revokedAtEpoch`, `revoked`, `established`, and the
     * in-flight start completion/cancellation handle) are guarded by a single lock so
     * `finalizeStart(expectedEpoch, ...)` / `tryCommitStart(expectedEpoch)` and
     * `recordRevoke()` are strictly atomic:
     * - Physical network callback registration + connected foreground notification update
     *   MUST both succeed BEFORE `established = true` and `ok = true` are emitted.
     * - `onRevoke()` can NEVER interleave between callback registration, notification update,
     *   and commit, and can NEVER leave an orphaned callback or connected notification.
     */
    class VpnLifecycleGate {
        private val lock = Any()
        private var epoch: Long = 0L
        private var revokedAtEpoch: Long = 0L
        private var revoked: Boolean = false
        private var established: Boolean = false
        private var inFlightStartEpoch: Long? = null
        private var inFlightStartCancel: ((reason: String, message: String) -> Unit)? = null

        fun currentEpoch(): Long = synchronized(lock) { epoch }

        fun isRevoked(): Boolean = synchronized(lock) { revoked }

        fun isEstablished(): Boolean = synchronized(lock) { established }

        fun beginStart(onCancel: ((reason: String, message: String) -> Unit)? = null): Long =
            synchronized(lock) {
                val previousCancel = inFlightStartCancel
                inFlightStartEpoch = null
                inFlightStartCancel = null
                epoch += 1L
                revoked = false
                inFlightStartEpoch = epoch
                inFlightStartCancel = onCancel
                previousCancel?.invoke("superseded", "新的 VPN 启动请求已取代旧请求")
                epoch
            }

        fun tryCommitStart(expectedEpoch: Long, onCommit: (() -> Unit)? = null): Boolean =
            synchronized(lock) {
                if (epoch == expectedEpoch && !revoked && revokedAtEpoch < expectedEpoch) {
                    established = true
                    if (inFlightStartEpoch == expectedEpoch) {
                        inFlightStartEpoch = null
                        inFlightStartCancel = null
                    }
                    onCommit?.invoke()
                    true
                } else {
                    false
                }
            }

        // A proxy-only VPN interface is not an external TUN. Commit its receipt
        // under the same revoke/stop fence, without changing the TUN state.
        fun tryCommitSystemProxy(expectedEpoch: Long, onCommit: () -> Unit): Boolean =
            synchronized(lock) {
                if (epoch != expectedEpoch || inFlightStartEpoch != expectedEpoch ||
                    revoked || revokedAtEpoch >= expectedEpoch
                ) {
                    return@synchronized false
                }
                onCommit()
                inFlightStartEpoch = null
                inFlightStartCancel = null
                true
            }

        /**
         * Atomically execute the final rollback-capable start steps
         * (`registerCallback` -> `updateConnectedNotification`) and commit
         * `established = true` + `onCommit()` strictly serialized with `recordRevoke()`.
         *
         * If the epoch is stale/revoked or either step fails, `established` stays `false`,
         * any newly registered callback is immediately unregistered under the lock,
         * `onCommit` is NEVER called, and `onRollback(status)` runs outside the lock so
         * native teardown never blocks `onRevoke()`.
         */
        fun finalizeStart(
            expectedEpoch: Long,
            registerCallback: () -> Boolean,
            unregisterCallback: () -> Unit,
            updateConnectedNotification: () -> Boolean,
            onCommit: () -> Unit,
            onRollback: (StartFinalizeStatus) -> Unit,
        ): StartFinalizeStatus {
            val status = synchronized(lock) {
                if (epoch != expectedEpoch || revoked || revokedAtEpoch >= expectedEpoch) {
                    return@synchronized StartFinalizeStatus.STALE_OR_REVOKED
                }
                val callbackRegistered = try {
                    registerCallback()
                } catch (_: Throwable) {
                    false
                }
                if (!callbackRegistered) {
                    established = false
                    if (inFlightStartEpoch == expectedEpoch) {
                        inFlightStartEpoch = null
                        inFlightStartCancel = null
                    }
                    return@synchronized StartFinalizeStatus.CALLBACK_FAILED
                }
                val notificationUpdated = try {
                    updateConnectedNotification()
                } catch (_: Throwable) {
                    false
                }
                if (!notificationUpdated) {
                    try {
                        unregisterCallback()
                    } catch (_: Throwable) {
                        // Best-effort cleanup during rollback.
                    }
                    established = false
                    if (inFlightStartEpoch == expectedEpoch) {
                        inFlightStartEpoch = null
                        inFlightStartCancel = null
                    }
                    return@synchronized StartFinalizeStatus.NOTIFICATION_FAILED
                }
                established = true
                if (inFlightStartEpoch == expectedEpoch) {
                    inFlightStartEpoch = null
                    inFlightStartCancel = null
                }
                onCommit()
                StartFinalizeStatus.COMMITTED
            }
            if (status != StartFinalizeStatus.COMMITTED) {
                onRollback(status)
            }
            return status
        }

        fun clearInFlightStart(expectedEpoch: Long) = synchronized(lock) {
            if (inFlightStartEpoch == expectedEpoch) {
                inFlightStartEpoch = null
                inFlightStartCancel = null
            }
        }

        fun clearEstablished() = synchronized(lock) {
            established = false
        }

        fun invalidateForStop(onInvalidate: (() -> Unit)? = null): Long = synchronized(lock) {
            epoch += 1L
            established = false
            val cancel = inFlightStartCancel
            inFlightStartEpoch = null
            inFlightStartCancel = null
            onInvalidate?.invoke()
            cancel?.invoke("cancelled-by-stop", "VPN 启动已被停止请求取消")
            epoch
        }

        fun invalidateForTimeout(): Long = synchronized(lock) {
            epoch += 1L
            established = false
            val cancel = inFlightStartCancel
            inFlightStartEpoch = null
            inFlightStartCancel = null
            cancel?.invoke("vpn-start-timeout", "等待 VPN 隧道与内核启动超时")
            epoch
        }

        fun invalidateForDestroy(onInvalidate: (() -> Unit)? = null): Long = synchronized(lock) {
            epoch += 1L
            established = false
            val cancel = inFlightStartCancel
            inFlightStartEpoch = null
            inFlightStartCancel = null
            onInvalidate?.invoke()
            cancel?.invoke("service-destroyed", "VPN 服务已销毁")
            epoch
        }

        fun recordRevoke(onRevoke: (() -> Unit)? = null): Long = synchronized(lock) {
            epoch += 1L
            revokedAtEpoch = maxOf(revokedAtEpoch, epoch)
            revoked = true
            established = false
            val cancel = inFlightStartCancel
            inFlightStartEpoch = null
            inFlightStartCancel = null
            onRevoke?.invoke()
            cancel?.invoke("vpn-revoked", "系统已回收 VPN 授权")
            epoch
        }

        fun isStartCurrent(expectedEpoch: Long): Boolean = synchronized(lock) {
            epoch == expectedEpoch && !revoked && revokedAtEpoch < expectedEpoch
        }

        fun isEpochCurrent(expectedEpoch: Long): Boolean = synchronized(lock) {
            epoch == expectedEpoch
        }

        fun runIfEpochCurrent(expectedEpoch: Long, action: () -> Unit): Boolean = synchronized(lock) {
            if (epoch != expectedEpoch) return@synchronized false
            action()
            true
        }

        fun wasRevokedSince(expectedEpoch: Long): Boolean = synchronized(lock) {
            revokedAtEpoch >= expectedEpoch
        }
    }

    data class VpnBuilderPlan(
        val sessionName: String,
        val mtu: Int,
        val ipv4: CidrAddress,
        val ipv6: CidrAddress?,
        val dnsServers: List<String>,
        val allowedPackages: List<String>,
        val disallowedPackages: List<String>,
        val httpProxyPort: Int? = null,
    )

    data class StartReceipt(
        val ok: Boolean,
        val error: String?,
        val coreInstanceId: String?,
        val configRevision: String?,
        val profileId: String?,
        val coreVersion: String?,
        val managedHttpProxyPort: Int?,
        val externalTunAttached: Boolean,
        val protectedEgress: Boolean,
        val dnsHijack: Boolean,
        val dnsConfirmed: Boolean,
        val networkGeneration: Long,
        val failureStage: String? = null,
        val failureStageMs: Long? = null,
    )

    data class StopReceipt(
        val ok: Boolean,
        val stopped: Boolean,
        val wasRunning: Boolean,
        val coreInstanceId: String?,
        val configRevision: String?,
        val error: String?,
    )

    data class SnapshotReceipt(
        val phase: String,
        val proxyRunning: Boolean,
        val externalTunAttached: Boolean,
        val protectedEgress: Boolean,
        val dnsHijack: Boolean,
        val dnsConfirmed: Boolean,
        val coreInstanceId: String?,
        val profileId: String?,
        val configRevision: String?,
        val coreVersion: String?,
        val managedHttpProxyPort: Int?,
        val networkGeneration: Long,
        val lastError: String?,
    )

    fun clampMtu(mtu: Int): Int {
        if (mtu <= 0) return DEFAULT_TUN_MTU
        return mtu.coerceIn(MIN_TUN_MTU, MAX_TUN_MTU)
    }

    fun parseIpv4Cidr(cidr: String): CidrAddress? {
        val parts = cidr.trim().split("/")
        if (parts.size != 2) return null
        val host = parts[0].trim()
        val prefix = parts[1].trim().toIntOrNull() ?: return null
        if (prefix !in 1..32 || !host.contains('.')) return null
        val parsed = try {
            InetAddress.getByName(host)
        } catch (_: Exception) {
            return null
        }
        if (parsed !is Inet4Address || parsed.hostAddress != host) return null
        return CidrAddress(host, prefix)
    }

    fun parseIpv6Cidr(cidr: String): CidrAddress? {
        val parts = cidr.trim().split("/")
        if (parts.size != 2) return null
        val host = parts[0].trim()
        val prefix = parts[1].trim().toIntOrNull() ?: return null
        if (prefix !in 1..128 || !host.contains(':')) return null
        val parsed = try {
            InetAddress.getByName(host)
        } catch (_: Exception) {
            return null
        }
        if (parsed !is Inet6Address) return null
        return CidrAddress(host, prefix)
    }

    /**
     * Derive the peer TUN DNS address so system DNS queries enter the TUN
     * descriptor and are intercepted by Zero Core's DNS hijack / Fake-IP stack.
     */
    fun deriveTunIpv4Dns(ipv4: CidrAddress): String {
        val octets = ipv4.address.split('.').mapNotNull { it.toIntOrNull() }
        if (octets.size != 4) return DEFAULT_TUN_IPV4_DNS
        val nextLast = octets[3] + 1
        return if (nextLast in 1..254) {
            "${octets[0]}.${octets[1]}.${octets[2]}.$nextLast"
        } else {
            DEFAULT_TUN_IPV4_DNS
        }
    }

    fun validPackageName(name: String): Boolean =
        name.length in 3..192 && PACKAGE_NAME_PATTERN.matches(name)

    fun parseBypassMode(mode: String?): String? = when (mode?.trim()?.lowercase()) {
        null, "", "all" -> "all"
        "blacklist" -> "blacklist"
        "whitelist" -> "whitelist"
        else -> null
    }

    fun normalizeBypassMode(mode: String?): String = parseBypassMode(mode) ?: "all"

    fun normalizeBypassPackages(packages: List<String>): List<String> = packages
        .asSequence()
        .map { it.trim() }
        .filter { validPackageName(it) }
        .distinct()
        .take(MAX_BYPASS_PACKAGES)
        .toList()

    private fun canonicalIpLiteral(raw: String): InetAddress? {
        val trimmed = raw.trim().removePrefix("[").removeSuffix("]")
        if (trimmed.isEmpty() || trimmed.contains('/')) return null
        val isV4Literal = trimmed.contains('.') && !trimmed.contains(':')
        val isV6Literal = trimmed.contains(':')
        if (!isV4Literal && !isV6Literal) return null
        val parsed = try {
            InetAddress.getByName(trimmed)
        } catch (_: Exception) {
            return null
        }
        if (isV4Literal && (parsed !is Inet4Address || parsed.hostAddress != trimmed)) return null
        if (isV6Literal && parsed !is Inet6Address) return null
        return parsed
    }

    internal fun isGloballyRoutableUnicastV4(address: Inet4Address): Boolean {
        val bytes = address.address
        if (bytes.size != 4) return false
        val o0 = bytes[0].toInt() and 0xff
        val o1 = bytes[1].toInt() and 0xff
        val o2 = bytes[2].toInt() and 0xff
        // Reject:
        // - 0.0.0.0/8 ("this network" / unspecified)
        // - 10.0.0.0/8 (RFC 1918 private)
        // - 100.64.0.0/10 (RFC 6598 CGNAT / shared address space)
        // - 127.0.0.0/8 (loopback)
        // - 169.254.0.0/16 (link-local)
        // - 172.16.0.0/12 (RFC 1918 private)
        // - 192.0.0.0/24 (IETF protocol assignments)
        // - 192.0.2.0/24 (TEST-NET-1 documentation)
        // - 192.168.0.0/16 (RFC 1918 private)
        // - 198.18.0.0/15 (benchmarking / Fake-IP)
        // - 198.51.100.0/24 (TEST-NET-2 documentation)
        // - 203.0.113.0/24 (TEST-NET-3 documentation)
        // - 224.0.0.0/4 (multicast)
        // - 240.0.0.0/4 (Class E reserved, including 240.0.0.1 and 255.255.255.255)
        if (o0 == 0) return false
        if (o0 == 10) return false
        if (o0 == 100 && (o1 and 0xc0) == 64) return false
        if (o0 == 127) return false
        if (o0 == 169 && o1 == 254) return false
        if (o0 == 172 && (o1 and 0xf0) == 16) return false
        if (o0 == 192 && o1 == 0 && o2 == 0) return false
        if (o0 == 192 && o1 == 0 && o2 == 2) return false
        if (o0 == 192 && o1 == 168) return false
        if (o0 == 198 && (o1 and 0xfe) == 18) return false
        if (o0 == 198 && o1 == 51 && o2 == 100) return false
        if (o0 == 203 && o1 == 0 && o2 == 113) return false
        if ((o0 and 0xf0) == 224) return false
        if (o0 >= 240) return false
        return true
    }

    internal fun isGloballyRoutableUnicastV6(address: Inet6Address): Boolean {
        val bytes = address.address
        if (bytes.size != 16) return false
        val s0 = ((bytes[0].toInt() and 0xff) shl 8) or (bytes[1].toInt() and 0xff)
        val s1 = ((bytes[2].toInt() and 0xff) shl 8) or (bytes[3].toInt() and 0xff)
        val s2 = ((bytes[4].toInt() and 0xff) shl 8) or (bytes[5].toInt() and 0xff)
        // Accept ONLY global unicast 2000::/3 (rejects ::, ::1, fc00::/7 ULA, fe80::/10, ff00::/8, etc.).
        if ((s0 and 0xe000) != 0x2000) return false
        // Reject documentation 2001:db8::/32
        if (s0 == 0x2001 && s1 == 0x0db8) return false
        // Reject benchmarking 2001:2::/48
        if (s0 == 0x2001 && s1 == 0x0002 && s2 == 0x0000) return false
        // Reject ORCHID 2001:10::/28 and ORCHIDv2 2001:20::/28
        if (s0 == 0x2001 && ((s1 and 0xfff0) == 0x0010 || (s1 and 0xfff0) == 0x0020)) return false
        return true
    }

    fun parseReachableDnsIp(raw: String, allowIpv6: Boolean): String? {
        val parsed = canonicalIpLiteral(raw) ?: return null
        return when (parsed) {
            is Inet4Address -> if (isGloballyRoutableUnicastV4(parsed)) parsed.hostAddress else null
            is Inet6Address -> if (allowIpv6 && isGloballyRoutableUnicastV6(parsed)) parsed.hostAddress else null
            else -> null
        }
    }

    /**
     * Build a validated plan for `VpnService.Builder`.
     *
     * Note: We deliberately do NOT unconditionally add our own package to
     * `disallowedPackages` so in-app WebView checks (such as `LeakCheckView`)
     * travel through the TUN tunnel, while every Zero Core outbound socket
     * calls `VpnService.protect(fd)` to bypass the tunnel without looping.
     *
     * DNS policy:
     * - When `dnsHijack != false`, advertise the virtual peer TUN DNS IP(s) so
     *   system DNS traffic is routed into the TUN stack and intercepted by Zero Core.
     * - When `dnsHijack == false`, NEVER advertise virtual peer fake-IP DNS (which
     *   would blackhole all system DNS queries); instead advertise reachable real IP
     *   upstream DNS servers extracted from config or safe public fallbacks.
     */
    fun buildBuilderPlan(
        spec: VpnStartSpec,
        sdkInt: Int = MIN_SYSTEM_PROXY_API,
    ): Result<VpnBuilderPlan> {
        val profileId = spec.profileId.trim()
        if (profileId.isEmpty() || profileId.length > 128) {
            return Result.failure(IllegalArgumentException("invalid-profile-id"))
        }
        val configBytes = spec.configJson.toByteArray(Charsets.UTF_8).size
        if (configBytes <= 2 || configBytes > MAX_CONFIG_BYTES) {
            return Result.failure(IllegalArgumentException("invalid-config-json"))
        }
        val validatedHttpProxyPort = validateHttpProxyPort(spec.httpProxyPort, sdkInt)
            .getOrElse { return Result.failure(it) }
        val ipv4 = parseIpv4Cidr(spec.tunIpv4.ifBlank { DEFAULT_TUN_IPV4 })
            ?: return Result.failure(IllegalArgumentException("invalid-tun-ipv4"))
        val ipv6 = spec.tunIpv6?.trim()?.takeIf { it.isNotEmpty() }?.let { raw ->
            parseIpv6Cidr(raw) ?: return Result.failure(IllegalArgumentException("invalid-tun-ipv6"))
        }
        val virtualV4Peer = deriveTunIpv4Dns(ipv4)
        val dnsServers = if (spec.dnsDisabled) {
            emptyList()
        } else if (spec.dnsHijack != false) {
            buildList {
                add(virtualV4Peer)
                if (ipv6 != null) {
                    add(DEFAULT_TUN_IPV6_DNS)
                }
            }
        } else {
            val allowIpv6 = ipv6 != null
            val forbiddenPeers = buildSet {
                canonicalIpLiteral(virtualV4Peer)?.hostAddress?.let { add(it) }
                for (knownPeer in KNOWN_VIRTUAL_TUN_PEER_DNS) {
                    canonicalIpLiteral(knownPeer)?.hostAddress?.let { add(it) }
                }
            }
            val resolved = spec.dnsServers
                .asSequence()
                .mapNotNull { parseReachableDnsIp(it, allowIpv6) }
                .filter { it !in forbiddenPeers }
                .distinct()
                .take(MAX_DNS_SERVERS)
                .toMutableList()
            val hasV4 = resolved.any { !it.contains(':') }
            if (!hasV4) {
                resolved.add(FALLBACK_UPSTREAM_IPV4_DNS)
            }
            if (allowIpv6) {
                val hasV6 = resolved.any { it.contains(':') }
                if (!hasV6 && resolved.size < MAX_DNS_SERVERS) {
                    resolved.add(FALLBACK_UPSTREAM_IPV6_DNS)
                }
            }
            resolved.toList()
        }
        val mode = parseBypassMode(spec.bypassMode)
            ?: return Result.failure(IllegalArgumentException("invalid-bypass-mode"))
        val packages = normalizeBypassPackages(spec.bypassPackages)
        if (mode == "whitelist" && packages.isEmpty()) {
            return Result.failure(IllegalArgumentException("empty-whitelist-packages"))
        }
        val allowed = if (mode == "whitelist") packages else emptyList()
        val disallowed = if (mode == "blacklist") packages else emptyList()
        val sessionName = spec.sessionName.trim().ifEmpty { DEFAULT_SESSION_NAME }.take(64)

        return Result.success(
            VpnBuilderPlan(
                sessionName = sessionName,
                mtu = clampMtu(spec.tunMtu),
                ipv4 = ipv4,
                ipv6 = ipv6,
                dnsServers = dnsServers,
                allowedPackages = allowed,
                disallowedPackages = disallowed,
                httpProxyPort = validatedHttpProxyPort,
            ),
        )
    }

    fun parseStartReceipt(raw: String): Result<StartReceipt> = runCatching {
        val obj = parseFlatJsonObject(raw)
        val ok = obj.boolean("ok") ?: throw IllegalArgumentException("missing-ok")
        StartReceipt(
            ok = ok,
            error = obj.string("error"),
            coreInstanceId = obj.string("coreInstanceId"),
            configRevision = obj.string("configRevision"),
            profileId = obj.string("profileId"),
            coreVersion = obj.string("coreVersion"),
            managedHttpProxyPort = obj.int("managedHttpProxyPort")?.takeIf { it in 1..65535 },
            externalTunAttached = obj.boolean("externalTunAttached") ?: false,
            protectedEgress = obj.boolean("protectedEgress") ?: false,
            dnsHijack = obj.boolean("dnsHijack") ?: false,
            dnsConfirmed = obj.boolean("dnsConfirmed") ?: false,
            networkGeneration = obj.long("networkGeneration") ?: 0L,
            failureStage = obj.string("failureStage"),
            failureStageMs = obj.long("failureStageMs"),
        )
    }

    fun parseStopReceipt(raw: String): Result<StopReceipt> = runCatching {
        val obj = parseFlatJsonObject(raw)
        StopReceipt(
            ok = obj.boolean("ok") ?: false,
            stopped = obj.boolean("stopped") ?: false,
            wasRunning = obj.boolean("wasRunning") ?: false,
            coreInstanceId = obj.string("coreInstanceId"),
            configRevision = obj.string("configRevision"),
            error = obj.string("error"),
        )
    }

    fun parseSnapshotReceipt(raw: String): Result<SnapshotReceipt> = runCatching {
        val obj = parseFlatJsonObject(raw)
        val phase = obj.string("phase")?.takeIf { it.isNotBlank() }
            ?: throw IllegalArgumentException("missing-phase")
        SnapshotReceipt(
            phase = phase,
            proxyRunning = obj.boolean("proxyRunning") ?: throw IllegalArgumentException("missing-running-evidence"),
            externalTunAttached = obj.boolean("externalTunAttached") ?: throw IllegalArgumentException("missing-tun-evidence"),
            protectedEgress = obj.boolean("protectedEgress") ?: false,
            dnsHijack = obj.boolean("dnsHijack") ?: false,
            dnsConfirmed = obj.boolean("dnsConfirmed") ?: false,
            coreInstanceId = obj.string("coreInstanceId"),
            profileId = obj.string("profileId"),
            configRevision = obj.string("configRevision"),
            coreVersion = obj.string("coreVersion"),
            managedHttpProxyPort = obj.int("managedHttpProxyPort")?.takeIf { it in 1..65535 },
            networkGeneration = obj.long("networkGeneration") ?: 0L,
            lastError = obj.string("lastError"),
        )
    }

    /**
     * Minimal, pure-Kotlin flat JSON object reader so `NativeVpnPolicy` runs on
     * plain JVM unit tests without requiring Robolectric or org.json Android stubs.
     */
    internal class FlatJson(private val fields: Map<String, Any?>) {
        fun string(key: String): String? = fields[key] as? String
        fun boolean(key: String): Boolean? = fields[key] as? Boolean
        fun int(key: String): Int? = (fields[key] as? Number)?.toInt()
        fun long(key: String): Long? = (fields[key] as? Number)?.toLong()
    }

    internal fun parseFlatJsonObject(raw: String): FlatJson {
        val s = raw.trim()
        require(s.startsWith('{') && s.endsWith('}')) { "expected JSON object" }
        val result = LinkedHashMap<String, Any?>()
        var idx = 1
        fun skipWs() {
            while (idx < s.length && s[idx].isWhitespace()) idx++
        }
        fun readString(): String {
            require(idx < s.length && s[idx] == '"') { "expected string" }
            idx++
            val sb = StringBuilder()
            while (idx < s.length) {
                val ch = s[idx++]
                if (ch == '"') return sb.toString()
                if (ch == '\\') {
                    require(idx < s.length) { "truncated escape" }
                    when (val esc = s[idx++]) {
                        '"', '\\', '/' -> sb.append(esc)
                        'b' -> sb.append('\b')
                        'f' -> sb.append('\u000C')
                        'n' -> sb.append('\n')
                        'r' -> sb.append('\r')
                        't' -> sb.append('\t')
                        'u' -> {
                            require(idx + 4 <= s.length) { "truncated unicode" }
                            val code = s.substring(idx, idx + 4).toInt(16)
                            sb.append(code.toChar())
                            idx += 4
                        }
                        else -> throw IllegalArgumentException("invalid escape \\$esc")
                    }
                } else {
                    sb.append(ch)
                }
            }
            throw IllegalArgumentException("unterminated string")
        }
        skipWs()
        if (idx < s.length && s[idx] == '}') return FlatJson(result)
        while (idx < s.length) {
            skipWs()
            val key = readString()
            skipWs()
            require(idx < s.length && s[idx] == ':') { "expected colon" }
            idx++
            skipWs()
            val value: Any? = when {
                idx >= s.length -> throw IllegalArgumentException("unexpected end")
                s[idx] == '"' -> readString()
                s.startsWith("true", idx) -> { idx += 4; true }
                s.startsWith("false", idx) -> { idx += 5; false }
                s.startsWith("null", idx) -> { idx += 4; null }
                s[idx] == '-' || s[idx].isDigit() -> {
                    val start = idx
                    if (s[idx] == '-') idx++
                    while (idx < s.length && (s[idx].isDigit() || s[idx] == '.')) idx++
                    val num = s.substring(start, idx)
                    num.toLongOrNull() ?: num.toDouble()
                }
                else -> throw IllegalArgumentException("unsupported value at $idx")
            }
            result[key] = value
            skipWs()
            if (idx < s.length && s[idx] == ',') {
                idx++
            } else if (idx < s.length && s[idx] == '}') {
                idx++
                break
            } else {
                throw IllegalArgumentException("expected comma or closing brace")
            }
        }
        skipWs()
        require(idx == s.length) { "trailing content" }
        return FlatJson(result)
    }
}
