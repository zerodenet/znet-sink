package org.zerodenet.znetsink.nativeio

import android.os.Build
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class NativeSystemIntegrationTest {
    @Test
    fun lightThemeNavBarFallsBackToDarkBelowApi26() {
        val whiteNav = NativeSystemIntegration.DEFAULT_LIGHT_NAV_COLOR_INT
        val darkNav = NativeSystemIntegration.DEFAULT_DARK_NAV_COLOR_INT

        assertEquals(
            darkNav,
            NativeSystemIntegration.resolveEffectiveNavBarColor(
                dark = false,
                requestedNavColor = whiteNav,
                sdkInt = Build.VERSION_CODES.N, // API 24
            ),
        )
        assertEquals(
            darkNav,
            NativeSystemIntegration.resolveEffectiveNavBarColor(
                dark = false,
                requestedNavColor = whiteNav,
                sdkInt = Build.VERSION_CODES.N_MR1, // API 25
            ),
        )
    }

    @Test
    fun lightThemeNavBarPreservesRequestedColorFromApi26Upward() {
        val whiteNav = NativeSystemIntegration.DEFAULT_LIGHT_NAV_COLOR_INT

        for (api in listOf(Build.VERSION_CODES.O, Build.VERSION_CODES.Q, Build.VERSION_CODES.UPSIDE_DOWN_CAKE, 35)) {
            assertEquals(
                whiteNav,
                NativeSystemIntegration.resolveEffectiveNavBarColor(
                    dark = false,
                    requestedNavColor = whiteNav,
                    sdkInt = api,
                ),
            )
        }
    }

    @Test
    fun darkThemeNavBarAlwaysPreservesRequestedColor() {
        val darkNav = NativeSystemIntegration.DEFAULT_DARK_NAV_COLOR_INT
        val customDarkNav = 0xFF0A0A0C.toInt()

        for (api in listOf(Build.VERSION_CODES.N, Build.VERSION_CODES.N_MR1, Build.VERSION_CODES.O, 35)) {
            assertEquals(
                darkNav,
                NativeSystemIntegration.resolveEffectiveNavBarColor(
                    dark = true,
                    requestedNavColor = darkNav,
                    sdkInt = api,
                ),
            )
            assertEquals(
                customDarkNav,
                NativeSystemIntegration.resolveEffectiveNavBarColor(
                    dark = true,
                    requestedNavColor = customDarkNav,
                    sdkInt = api,
                ),
            )
        }
    }

    @Test
    fun hexBarColorValidationIsStrict() {
        assertTrue(NativeSystemIntegration.isValidHexBarColor("#FFFFFF"))
        assertTrue(NativeSystemIntegration.isValidHexBarColor("#151518"))
        assertTrue(NativeSystemIntegration.isValidHexBarColor("#f3efea"))
        assertFalse(NativeSystemIntegration.isValidHexBarColor("#FFF"))
        assertFalse(NativeSystemIntegration.isValidHexBarColor("FFFFFF"))
        assertFalse(NativeSystemIntegration.isValidHexBarColor("#151518FF"))
        assertFalse(NativeSystemIntegration.isValidHexBarColor("#GGGGGG"))
    }
}
