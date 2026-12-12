package org.zerodenet.znetsink.nativeio

import android.app.Notification
import android.app.NotificationManager
import android.app.job.JobInfo
import android.app.job.JobScheduler
import android.content.ComponentName
import android.content.Context
import android.os.Build
import android.os.SystemClock
import androidx.test.ext.junit.runners.AndroidJUnit4
import androidx.test.platform.app.InstrumentationRegistry
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Assume.assumeTrue
import org.junit.Test
import org.junit.runner.RunWith
import java.io.File

/** Tests the real NotificationManager and journal with synthetic bytes; no network or install. */
@RunWith(AndroidJUnit4::class)
class NativeAppUpdateNotificationDeviceTest {
    private val context = InstrumentationRegistry.getInstrumentation().targetContext.createDeviceProtectedStorageContext()
    private val manager = context.getSystemService(NotificationManager::class.java)!!
    private val scheduler = context.getSystemService(JobScheduler::class.java)!!

    private fun withJournal(storage: Context = context, test: (JSONObject) -> Unit) {
        val dir = File(storage.noBackupFilesDir, "app-update")
        val journalFiles = listOf("operation.json", "operation.json.bak", "operation.json.new").map { File(dir, it) }
        assumeTrue(journalFiles.none { it.exists() } && scheduler.getPendingJob(NativeAppUpdates.JOB_ID) == null)
        val record = JSONObject().put("schema", 1).put("operationId", "e2695293-5580-4eec-9437-a1e6b2621111")
            .put("sha256", "a".repeat(64)).put("assetName", "app-universal.apk").put("version", "1.1.0")
            .put("assetUrl", "https://github.com/zerodenet/znet-sink/releases/download/v1.1.0/app-universal.apk")
            .put("createdAt", System.currentTimeMillis()).put("attempts", 1).put("seen", JSONArray())
            .put("size", 128_000_000).put("downloaded", 0).put("state", "queued")
        try { test(record) } finally {
            synchronized(NativeAppUpdates.lock) {
                scheduler.cancel(NativeAppUpdates.JOB_ID)
                NativeAppUpdateNotification.sync(context, null)
                journalFiles.forEach { it.delete() }
            }
        }
    }

    private fun waitFor(assertion: () -> Unit) {
        val deadline = SystemClock.elapsedRealtime() + 4_000
        while (true) {
            try { assertion(); return } catch (error: AssertionError) {
                if (SystemClock.elapsedRealtime() >= deadline) throw error
                SystemClock.sleep(50)
            }
        }
    }

    private fun progress(indeterminate: Boolean, received: Int = 0, total: Int = 0, label: String) = waitFor {
        val entries = manager.activeNotifications.filter { it.id == NativeAppUpdateNotification.ID }
        assertEquals(1, entries.size)
        val notification = entries.single().notification
        if (Build.VERSION.SDK_INT >= 26) assertEquals(NativeAppUpdateNotification.CHANNEL, notification.channelId)
        assertTrue(notification.flags and Notification.FLAG_ONLY_ALERT_ONCE != 0)
        assertTrue(notification.extras.getCharSequence(Notification.EXTRA_TEXT).toString().contains(label))
        assertEquals(indeterminate, notification.extras.getBoolean(Notification.EXTRA_PROGRESS_INDETERMINATE))
        assertEquals(received, notification.extras.getInt(Notification.EXTRA_PROGRESS))
        assertEquals(total, notification.extras.getInt(Notification.EXTRA_PROGRESS_MAX))
    }

    private fun absent() = waitFor { assertTrue(manager.activeNotifications.none { it.id == NativeAppUpdateNotification.ID }) }

    // Pass -e updateNotifications allowed/denied to require the desired OS permission state.
    // With no argument (other instrumented jobs), run the branch enabled by the test device.
    private fun expectNotifications(allowed: Boolean) {
        val expected = InstrumentationRegistry.getArguments().getString("updateNotifications")
        if (expected == if (allowed) "allowed" else "denied") assertEquals(allowed, manager.areNotificationsEnabled())
        assumeTrue(manager.areNotificationsEnabled() == allowed)
    }

