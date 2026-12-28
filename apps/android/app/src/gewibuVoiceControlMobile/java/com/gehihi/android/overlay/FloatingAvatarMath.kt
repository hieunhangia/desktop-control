package com.gehihi.android.overlay

import com.gehihi.android.avatar.AvatarScalePreset
import kotlin.math.roundToInt

internal object FloatingAvatarMath {
    const val AVATAR_ASPECT_WIDTH = 260f
    const val AVATAR_ASPECT_HEIGHT = 320f
    const val BASE_WIDTH_SCREEN_RATIO = 0.30f
    const val SAFE_MARGIN_DP = 12f
    const val MIN_OVERLAY_WIDTH_DP = 84f

    fun computeOverlaySize(
        preset: AvatarScalePreset,
        screenWidthPx: Int,
        screenHeightPx: Int,
        insetLeft: Int,
        insetTop: Int,
        insetRight: Int,
        insetBottom: Int,
        density: Float
    ): Pair<Int, Int> {
        val safeDensity = if (density.isFinite() && density > 0f) density else 1f
        val safeW = (screenWidthPx - insetLeft - insetRight).coerceAtLeast(1)
        val safeH = (screenHeightPx - insetTop - insetBottom).coerceAtLeast(1)
        val baseWidth1x = (minOf(safeW, safeH) * BASE_WIDTH_SCREEN_RATIO).roundToInt().coerceAtLeast(1)
        val desiredW = (baseWidth1x * preset.multiplier).roundToInt()

        val marginPx = (SAFE_MARGIN_DP * safeDensity).roundToInt()
        val maxW = (safeW - marginPx).coerceAtLeast(1)
        val maxH = (safeH - marginPx).coerceAtLeast(1)
        val maxWByH = (maxH * (AVATAR_ASPECT_WIDTH / AVATAR_ASPECT_HEIGHT)).roundToInt().coerceAtLeast(1)
        val effectiveMaxW = minOf(maxW, maxWByH).coerceAtLeast(1)
        val minW = minOf((MIN_OVERLAY_WIDTH_DP * safeDensity).roundToInt(), effectiveMaxW).coerceAtLeast(1)

        val clampedW = desiredW.coerceIn(minW, effectiveMaxW)
        val clampedH = (clampedW * (AVATAR_ASPECT_HEIGHT / AVATAR_ASPECT_WIDTH)).roundToInt().coerceIn(1, maxH)
        return clampedW to clampedH
    }

    fun computeResizedPosition(
        currentX: Int,
        currentY: Int,
        oldWidth: Int,
        oldHeight: Int,
        newWidth: Int,
        newHeight: Int,
        screenWidth: Int,
        screenHeight: Int,
        insetLeft: Int,
        insetTop: Int,
        insetRight: Int,
        insetBottom: Int
    ): Pair<Int, Int> {
        val safeMidX = (insetLeft + screenWidth - insetRight) / 2
        val safeMidY = (insetTop + screenHeight - insetBottom) / 2

        val targetX = if (currentX + oldWidth / 2 > safeMidX) {
            currentX + oldWidth - newWidth
        } else {
            currentX
        }
        val targetY = if (currentY + oldHeight / 2 > safeMidY) {
            currentY + oldHeight - newHeight
        } else {
            currentY
        }

        return FloatingPillMath.clampToSafeBounds(
            x = targetX,
            y = targetY,
            overlayWidth = newWidth,
            overlayHeight = newHeight,
            screenWidth = screenWidth,
            screenHeight = screenHeight,
            insetLeft = insetLeft,
            insetTop = insetTop,
            insetRight = insetRight,
            insetBottom = insetBottom
        )
    }

    fun computeInitialPosition(
        overlayWidth: Int,
        overlayHeight: Int,
        screenWidth: Int,
        screenHeight: Int,
        insetLeft: Int,
        insetTop: Int,
        insetRight: Int,
        insetBottom: Int,
        density: Float
    ): Pair<Int, Int> {
        val safeDensity = if (density.isFinite() && density > 0f) density else 1f
        val rawX = screenWidth - insetRight - overlayWidth - (12f * safeDensity).toInt()
        val rawY = maxOf(
            (screenHeight * 0.14f).toInt(),
            insetTop + (8f * safeDensity).toInt()
        )
        return FloatingPillMath.clampToSafeBounds(
            x = rawX,
            y = rawY,
            overlayWidth = overlayWidth,
            overlayHeight = overlayHeight,
            screenWidth = screenWidth,
            screenHeight = screenHeight,
            insetLeft = insetLeft,
            insetTop = insetTop,
            insetRight = insetRight,
            insetBottom = insetBottom
        )
    }
}
