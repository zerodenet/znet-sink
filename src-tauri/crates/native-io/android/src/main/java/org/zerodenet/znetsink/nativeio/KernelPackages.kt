package org.zerodenet.znetsink.nativeio

import android.content.Context
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build
import android.os.Process
import org.json.JSONObject
import java.io.File
import java.security.MessageDigest

internal object KernelPolicy {
    const val LIB = "libznet_mobile_runtime.so"
    const val BUNDLED = "bundled"
    fun trusted(host: Set<String>, plugin: Set<String>) =
        host.isNotEmpty() && host == plugin && host.all { it.matches(Regex("[a-f0-9]{64}")) }

    fun compatible(expected: String, pkg: String, contract: Int, abi: String?, supported: List<String>) =
        expected == pkg && contract == 1 && abi != null && abi in supported

    fun canSwitch(stop: NativeVpnPolicy.StopReceipt) = stop.ok && stop.stopped && stop.error == null
}

@Suppress("DEPRECATION")
internal class KernelPackages(private val context: Context) {
    val debug = context.packageName.endsWith(".debug")
    val name = "org.zerodenet.znetsink.kernel" + if (debug) ".debug" else ""
    val id = "plugin:$name"
    private val pm = context.packageManager
    val abis = (if (Process.is64Bit()) Build.SUPPORTED_64_BIT_ABIS else Build.SUPPORTED_32_BIT_ABIS).toList()
    private val flags = PackageManager.GET_META_DATA or if (Build.VERSION.SDK_INT >= 28)
        PackageManager.GET_SIGNING_CERTIFICATES else PackageManager.GET_SIGNATURES

    private fun fingerprints(info: PackageInfo): Set<String> {
        val signers = if (Build.VERSION.SDK_INT >= 28) info.signingInfo?.apkContentsSigners else info.signatures
        return signers.orEmpty().map { signer ->
            MessageDigest.getInstance("SHA-256").digest(signer.toByteArray()).joinToString("") { "%02x".format(it) }
        }.toSet()
    }

    private fun verify(info: PackageInfo) {
        val app = requireNotNull(info.applicationInfo)
        val meta = requireNotNull(app.metaData)
        require(app.enabled && KernelPolicy.compatible(name, info.packageName,
            meta.getInt("znet.contract"), meta.getString("znet.abi"), abis))
        require(KernelPolicy.trusted(fingerprints(pm.getPackageInfo(context.packageName, flags)), fingerprints(info)))
        require(!info.versionName.isNullOrBlank() && !meta.getString("znet.build").isNullOrBlank())
    }

    fun verifyArchive(apk: File, version: String) {
        val info = requireNotNull(pm.getPackageArchiveInfo(apk.path, flags))
        verify(info)
        require(info.versionName == version && requireNotNull(info.applicationInfo).minSdkVersion <= Build.VERSION.SDK_INT)
        val abi = requireNotNull(info.applicationInfo?.metaData?.getString("znet.abi"))
        java.util.zip.ZipFile(apk).use {
            require(it.getEntry("lib/$abi/${KernelPolicy.LIB}") != null)
        }
    }

    data class Installed(val version: String, val build: String, val file: File)

    fun installed(): Installed? = try {
        val info = pm.getPackageInfo(name, flags)
        verify(info)
        val app = requireNotNull(info.applicationInfo)
        val dir = File(requireNotNull(app.nativeLibraryDir))
        val lib = File(dir, KernelPolicy.LIB)
        require(dir.isAbsolute && lib.canonicalFile == lib && lib.isFile && !lib.canWrite())
        Installed(requireNotNull(info.versionName), requireNotNull(app.metaData.getString("znet.build")), lib)
    } catch (_: PackageManager.NameNotFoundException) {
        null
    }
}

/** Only :vpn reads or writes this preference. Never bind a second JNI library in this VM. */
internal object KernelLoader {
    lateinit var context: Context
    private val prefs get() = context.getSharedPreferences("kernel-source", Context.MODE_PRIVATE)
    private val packages get() = KernelPackages(context)
    @Volatile private var loaded: KernelPackages.Installed? = null
    val pluginActive get() = loaded != null

    fun select(source: String, warning: String? = null) {
        require(source == KernelPolicy.BUNDLED || (source == packages.id && packages.installed() != null))
        check(prefs.edit().putString("source", source).putString("warning", warning).commit())
    }

    private fun mappedPath(): String? = File("/proc/self/maps").useLines { lines ->
        lines.firstOrNull { it.endsWith("/${KernelPolicy.LIB}") && it.contains("r-x") }
            ?.substringAfter(" /")?.let { "/$it" }
    }

    fun load() {
        if (prefs.getString("source", null) == packages.id) {
            // A crash during JNI initialization must not turn into a boot loop.
            select(KernelPolicy.BUNDLED, "插件不可用，已回退到内置内核")
            val candidate = runCatching { packages.installed() }.getOrNull()
            if (candidate != null && runCatching { System.load(candidate.file.path) }.isSuccess) {
                // Once mapped, even a bad JNI contract requires a completely new process.
                if (runCatching {
                        check(mappedPath() == candidate.file.path)
                        check(NativeVpnRuntime.nativeCoreVersion().removePrefix("v") == candidate.version.removePrefix("v"))
                        select(packages.id)
                    }.isFailure) {
                    Process.killProcess(Process.myPid())
                    error("kernel-contract")
                }
                loaded = candidate
                android.util.Log.i("ZNetKernel", "plugin ${candidate.build} ${candidate.file}")
                return
            }
        }
        System.loadLibrary("znet_mobile_runtime")
        android.util.Log.i("ZNetKernel", "bundled")
    }

    fun status(): JSONObject {
        val version = NativeVpnRuntime.safeCoreVersion()
        val installed = runCatching { packages.installed() }
        val source = if (pluginActive) packages.id else KernelPolicy.BUNDLED
        return JSONObject().apply {
            put("source", source)
            put("version", version)
            put("path", if (version == null) null else mappedPath() ?: "APK/lib/${KernelPolicy.LIB}")
            put("pid", Process.myPid())
            put("warning", if (installed.isFailure) "插件签名或兼容性校验失败" else prefs.getString("warning", null))
            installed.getOrNull()?.let {
                put("plugin", JSONObject().put("id", packages.id).put("version", it.version).put("build", it.build))
            }
        }
    }
}
