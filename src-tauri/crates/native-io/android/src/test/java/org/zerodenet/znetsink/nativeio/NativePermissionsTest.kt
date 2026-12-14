package org.zerodenet.znetsink.nativeio

import android.Manifest
import android.os.Build
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class NativePermissionsTest {
    @Test
    fun resolvesOnlyWhitelistedRuntimePermissionsAndSettingsTargets() {
        val camera = NativePermissionPolicy.resolve("camera")
        assertNotNull(camera)
        assertEquals(Manifest.permission.CAMERA, camera!!.manifestPermission)

        val notifications = NativePermissionPolicy.resolve("NOTIFICATIONS")
        assertNotNull(notifications)
        assertEquals("android.permission.POST_NOTIFICATIONS", notifications!!.manifestPermission)
        assertEquals(Build.VERSION_CODES.TIRAMISU, notifications.minRuntimeSdk)

        assertNull(NativePermissionPolicy.resolve("storage"))
        assertNull(NativePermissionPolicy.resolve("location"))
        assertNull(NativePermissionPolicy.resolve(""))
        assertNull(NativePermissionPolicy.resolve(null))

        assertEquals(NativePermissionPolicy.TARGET_APP_DETAILS, NativePermissionPolicy.resolveSettingsTarget(null))
        assertEquals(NativePermissionPolicy.TARGET_APP_DETAILS, NativePermissionPolicy.resolveSettingsTarget("app_details"))
        assertEquals(NativePermissionPolicy.TARGET_NOTIFICATIONS, NativePermissionPolicy.resolveSettingsTarget("notifications"))
        assertEquals(NativePermissionPolicy.TARGET_UNKNOWN_SOURCES, NativePermissionPolicy.resolveSettingsTarget("unknown_sources"))
        assertNull(NativePermissionPolicy.resolveSettingsTarget("developer_options"))
    }

    @Test
    fun checkStateMachineTransitionsPromptDeniedPermanentlyDeniedAndGranted() {
        val camera = NativePermissionPolicy.resolve("camera")!!

        // Never asked yet -> prompt (must trigger system dialog, never claim denied upfront)
        val initial = NativePermissionPolicy.evaluateCheck(
            spec = camera,
            sdkInt = 35,
            isRuntimeGranted = false,
            shouldShowRationale = false,
            hasRequestedBefore = false,
        )
        assertEquals(NativePermissionPolicy.STATUS_PROMPT, initial.status)
        assertTrue(initial.canAskAgain)

        // Denied once (rationale true) -> denied (can ask again)
        val deniedOnce = NativePermissionPolicy.evaluateCheck(
            spec = camera,
            sdkInt = 35,
            isRuntimeGranted = false,
            shouldShowRationale = true,
            hasRequestedBefore = true,
        )
        assertEquals(NativePermissionPolicy.STATUS_DENIED, deniedOnce.status)
        assertTrue(deniedOnce.canAskAgain)

        // Denied permanently (requested before + rationale false) -> permanently_denied
        val permanent = NativePermissionPolicy.evaluateCheck(
            spec = camera,
            sdkInt = 35,
            isRuntimeGranted = false,
            shouldShowRationale = false,
            hasRequestedBefore = true,
        )
        assertEquals(NativePermissionPolicy.STATUS_PERMANENTLY_DENIED, permanent.status)
        assertFalse(permanent.canAskAgain)

        // Granted -> granted
        val granted = NativePermissionPolicy.evaluateCheck(
            spec = camera,
            sdkInt = 35,
            isRuntimeGranted = true,
            shouldShowRationale = false,
            hasRequestedBefore = true,
        )
        assertEquals(NativePermissionPolicy.STATUS_GRANTED, granted.status)
        assertFalse(granted.canAskAgain)
    }

    @Test
    fun afterRequestStateMachineCoversGrantedDeniedAndPermanentlyDenied() {
        val camera = NativePermissionPolicy.resolve("camera")!!

        val granted = NativePermissionPolicy.evaluateAfterRequest(
            spec = camera,
            granted = true,
            shouldShowRationale = false,
        )
        assertEquals(NativePermissionPolicy.STATUS_GRANTED, granted.status)
        assertFalse(granted.canAskAgain)

        val denied = NativePermissionPolicy.evaluateAfterRequest(
            spec = camera,
            granted = false,
            shouldShowRationale = true,
        )
        assertEquals(NativePermissionPolicy.STATUS_DENIED, denied.status)
        assertTrue(denied.canAskAgain)

        val permanentlyDenied = NativePermissionPolicy.evaluateAfterRequest(
            spec = camera,
            granted = false,
            shouldShowRationale = false,
        )
        assertEquals(NativePermissionPolicy.STATUS_PERMANENTLY_DENIED, permanentlyDenied.status)
        assertFalse(permanentlyDenied.canAskAgain)
    }

    @Test
    fun notificationsPermissionRespectsApi33BoundaryAndSystemToggle() {
        val notifications = NativePermissionPolicy.resolve("notifications")!!

        // Android 12 (API 32) enabled -> granted without runtime prompt
        val api32Enabled = NativePermissionPolicy.evaluateCheck(
            spec = notifications,
            sdkInt = 32,
            isRuntimeGranted = false,
            shouldShowRationale = false,
            hasRequestedBefore = false,
            notificationsEnabled = true,
        )
        assertEquals(NativePermissionPolicy.STATUS_GRANTED, api32Enabled.status)

        // Android 12 (API 32) manually disabled in system settings -> permanently_denied (guide to settings)
        val api32Disabled = NativePermissionPolicy.evaluateCheck(
            spec = notifications,
            sdkInt = 32,
            isRuntimeGranted = false,
            shouldShowRationale = false,
            hasRequestedBefore = false,
            notificationsEnabled = false,
        )
        assertEquals(NativePermissionPolicy.STATUS_PERMANENTLY_DENIED, api32Disabled.status)
        assertEquals("notifications-disabled-in-settings", api32Disabled.reason)

        // Android 13+ (API 33) never requested -> prompt
        val api33Prompt = NativePermissionPolicy.evaluateCheck(
            spec = notifications,
            sdkInt = Build.VERSION_CODES.TIRAMISU,
            isRuntimeGranted = false,
            shouldShowRationale = false,
            hasRequestedBefore = false,
            notificationsEnabled = false,
        )
        assertEquals(NativePermissionPolicy.STATUS_PROMPT, api33Prompt.status)
        assertTrue(api33Prompt.canAskAgain)
    }
}
