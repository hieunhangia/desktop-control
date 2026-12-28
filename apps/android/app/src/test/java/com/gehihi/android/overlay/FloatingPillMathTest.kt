package com.gehihi.android.overlay

import org.junit.Assert.assertEquals
import org.junit.Test

class FloatingPillMathTest {

    @Test
    fun clampToSafeBounds_keepsPositionInsideSafeInsets() {
        val result = FloatingPillMath.clampToSafeBounds(
            x = 120,
            y = 300,
            overlayWidth = 220,
            overlayHeight = 96,
            screenWidth = 1080,
            screenHeight = 2400,
            insetLeft = 0,
            insetTop = 100,
            insetRight = 0,
            insetBottom = 64
        )
        assertEquals(120 to 300, result)
    }

    @Test
    fun clampToSafeBounds_clampsTopLeftAndBottomRightToAvoidBarsAndCutout() {
        val topLeft = FloatingPillMath.clampToSafeBounds(
            x = -20,
            y = 10,
            overlayWidth = 220,
            overlayHeight = 96,
            screenWidth = 2400,
            screenHeight = 1080,
            insetLeft = 88,
            insetTop = 72,
            insetRight = 48,
            insetBottom = 60
        )
        assertEquals(88 to 72, topLeft)

        val bottomRight = FloatingPillMath.clampToSafeBounds(
            x = 2500,
            y = 1200,
            overlayWidth = 220,
            overlayHeight = 96,
            screenWidth = 2400,
            screenHeight = 1080,
            insetLeft = 88,
            insetTop = 72,
            insetRight = 48,
            insetBottom = 60
        )
        assertEquals((2400 - 220 - 48) to (1080 - 96 - 60), bottomRight)
    }

    @Test
    fun clampToSafeBounds_handlesOversizedOverlayWithoutInvertedRange() {
        val result = FloatingPillMath.clampToSafeBounds(
            x = 500,
            y = 500,
            overlayWidth = 1200,
            overlayHeight = 900,
            screenWidth = 1080,
            screenHeight = 800,
            insetLeft = 24,
            insetTop = 48,
            insetRight = 24,
            insetBottom = 48
        )
        assertEquals(24 to 48, result)
    }
}
