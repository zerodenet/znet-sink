package org.zerodenet.znetsink.nativeio

import android.app.Service
import android.content.*
import android.os.*
import android.os.Process
import android.system.Os
import android.system.OsConstants
import android.system.StructTimeval
import app.tauri.plugin.JSObject
import org.json.JSONObject
import java.io.FileDescriptor
import java.nio.ByteBuffer
import java.util.concurrent.*
import java.util.concurrent.locks.ReentrantReadWriteLock
import kotlin.concurrent.read
import kotlin.concurrent.write

// Binder carries just the descriptor. A validated 4 MiB configuration exceeds Binder's limit.
private const val CALL = IBinder.FIRST_CALL_TRANSACTION
private const val EXIT = CALL + 1
private const val MAX_FRAME = 32 * 1024 * 1024

private class Channel(private val fd: FileDescriptor) {
    init {
        for (option in listOf(OsConstants.SO_RCVTIMEO, OsConstants.SO_SNDTIMEO)) {
            Os.setsockoptTimeval(fd, OsConstants.SOL_SOCKET, option, StructTimeval.fromMillis(90000L))
        }
    }
    private fun transfer(bytes: ByteArray, send: Boolean): ByteArray {
        var offset = 0
        while (offset < bytes.size) {
            val n = if (send) Os.write(fd, bytes, offset, bytes.size - offset)
                else Os.read(fd, bytes, offset, bytes.size - offset)
            check(n > 0)
            offset += n
        }
        return bytes
    }
    fun send(value: String) {
        val bytes = value.toByteArray()
        require(bytes.size in 1..MAX_FRAME)
        transfer(ByteBuffer.allocate(4).putInt(bytes.size).array(), true)
        transfer(bytes, true)
    }
    fun receive(): String {
        val n = ByteBuffer.wrap(transfer(ByteArray(4), false)).int
        require(n in 1..MAX_FRAME)
        return String(transfer(ByteArray(n), false), Charsets.UTF_8)
    }
}

internal object KernelClient {
    private val gate = ReentrantReadWriteLock(true)
    private var binding: ServiceConnection? = null
    private var remote: IBinder? = null

    @Synchronized private fun bind(app: Context): IBinder {
        remote?.takeIf { it.isBinderAlive }?.let { return it }
        binding?.let { app.unbindService(it) }
        binding = null
        val ready = CompletableFuture<IBinder>()
        val connection = object : ServiceConnection {
            override fun onServiceConnected(name: ComponentName, service: IBinder) { ready.complete(service) }
            override fun onServiceDisconnected(name: ComponentName) { ready.cancel(false) }
        }
        check(app.bindService(Intent(app, KernelService::class.java), connection, Context.BIND_AUTO_CREATE))
        binding = connection
        return ready.get(10, TimeUnit.SECONDS).also { remote = it }
    }

    private fun exchange(binder: IBinder, op: String, args: JSONObject): JSObject {
        val pair = ParcelFileDescriptor.createSocketPair()
        return pair[0].use { local ->
            pair[1].use { peer ->
                val parcel = Parcel.obtain()
                try {
                    parcel.writeFileDescriptor(peer.fileDescriptor)
                    check(binder.transact(CALL, parcel, null, IBinder.FLAG_ONEWAY))
                } finally { parcel.recycle() }
            }
            val channel = Channel(local.fileDescriptor)
            channel.send(op)
            channel.send(args.toString())
            JSObject(channel.receive())
        }
    }

    fun call(context: Context, op: String, args: JSONObject): JSObject {
        val app = context.applicationContext
        if (op != "select") return gate.read { exchange(bind(app), op, args) }
        return gate.write {
            val binder = bind(app)
            check(exchange(binder, op, args).optBoolean("ok"))
            val dead = CountDownLatch(1)
            binder.linkToDeath({ dead.countDown() }, 0)
            val parcel = Parcel.obtain()
            try { check(binder.transact(EXIT, parcel, null, IBinder.FLAG_ONEWAY)) }
            finally { parcel.recycle() }
            check(dead.await(5, TimeUnit.SECONDS))
            // An invalid JNI contract can terminate the new process during load.
            // Only retry the read, never the mutation. The crash guard has reset the source.
            try {
                exchange(bind(app), "status", JSONObject())
            } catch (failure: Exception) {
                if (remote?.isBinderAlive == true) throw failure
                exchange(bind(app), "status", JSONObject())
            }
        }
    }
}

