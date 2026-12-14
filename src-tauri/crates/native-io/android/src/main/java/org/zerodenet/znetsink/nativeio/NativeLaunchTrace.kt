package org.zerodenet.znetsink.nativeio

import android.os.Build
import android.os.Process
import android.os.SystemClock
import androidx.annotation.Keep
import org.json.JSONArray
import org.json.JSONObject

/**
 * Zero-I/O in-memory cold-start trace ring buffer anchored on `SystemClock.elapsedRealtimeNanos()`.
 * Never performs disk writes or synchronous file logging so timing measurements stay unperturbed.
 */
@Keep
object NativeLaunchTrace {
    private const val CAPACITY = 64

    data class Mark(
        val stage: String,
        val elapsedNs: Long,
    )

    private val lock = Any()
    private val ring = ArrayDeque<Mark>(CAPACITY)
    private var launchId: String = "launch-init"
    private var processStartElapsedNs: Long = 0L

    fun beginLaunch() {
        val nowNs = SystemClock.elapsedRealtimeNanos()
        val procStartNs = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            runCatching { Process.getStartElapsedRealtime() * 1_000_000L }.getOrDefault(nowNs)
        } else {
            nowNs
        }
        synchronized(lock) {
            ring.clear()
            launchId = "launch-${Process.myPid()}-$nowNs"
            processStartElapsedNs = procStartNs
            recordLocked("activity_on_create", nowNs)
        }
    }

    fun mark(stage: String) {
        val nowNs = SystemClock.elapsedRealtimeNanos()
        synchronized(lock) {
            if (ring.isEmpty() && processStartElapsedNs == 0L) {
                launchId = "launch-${Process.myPid()}-$nowNs"
                processStartElapsedNs = nowNs
            }
            recordLocked(stage, nowNs)
        }
    }

    private fun recordLocked(stage: String, elapsedNs: Long) {
        while (ring.size >= CAPACITY) {
            ring.removeFirst()
        }
        ring.addLast(Mark(stage = stage, elapsedNs = elapsedNs))
    }

    fun snapshotJson(): JSONObject {
        val nowNs = SystemClock.elapsedRealtimeNanos()
        val id: String
        val procStartNs: Long
        val marks: List<Mark>
        synchronized(lock) {
            id = launchId
            procStartNs = if (processStartElapsedNs > 0L) processStartElapsedNs else nowNs
            marks = ring.toList()
        }
        val marksArray = JSONArray()
        for (entry in marks) {
            marksArray.put(
                JSONObject()
                    .put("stage", entry.stage)
                    .put("elapsedNs", entry.elapsedNs),
            )
        }
        return JSONObject()
            .put("launchId", id)
            .put("processStartElapsedNs", procStartNs)
            .put("nowElapsedNs", nowNs)
            .put("marks", marksArray)
    }
}
