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

    @Test
    fun computeCollapsedPosition_verticallyCentersDotAndPreservesX() {
        val result = FloatingPillMath.computeCollapsedPosition(
            expandedX = 120,
            expandedY = 300,
            expandedHeight = 120,
            collapsedSize = 80,
            screenWidth = 1080,
            screenHeight = 2400,
            insetLeft = 0,
            insetTop = 100,
            insetRight = 0,
            insetBottom = 64
        )
        assertEquals(120 to 320, result)
    }

    @Test
    fun computeCollapsedPosition_clampsNearScreenEdgesAndInsets() {
        val nearTopLeft = FloatingPillMath.computeCollapsedPosition(
            expandedX = 10,
            expandedY = 80,
            expandedHeight = 40,
            collapsedSize = 100,
            screenWidth = 1080,
            screenHeight = 2400,
            insetLeft = 32,
            insetTop = 72,
            insetRight = 24,
            insetBottom = 64
        )
        assertEquals(32 to 72, nearTopLeft)

        val nearBottomRight = FloatingPillMath.computeCollapsedPosition(
            expandedX = 1040,
            expandedY = 2320,
            expandedHeight = 120,
            collapsedSize = 100,
            screenWidth = 1080,
            screenHeight = 2400,
            insetLeft = 32,
            insetTop = 72,
            insetRight = 24,
            insetBottom = 64
        )
        assertEquals((1080 - 100 - 24) to (2400 - 100 - 64), nearBottomRight)
    }

    @Test
    fun resolveExpandTargetPosition_restoresSavedPositionWhenNotDragged() {
        val result = FloatingPillMath.resolveExpandTargetPosition(
            currentX = 64,
            currentY = 320,
            savedExpandedPos = 64 to 300,
            draggedWhileCollapsed = false
        )
        assertEquals(64 to 300, result)
    }

    @Test
    fun resolveExpandTargetPosition_usesCurrentPositionWhenDraggedOrSavedIsNull() {
        val dragged = FloatingPillMath.resolveExpandTargetPosition(
            currentX = 820,
            currentY = 1400,
            savedExpandedPos = 64 to 300,
            draggedWhileCollapsed = true
        )
        assertEquals(820 to 1400, dragged)

        val noSaved = FloatingPillMath.resolveExpandTargetPosition(
            currentX = 500,
            currentY = 900,
            savedExpandedPos = null,
            draggedWhileCollapsed = false
        )
        assertEquals(500 to 900, noSaved)
    }
}
