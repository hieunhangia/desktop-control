package com.gehihiwibu.android.overlay

import org.junit.Assert.assertEquals
import org.junit.Test

class TapIndicatorMathTest {

    @Test
    fun computeOverlayOrigin_centersIndicatorOnNormalizedPoint() {
        val (cx, cy) = TapIndicatorMath.computeOverlayOrigin(
            normalizedX = 0.5,
            normalizedY = 0.5,
            screenWidth = 1080,
            screenHeight = 2400,
            indicatorSizePx = 72
        )
        assertEquals(540 - 36, cx)
        assertEquals(1200 - 36, cy)
    }

    @Test
    fun computeOverlayOrigin_handlesCornersAndClamping() {
        val (minX, minY) = TapIndicatorMath.computeOverlayOrigin(
            normalizedX = -0.2,
            normalizedY = 0.0,
            screenWidth = 1000,
            screenHeight = 2000,
            indicatorSizePx = 60
        )
        assertEquals(-30, minX)
        assertEquals(-30, minY)

        val (maxX, maxY) = TapIndicatorMath.computeOverlayOrigin(
            normalizedX = 1.0,
            normalizedY = 1.5,
            screenWidth = 1000,
            screenHeight = 2000,
            indicatorSizePx = 60
        )
        assertEquals(999 - 30, maxX)
        assertEquals(1999 - 30, maxY)
    }
}