    @Test fun followsJournalAndRestoresOnlyLiveJobs() = synchronized(NativeAppUpdates.lock) {
        expectNotifications(true)
        withJournal { record ->
            NativeAppUpdates.save(context, record)
            progress(true, label = "等待系统开始下载")
            // The real owner always knows the catalog size. Exercise the presentation fallback separately.
            val unknown = JSONObject(record.toString()).put("state", "downloading").put("downloaded", 42)
            unknown.remove("size")
            NativeAppUpdateNotification.sync(context, unknown)
            progress(true, label = "正在下载")
            NativeAppUpdates.save(context, record.put("state", "downloading").put("downloaded", 12_345_678))
            progress(false, 12_345_678, 128_000_000, "正在下载")
            NativeAppUpdates.save(context, record.put("state", "paused"))
            progress(false, 12_345_678, 128_000_000, "下载已暂停")
            NativeAppUpdates.save(context, record.put("state", "downloading").put("downloaded", 0))
            progress(false, 0, 128_000_000, "正在下载")
            NativeAppUpdates.save(context, record.put("state", "verifying").put("downloaded", 128_000_000))
            progress(true, label = "正在校验安装包")
            NativeAppUpdates.save(context, record.put("state", "ready"))
            absent()

            for (terminal in listOf("failed", "cancelled")) {
                NativeAppUpdates.save(context, record.put("state", "queued").put("downloaded", 0))
                progress(true, label = "等待系统开始下载")
                NativeAppUpdates.save(context, record.put("state", terminal))
                absent()
            }

            val pending = JobInfo.Builder(NativeAppUpdates.JOB_ID, ComponentName(context, NativeAppUpdateDownloadJob::class.java))
                .setMinimumLatency(60 * 60 * 1000).build() // Never execute; just model a persisted job on resume.
            assertEquals(JobScheduler.RESULT_SUCCESS, scheduler.schedule(pending))
            NativeAppUpdates.save(context, record.put("state", "paused").put("downloaded", 123))
            progress(false, 123, 128_000_000, "下载已暂停")
            manager.cancel(NativeAppUpdateNotification.ID)
            absent()
            NativeAppUpdates.reconcile(context, refreshNotification = true)
            progress(false, 123, 128_000_000, "下载已暂停")
            scheduler.cancel(NativeAppUpdates.JOB_ID)
            NativeAppUpdates.reconcile(context, refreshNotification = true)
            absent()
            assertEquals("os-download-job-missing", NativeAppUpdates.load(context)?.optString("reason"))
        }
    }

    @Test fun disabledNotificationsDoNotChangeDownloadReceipt() = synchronized(NativeAppUpdates.lock) {
        expectNotifications(false)
        withJournal { record ->
            NativeAppUpdates.save(context, record)
            NativeAppUpdates.save(context, record.put("state", "downloading").put("downloaded", 512))
            absent()
            val receipt = NativeAppUpdates.load(context)!!
            assertEquals("downloading", receipt.getString("state"))
            assertEquals(512L, receipt.getLong("downloaded"))
            assertEquals(record.getString("operationId"), receipt.getString("operationId"))
            NativeAppUpdates.save(context, record.put("state", "cancelled"))
            absent()
            assertEquals("cancelled", NativeAppUpdates.load(context)?.optString("state"))
        }
    }

    @Test fun jobServiceClearsExpiredProgressWithoutActivityOrNetwork() {
        val instrumentation = InstrumentationRegistry.getInstrumentation()
        val storage = instrumentation.targetContext
        // A real JobService opens credential-protected storage. Only use a self-instrumented test APK.
        assumeTrue(storage.packageName.endsWith(".test") && instrumentation.context.packageName == storage.packageName)
        withJournal(storage) { record ->
            synchronized(NativeAppUpdates.lock) {
                record.put("createdAt", System.currentTimeMillis() - NativeAppUpdatePolicy.MAX_AGE_MS - 60_000)
                NativeAppUpdates.save(storage, record)
                if (manager.areNotificationsEnabled()) progress(true, label = "等待系统开始下载") else absent()
                val job = JobInfo.Builder(NativeAppUpdates.JOB_ID, ComponentName(storage, NativeAppUpdateDownloadJob::class.java))
                    .setOverrideDeadline(500L).build()
                assertEquals(JobScheduler.RESULT_SUCCESS, scheduler.schedule(job))
            }
            waitFor {
                val receipt = synchronized(NativeAppUpdates.lock) { NativeAppUpdates.load(storage) }
                assertEquals("failed", receipt?.optString("state"))
                assertEquals("download-intent-expired", receipt?.optString("reason"))
                assertEquals("0", receipt?.optString("downloaded"))
            }
            absent()
        }
    }
}
