package org.zerodenet.znetsink.nativeio

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.os.Build
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Android native clipboard adapter backed by `ClipboardManager`.
 *
 * Isolates clipboard read/write logic from `NativeIoPlugin.kt` and keeps
 * pure classification/validation rules JVM-testable without Robolectric.
 */
object NativeClipboard {
    const val MAX_CLIPBOARD_BYTES: Int = 8 * 1024 * 1024

    const val STATUS_OK = "ok"
    const val STATUS_EMPTY = "empty"
    const val STATUS_DENIED = "denied"

    const val REASON_WINDOW_NOT_FOCUSED = "window-not-focused"
    const val REASON_ACCESS_DENIED = "clipboard-access-denied"
    const val REASON_READ_FAILED = "clipboard-read-failed"
    const val REASON_TOO_LARGE = "clipboard-too-large"
    const val REASON_WRITE_DENIED = "clipboard-write-denied"
    const val REASON_WRITE_FAILED = "clipboard-write-failed"
    const val REASON_UNAVAILABLE = "clipboard-unavailable"

    data class ReadOutcome(
        val status: String,
        val text: String,
        val reason: String? = null,
    )

    data class WriteValidation(
        val ok: Boolean,
        val reason: String? = null,
    )

    /**
     * Pure JVM-testable classification for Android 10–16 clipboard reads.
     *
     * Handles multi-item `ClipData`, empty/blank clips, byte budget bounds,
     * and Android 10+ background / unfocused window clipboard access restrictions.
     */
    internal fun classifyClipItems(
        hasPrimaryClip: Boolean,
        items: List<CharSequence?>?,
        hasWindowFocus: Boolean,
        sdkInt: Int = Build.VERSION.SDK_INT,
        maxBytes: Int = MAX_CLIPBOARD_BYTES,
    ): ReadOutcome {
        if (!hasPrimaryClip || items == null) {
            // On Android 10+ (API 29+), ClipboardManager hides primaryClip when the app
            // lacks window focus. Surface an explicit `denied` reason instead of falsely
            // claiming the clipboard is empty.
            if (sdkInt >= Build.VERSION_CODES.Q && !hasWindowFocus) {
                return ReadOutcome(
                    status = STATUS_DENIED,
                    text = "",
                    reason = REASON_WINDOW_NOT_FOCUSED,
                )
            }
            return ReadOutcome(status = STATUS_EMPTY, text = "")
        }

        if (items.isEmpty()) {
            return ReadOutcome(status = STATUS_EMPTY, text = "")
        }

        val combined = buildString {
            var first = true
            for (entry in items) {
                val part = entry?.toString().orEmpty()
                if (part.isEmpty()) continue
                if (!first) append('\n')
                append(part)
                first = false
            }
        }

        if (combined.isBlank()) {
            return ReadOutcome(status = STATUS_EMPTY, text = "")
        }

        if (combined.toByteArray(Charsets.UTF_8).size > maxBytes) {
            return ReadOutcome(
                status = STATUS_DENIED,
                text = "",
                reason = REASON_TOO_LARGE,
            )
        }

        return ReadOutcome(status = STATUS_OK, text = combined)
    }

    internal fun validateWritePayload(
        text: String?,
        maxBytes: Int = MAX_CLIPBOARD_BYTES,
    ): WriteValidation {
        if (text == null) {
            return WriteValidation(ok = false, reason = "invalid-clipboard-text")
        }
        if (text.toByteArray(Charsets.UTF_8).size > maxBytes) {
            return WriteValidation(ok = false, reason = REASON_TOO_LARGE)
        }
        return WriteValidation(ok = true)
    }

    internal fun ReadOutcome.toJsObject(): JSObject = JSObject().apply {
        put("status", status)
        put("text", text)
        if (reason != null) put("reason", reason)
    }

