package org.zerodenet.znetsink.nativeio

import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import android.os.Build
import android.text.format.Formatter
import androidx.core.app.NotificationCompat
import org.json.JSONObject

/** A best-effort projection of the one durable download operation, never a job or permission owner. */
internal object NativeAppUpdateNotification {
    const val ID = 0x5a4e5502
    const val CHANNEL = "znet_app_update_download"

    // Called under NativeAppUpdates.lock, so cancelled/replaced operations cannot repost old progress.
    fun sync(context: Context, record: JSONObject?) {
        try {
            val manager = context.getSystemService(NotificationManager::class.java) ?: return
            val state = record?.optString("state")
            // This also covers a missing POST_NOTIFICATIONS grant on Android 13+.
            if (state !in NativeAppUpdates.downloadStates || !manager.areNotificationsEnabled()) {
                manager.cancel(ID)
                return
            }
            if (Build.VERSION.SDK_INT >= 26) {
                if (manager.getNotificationChannel(CHANNEL) == null) {
                    manager.createNotificationChannel(NotificationChannel(CHANNEL, "应用更新下载", NotificationManager.IMPORTANCE_LOW).apply {
                        description = "显示 ZNet Sink 更新包的下载进度"
                        setShowBadge(false)
                    })
                }
                if (manager.getNotificationChannel(CHANNEL)?.importance == NotificationManager.IMPORTANCE_NONE) {
                    manager.cancel(ID)
                    return
                }
            }

            // The journal's validated asset size is authoritative even if HTTP omits Content-Length.
            val total = record!!.optLong("size").takeIf { it in 1..NativeAppUpdatePolicy.MAX_BYTES }?.toInt() ?: 0
            val received = record.optLong("downloaded").coerceAtLeast(0)
            val amount = if (total > 0) {
                "${Formatter.formatShortFileSize(context, received)} / ${Formatter.formatShortFileSize(context, total.toLong())}"
            } else {
                Formatter.formatShortFileSize(context, received)
            }
            val notification = NotificationCompat.Builder(context, CHANNEL)
                .setSmallIcon(android.R.drawable.stat_sys_download)
                .setContentTitle("ZNet Sink 更新 ${record.optString("version")}")
                .setCategory(NotificationCompat.CATEGORY_PROGRESS)
                .setPriority(NotificationCompat.PRIORITY_LOW)
                .setOnlyAlertOnce(true)
                .setSilent(true)
                .setOngoing(true)
                .setShowWhen(false)
            when (state) {
                "queued" -> notification.setContentText("等待系统开始下载").setProgress(0, 0, true)
                "verifying" -> notification.setContentText("正在校验安装包").setProgress(0, 0, true)
                "downloading", "paused" -> notification
                    .setContentText(if (state == "paused") "下载已暂停 · $amount" else "正在下载 · $amount")
                    .setProgress(total, if (total > 0) received.coerceAtMost(total.toLong()).toInt() else 0, total == 0 && state == "downloading")
            }
            manager.notify(ID, notification.build())
        } catch (_: RuntimeException) {
            // Permission changes and notification-service failures never affect the download receipt.
        }
    }
}