class KernelService : Service() {
    // Admission is bounded by NativeIoPlugin's control, command and probe queues.
    private val workers = Executors.newCachedThreadPool()
    private val gate = ReentrantReadWriteLock(true)
    @Volatile private var retiring = false
    private val packagesChanged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            if (intent.data?.schemeSpecificPart != KernelPackages(context).name || !KernelLoader.pluginActive) return
            workers.execute {
                gate.write {
                    if (!retiring && KernelLoader.pluginActive) {
                        retiring = true
                        KernelLoader.select(KernelPolicy.BUNDLED, "插件已卸载或更新，已切回内置内核，请重新连接")
                        ZNetVpnService.requestStop(applicationContext)
                        Process.killProcess(Process.myPid())
                    }
                }
            }
        }
    }
    override fun onCreate() {
        super.onCreate()
        KernelLoader.context = applicationContext
        val filter = IntentFilter(Intent.ACTION_PACKAGE_REMOVED).apply {
            addAction(Intent.ACTION_PACKAGE_REPLACED)
            addDataScheme("package")
        }
        androidx.core.content.ContextCompat.registerReceiver(
            this, packagesChanged, filter, androidx.core.content.ContextCompat.RECEIVER_NOT_EXPORTED,
        )
    }

    override fun onDestroy() {
        unregisterReceiver(packagesChanged)
        workers.shutdown()
        super.onDestroy()
    }

    private val endpoint = object : Binder() {
        override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
            if (code != CALL && code != EXIT) return super.onTransact(code, data, reply, flags)
            check(Binder.getCallingUid() == Process.myUid())
            if (code == EXIT) {
                if (retiring) Process.killProcess(Process.myPid())
                return true
            }
            val peer = data.readFileDescriptor() ?: return false
            workers.execute {
                peer.use {
                    runCatching {
                        val socket = Channel(peer.fileDescriptor)
                        val op = socket.receive()
                        val args = JSObject(socket.receive())
                        val result = if (op == "select") gate.write {
                            check(!retiring)
                            val source = args.getString("value")
                            val packages = KernelPackages(applicationContext)
                            require(source == KernelPolicy.BUNDLED || (source == packages.id && packages.installed() != null))
                            val stop = NativeVpnPolicy.parseStopReceipt(ZNetVpnService.requestStop(applicationContext)).getOrThrow()
                            check(KernelPolicy.canSwitch(stop))
                            KernelLoader.select(source)
                            retiring = true
                            // Never strand a retired VM if the requesting activity went away.
                            Handler(Looper.getMainLooper()).postDelayed({ Process.killProcess(Process.myPid()) }, 3000)
                            """{"ok":true}"""
                        } else gate.read {
                            check(!retiring)
                            dispatch(op, args)
                        }
                        socket.send(result)
                    }.onFailure { android.util.Log.w("ZNetKernel", "IPC failed: ${it.javaClass.simpleName}") }
                }
            }
            return true
        }
    }
    override fun onBind(intent: Intent): IBinder = endpoint

    private fun dispatch(op: String, args: JSObject): String = when (op) {
        "status" -> KernelLoader.status().toString()
        "version" -> KernelLoader.status().put("available", NativeVpnRuntime.isLoaded()).toString()
        "snapshot" -> ZNetVpnService.snapshotJson(this).toString()
        "proxy" -> startReceipt(ZNetVpnService.requestStartProxy(this, parseVpnStartArgs(args)))
        "http" -> startReceipt(ZNetVpnService.requestEnableSystemProxy(this, parseVpnStartArgs(args)))
        "tun" -> startReceipt(ZNetVpnService.requestStart(this, parseVpnStartArgs(args)))
        "disable" -> ZNetVpnService.requestDisableSystemProxy(this)
        "detach" -> ZNetVpnService.requestDetachTun(this)
        "stop" -> if (args.length() == 0) ZNetVpnService.requestStop(this)
            else ZNetVpnService.requestStopExpected(args.getString("expectedCoreInstanceId"), args.getString("expectedConfigRevision"))
        "query" -> response(NativeVpnRuntime.safeQuery(args.getString("requestJson")))
        "command" -> response(NativeVpnRuntime.safeCommand(args.getString("requestJson")))
        "probeStart" -> NativeVpnRuntime.safeProbeStart(this, args.getString("profileId").trim(), args.getString("configJson"))
        "probeCommand" -> response(NativeVpnRuntime.safeProbeCommand(args.getString("method"), args.getString("paramsJson")))
        "probeStop" -> NativeVpnRuntime.safeProbeStop()
        "fetchStart" -> NativeVpnRuntime.safeFetchStart(this, args.getString("profileId").trim(),
            args.getString("configJson"), args.optInt("ttlSeconds", NativeVpnPolicy.DEFAULT_FETCH_TTL_SECONDS))
        "fetchStop" -> NativeVpnRuntime.safeFetchStop(args.getString("instance").trim())
        else -> error("invalid-operation")
    }

    private fun response(value: String) = JSONObject().put("responseJson", value).toString()

    private fun startReceipt(outcome: ZNetVpnService.StartOutcome): String =
        (outcome.rawReceipt?.let { JSONObject(it) } ?: JSONObject()).apply {
            put("ok", outcome.ok)
            outcome.reason?.let { put("reason", it) }
            outcome.message?.let { put("message", it) }
            outcome.failureStage?.let { put("failureStage", NativeVpnPolicy.sanitizeFailureStage(it)) }
            outcome.failureStageMs?.takeIf { it in 0..86_400_000L }?.let { put("failureStageMs", it) }
        }.toString()
}
