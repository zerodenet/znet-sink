package org.zerodenet.znetsink.nativeio

import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.FileProvider
import app.tauri.plugin.JSObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.DigestOutputStream
import java.security.MessageDigest

internal object KernelUpdates {
    @Synchronized fun install(activity: Activity, args: JSObject): JSObject {
        val pm = activity.packageManager
        if (Build.VERSION.SDK_INT >= 26 && !pm.canRequestPackageInstalls()) {
            activity.startActivity(Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${activity.packageName}")))
            return JSObject("""{"installer":"permission"}""")
        }
        val sha = args.getString("sha256")
        val size = args.getLong("size")
        val version = args.getString("version")
        var url = args.getString("url")
        require(url.startsWith("https://github.com/zerodenet/core/releases/download/"))
        require(NativeAppUpdatePolicy.digest(sha) && size in 1..NativeAppUpdatePolicy.MAX_BYTES)
        check(NativeAppUpdates.hasSpace(activity, size))
        val root = File(activity.cacheDir, "kernel-packages").apply { mkdirs() }
        root.listFiles()?.filter { it.lastModified() < System.currentTimeMillis() - NativeAppUpdatePolicy.MAX_AGE_MS }
            ?.forEach { it.delete() }
        val file = File.createTempFile("plugin-", ".apk", root)
        try {
            repeat(5) {
                check(NativeAppUpdatePolicy.redirect(url))
                val http = URL(url).openConnection() as HttpURLConnection
                try {
                    http.instanceFollowRedirects = false
                    http.connectTimeout = 15000
                    http.readTimeout = 30000
                    http.setRequestProperty("Accept-Encoding", "identity")
                    if (http.responseCode in setOf(301, 302, 303, 307, 308)) {
                        url = URL(URL(url), requireNotNull(http.getHeaderField("Location"))).toString()
                        return@repeat
                    }
                    check(http.responseCode == 200)
                    val digest = MessageDigest.getInstance("SHA-256")
                    val start = System.nanoTime()
                    http.inputStream.use { input ->
                        DigestOutputStream(file.outputStream(), digest).use { out ->
                            NativeAppUpdatePolicy.transfer(input, out, size, {}, {}, { System.nanoTime() - start })
                        }
                    }
                    check(NativeAppUpdates.hex(digest.digest()) == sha)
                    KernelPackages(activity).verifyArchive(file, version)
                    check(!activity.isFinishing && !activity.isDestroyed)
                    val uri = FileProvider.getUriForFile(activity, "${activity.packageName}.fileprovider", file)
                    activity.startActivity(Intent(Intent.ACTION_VIEW).apply {
                        setDataAndType(uri, "application/vnd.android.package-archive")
                        addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                    })
                    return JSObject("""{"installer":"opened"}""")
                } finally { http.disconnect() }
            }
            error("too-many-redirects")
        } catch (error: Exception) {
            file.delete()
            throw error
        }
    }
}