    fun readCommand(activity: Activity, destroyed: AtomicBoolean, invoke: Invoke) {
        if (invoke.getArgs().length() != 0 || destroyed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.resolve(
                ReadOutcome(
                    status = STATUS_DENIED,
                    text = "",
                    reason = REASON_UNAVAILABLE,
                ).toJsObject(),
            )
            return
        }

        activity.runOnUiThread {
            if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
                invoke.resolve(
                    ReadOutcome(
                        status = STATUS_DENIED,
                        text = "",
                        reason = REASON_UNAVAILABLE,
                    ).toJsObject(),
                )
                return@runOnUiThread
            }
            val outcome = readFromClipboardManager(activity)
            invoke.resolve(outcome.toJsObject())
        }
    }

    private fun readFromClipboardManager(activity: Activity): ReadOutcome {
        val manager = activity.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            ?: return ReadOutcome(
                status = STATUS_DENIED,
                text = "",
                reason = REASON_UNAVAILABLE,
            )

        return try {
            val hasFocus = activity.hasWindowFocus()
            val hasClip = manager.hasPrimaryClip()
            val clip: ClipData? = if (hasClip) manager.primaryClip else null
            if (clip == null) {
                return classifyClipItems(
                    hasPrimaryClip = false,
                    items = null,
                    hasWindowFocus = hasFocus,
                )
            }
            val appContext = activity.applicationContext
            val coercedItems = buildList(clip.itemCount) {
                for (index in 0 until clip.itemCount) {
                    val item = clip.getItemAt(index) ?: continue
                    val directText = item.text
                    val resolved = if (!directText.isNullOrEmpty()) {
                        directText
                    } else {
                        try {
                            item.coerceToText(appContext)
                        } catch (_: Exception) {
                            null
                        }
                    }
                    add(resolved)
                }
            }
            classifyClipItems(
                hasPrimaryClip = true,
                items = coercedItems,
                hasWindowFocus = hasFocus,
            )
        } catch (_: SecurityException) {
            ReadOutcome(
                status = STATUS_DENIED,
                text = "",
                reason = REASON_ACCESS_DENIED,
            )
        } catch (_: Exception) {
            ReadOutcome(
                status = STATUS_DENIED,
                text = "",
                reason = REASON_READ_FAILED,
            )
        }
    }

    fun writeCommand(activity: Activity, destroyed: AtomicBoolean, invoke: Invoke) {
        val raw = invoke.getArgs()
        val text = raw.opt("text") as? String
        if (raw.keys().asSequence().any { it != "text" } || text == null) {
            invoke.reject("invalid-clipboard-write-request")
            return
        }
        val validation = validateWritePayload(text)
        if (!validation.ok) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", validation.reason ?: REASON_WRITE_FAILED),
            )
            return
        }
        if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
            invoke.resolve(
                JSObject()
                    .put("ok", false)
                    .put("reason", REASON_UNAVAILABLE),
            )
            return
        }

        activity.runOnUiThread {
            if (destroyed.get() || activity.isFinishing || activity.isDestroyed) {
                invoke.resolve(
                    JSObject()
                        .put("ok", false)
                        .put("reason", REASON_UNAVAILABLE),
                )
                return@runOnUiThread
            }
            val manager = activity.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
            if (manager == null) {
                invoke.resolve(
                    JSObject()
                        .put("ok", false)
                        .put("reason", REASON_UNAVAILABLE),
                )
                return@runOnUiThread
            }
            try {
                manager.setPrimaryClip(ClipData.newPlainText("ZNet Sink", text))
                invoke.resolve(JSObject().put("ok", true))
            } catch (_: SecurityException) {
                invoke.resolve(
                    JSObject()
                        .put("ok", false)
                        .put("reason", REASON_WRITE_DENIED),
                )
            } catch (_: Exception) {
                invoke.resolve(
                    JSObject()
                        .put("ok", false)
                        .put("reason", REASON_WRITE_FAILED),
                )
            }
        }
    }
}
