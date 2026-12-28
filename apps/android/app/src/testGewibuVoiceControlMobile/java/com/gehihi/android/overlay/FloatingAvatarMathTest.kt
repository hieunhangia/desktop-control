package com.gehihi.android.overlay

import com.gehihi.android.avatar.AvatarScalePreset
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import kotlin.math.abs

class FloatingAvatarMathTest {

    @Test
    fun oneXAdaptsToThirtyPercentOfPortraitWidthAndKeepsAspectAcrossPresets() {
        val (w1, h1) = FloatingAvatarMath.computeOverlaySize(
            preset = AvatarScalePreset.ONE_X,
            screenWidthPx = 1080,
            screenHeightPx = 2400,
            insetLeft = 0,
            insetTop = 0,
            insetRight = 0,
            insetBottom = 0,
            density = 3f
        )
        assertEquals(324, w1)
        assertEquals(399, h1)

        val (wHalf, hHalf) = FloatingAvatarMath.computeOverlaySize(
            preset = AvatarScalePreset.HALF,
            screenWidthPx = 1080,
            screenHeightPx = 2400,
            insetLeft = 0,
            insetTop = 0,
            insetRight = 0,
            insetBottom = 0,
            density = 3f
        )
        assertTrue(
            "Expected 0.5x width >= 252 (84dp * 3), got $wHalf",
            wHalf >= (FloatingAvatarMath.MIN_OVERLAY_WIDTH_DP * 3f).toInt()
        )
        assertTrue("Expected 0.5x width ($wHalf) < 1x width ($w1)", wHalf < w1)
        assertTrue(
            "Aspect drift for 0.5x: ($wHalf x $hHalf)",
            abs(
                wHalf.toFloat() / hHalf.toFloat() -
                    (FloatingAvatarMath.AVATAR_ASPECT_WIDTH / FloatingAvatarMath.AVATAR_ASPECT_HEIGHT)
            ) < 0.01f
        )

        val expectedRatio = FloatingAvatarMath.AVATAR_ASPECT_WIDTH / FloatingAvatarMath.AVATAR_ASPECT_HEIGHT
        for (preset in AvatarScalePreset.entries) {
            val (w, h) = FloatingAvatarMath.computeOverlaySize(
                preset = preset,
                screenWidthPx = 1080,
                screenHeightPx = 2400,
                insetLeft = 0,
                insetTop = 0,
                insetRight = 0,
                insetBottom = 0,
                density = 3f
            )
            val actualRatio = w.toFloat() / h.toFloat()
            assertTrue(
                "Aspect drift for ${preset.key}: expected=$expectedRatio actual=$actualRatio ($w x $h)",
                abs(actualRatio - expectedRatio) < 0.01f
            )
        }
    }

    @Test
    fun landscapeBasesOneXOnShorterSafeSide() {
        val (w, h) = FloatingAvatarMath.computeOverlaySize(
            preset = AvatarScalePreset.ONE_X,
            screenWidthPx = 2400,
            screenHeightPx = 1080,
            insetLeft = 0,
            insetTop = 0,
            insetRight = 0,
            insetBottom = 0,
            density = 3f
        )
        assertEquals(324, w)
        assertEquals(399, h)
    }

    @Test
    fun smallScreenClampsTwoXWithinSafeBoundsPreservingAspect() {
        val (w, h) = FloatingAvatarMath.computeOverlaySize(
            preset = AvatarScalePreset.TWO_X,
            screenWidthPx = 420,
            screenHeightPx = 360,
            insetLeft = 10,
            insetTop = 20,
            insetRight = 10,
            insetBottom = 20,
            density = 2f
        )
        val safeW = 420 - 10 - 10
        val safeH = 360 - 20 - 20
        assertTrue("width $w exceeds safeW $safeW", w <= safeW)
        assertTrue("height $h exceeds safeH $safeH", h <= safeH)
        val expectedRatio = FloatingAvatarMath.AVATAR_ASPECT_WIDTH / FloatingAvatarMath.AVATAR_ASPECT_HEIGHT
        assertTrue(abs(w.toFloat() / h.toFloat() - expectedRatio) < 0.01f)
    }

    @Test
    fun computeResizedPositionAnchorsToNearestEdgesAndClamps() {
        // Right/bottom docked -> preserve right and bottom edges.
        val (rx, ry) = FloatingAvatarMath.computeResizedPosition(
            currentX = 720,
            currentY = 1800,
            oldWidth = 300,
            oldHeight = 360,
            newWidth = 400,
            newHeight = 480,
            screenWidth = 1080,
            screenHeight = 2400,
            insetLeft = 0,
            insetTop = 80,
            insetRight = 0,
            insetBottom = 60
        )
        assertEquals(720 + 300 - 400, rx)
        assertEquals(1800 + 360 - 480, ry)

        // Left/top docked -> preserve left and top edges.
        val (lx, ly) = FloatingAvatarMath.computeResizedPosition(
            currentX = 24,
            currentY = 120,
            oldWidth = 300,
            oldHeight = 360,
            newWidth = 400,
            newHeight = 480,
            screenWidth = 1080,
            screenHeight = 2400,
            insetLeft = 0,
            insetTop = 80,
            insetRight = 0,
            insetBottom = 60
        )
        assertEquals(24, lx)
        assertEquals(120, ly)

        // Out-of-bounds clamp.
        val (cx, cy) = FloatingAvatarMath.computeResizedPosition(
            currentX = 950,
            currentY = 2200,
            oldWidth = 200,
            oldHeight = 200,
            newWidth = 500,
            newHeight = 600,
            screenWidth = 1080,
            screenHeight = 2400,
            insetLeft = 20,
            insetTop = 80,
            insetRight = 30,
            insetBottom = 60
        )
        assertTrue(cx in 20..(1080 - 500 - 30))
        assertTrue(cy in 80..(2400 - 600 - 60))
    }

    @Test
    fun computeInitialPositionRespectsTopRightSafeBounds() {
        val (x, y) = FloatingAvatarMath.computeInitialPosition(
            overlayWidth = 324,
            overlayHeight = 399,
            screenWidth = 1080,
            screenHeight = 2400,
            insetLeft = 24,
            insetTop = 100,
            insetRight = 36,
            insetBottom = 90,
            density = 3f
        )
        assertEquals(1080 - 36 - 324 - 36, x)
        assertTrue(x >= 24 && x + 324 <= 1080 - 36)
        assertTrue(y >= 100 && y + 399 <= 2400 - 90)
    }
}
