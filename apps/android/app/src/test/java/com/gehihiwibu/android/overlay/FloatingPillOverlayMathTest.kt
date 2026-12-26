package com.gehihiwibu.android.overlay

import com.gehihiwibu.android.uniffi.AndroidNormalizedRect
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class FloatingPillOverlayMathTest {

    @Test
    fun computeNormalizedOverlayRect_normalizesAndClamps() {
        val rect = computeNormalizedOverlayRect(
            leftPx = 48,
            topPx = 336,
            widthPx = 540,
            heightPx = 120,
            screenWidthPx = 1080,
            screenHeightPx = 2400
        )
        assertNotNull(rect)
        assertEquals(48f / 1080f, rect!!.x, 1e-5f)
        assertEquals(336f / 2400f, rect.y, 1e-5f)
        assertEquals(540f / 1080f, rect.width, 1e-5f)
        assertEquals(120f / 2400f, rect.height, 1e-5f)

        val clamped = computeNormalizedOverlayRect(
            leftPx = -50,
            topPx = 2300,
            widthPx = 200,
            heightPx = 200,
            screenWidthPx = 1080,
            screenHeightPx = 2400
        )
        assertNotNull(clamped)
        assertEquals(0f, clamped!!.x, 1e-5f)
        assertEquals(2300f / 2400f, clamped.y, 1e-5f)
        assertEquals(150f / 1080f, clamped.width, 1e-5f)
        assertEquals(100f / 2400f, clamped.height, 1e-5f)
    }

    @Test
    fun computeNormalizedOverlayRect_rejectsInvalidOrOffscreenBounds() {
        assertNull(computeNormalizedOverlayRect(0, 0, 0, 100, 1080, 2400))
        assertNull(computeNormalizedOverlayRect(0, 0, 100, 0, 1080, 2400))
        assertNull(computeNormalizedOverlayRect(0, 0, 100, 100, 0, 2400))
        assertNull(computeNormalizedOverlayRect(0, 0, 100, 100, 1080, 0))
        assertNull(computeNormalizedOverlayRect(1200, 100, 100, 100, 1080, 2400))
        assertNull(computeNormalizedOverlayRect(100, 2500, 100, 100, 1080, 2400))
    }

    @Test
    fun overlayRectChangedSignificantly_respectsEpsilonAndNulls() {
        val base = AndroidNormalizedRect(x = 0.05f, y = 0.14f, width = 0.50f, height = 0.05f)

        assertFalse(overlayRectChangedSignificantly(null, null))
        assertTrue(overlayRectChangedSignificantly(null, base))
        assertTrue(overlayRectChangedSignificantly(base, null))

        val tiny = base.copy(x = base.x + 0.002f, y = base.y + 0.003f)
        assertFalse(overlayRectChangedSignificantly(base, tiny))

        assertTrue(overlayRectChangedSignificantly(base, base.copy(x = base.x + 0.005f)))
        assertTrue(overlayRectChangedSignificantly(base, base.copy(y = base.y + 0.005f)))
        assertTrue(overlayRectChangedSignificantly(base, base.copy(width = base.width + 0.005f)))
        assertTrue(overlayRectChangedSignificantly(base, base.copy(height = base.height + 0.005f)))
    }
}
