package org.zerodenet.znetsink.nativeio

import android.os.Build
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NativeClipboardTest {
    @Test
    fun returnsOkForSingleAndMultiItemClips() {
        val single = NativeClipboard.classifyClipItems(
            hasPrimaryClip = true,
            items = listOf("https://example.com/sub"),
            hasWindowFocus = true,
            sdkInt = 35,
        )
        assertEquals(NativeClipboard.STATUS_OK, single.status)
        assertEquals("https://example.com/sub", single.text)
        assertNull(single.reason)

        val multi = NativeClipboard.classifyClipItems(
            hasPrimaryClip = true,
            items = listOf("vless://node-1", null, "", "vmess://node-2"),
            hasWindowFocus = true,
            sdkInt = 36,
        )
        assertEquals(NativeClipboard.STATUS_OK, multi.status)
        assertEquals("vless://node-1\nvmess://node-2", multi.text)
        assertNull(multi.reason)
    }

    @Test
    fun returnsEmptyWhenClipboardHasNoTextWhileFocused() {
        for (items in listOf(null, emptyList(), listOf(null, "", "   \n\t  "))) {
            val outcome = NativeClipboard.classifyClipItems(
                hasPrimaryClip = items != null,
                items = items,
                hasWindowFocus = true,
                sdkInt = 34,
            )
            assertEquals(NativeClipboard.STATUS_EMPTY, outcome.status)
            assertEquals("", outcome.text)
            assertNull(outcome.reason)
        }
    }

    @Test
    fun reportsDeniedWhenUnfocusedOnAndroid10Through16AndEmptyOnOlderApis() {
        for (api in listOf(Build.VERSION_CODES.Q, 30, 33, 34, 35, 36)) {
            val denied = NativeClipboard.classifyClipItems(
                hasPrimaryClip = false,
                items = null,
                hasWindowFocus = false,
                sdkInt = api,
            )
            assertEquals(NativeClipboard.STATUS_DENIED, denied.status)
            assertEquals("", denied.text)
            assertEquals(NativeClipboard.REASON_WINDOW_NOT_FOCUSED, denied.reason)
        }

        val olderEmpty = NativeClipboard.classifyClipItems(
            hasPrimaryClip = false,
            items = null,
            hasWindowFocus = false,
            sdkInt = Build.VERSION_CODES.P,
        )
        assertEquals(NativeClipboard.STATUS_EMPTY, olderEmpty.status)
        assertEquals("", olderEmpty.text)
        assertNull(olderEmpty.reason)
    }

    @Test
    fun enforcesClipboardByteBudgetOnReadAndWrite() {
        val oversized = NativeClipboard.classifyClipItems(
            hasPrimaryClip = true,
            items = listOf("a".repeat(65)),
            hasWindowFocus = true,
            sdkInt = 35,
            maxBytes = 64,
        )
        assertEquals(NativeClipboard.STATUS_DENIED, oversized.status)
        assertEquals("", oversized.text)
        assertEquals(NativeClipboard.REASON_TOO_LARGE, oversized.reason)

        assertTrue(NativeClipboard.validateWritePayload("hello", maxBytes = 64).ok)
        assertTrue(NativeClipboard.validateWritePayload("", maxBytes = 64).ok)

        val badNull = NativeClipboard.validateWritePayload(null, maxBytes = 64)
        assertFalse(badNull.ok)
        assertEquals("invalid-clipboard-text", badNull.reason)

        val badTooLarge = NativeClipboard.validateWritePayload("中".repeat(22), maxBytes = 64)
        assertFalse(badTooLarge.ok)
        assertEquals(NativeClipboard.REASON_TOO_LARGE, badTooLarge.reason)
    }
}
