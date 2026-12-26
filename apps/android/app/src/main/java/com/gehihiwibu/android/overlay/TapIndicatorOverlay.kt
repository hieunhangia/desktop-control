package com.gehihiwibu.android.overlay

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PixelFormat
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import androidx.core.graphics.toColorInt
import com.gehihiwibu.android.accessibility.GestureMath
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.roundToInt

object TapIndicatorMath {
    fun computeOverlayOrigin(
        normalizedX: Double,
        normalizedY: Double,
        screenWidth: Int,
        screenHeight: Int,
        indicatorSizePx: Int
    ): Pair<Int, Int> {
        val pixel = GestureMath.normalizedToPixel(normalizedX, normalizedY, screenWidth, screenHeight)
        val half = indicatorSizePx / 2f
        return (pixel.x - half).roundToInt() to (pixel.y - half).roundToInt()
    }
}

class TapIndicatorOverlay(context: Context) {

    private val appContext: Context = context.applicationContext
    private val windowManager = appContext.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val mainHandler = Handler(Looper.getMainLooper())
    private val density = appContext.resources.displayMetrics.density
    private val indicatorSizePx = (INDICATOR_SIZE_DP * density).roundToInt().coerceAtLeast(12)

    private var dotView: TapDotView? = null
    private var layoutParams: WindowManager.LayoutParams? = null
    private var attached: Boolean = false
    private var temporarilyHidden: Boolean = false

    private val fadeOutRunnable = Runnable {
        val view = dotView ?: return@Runnable
        if (!attached) {
            return@Runnable
        }
        view.animate()
            .alpha(0f)
            .setDuration(FADE_OUT_DURATION_MS)
            .withEndAction { dismissInternal() }
            .start()
    }

    fun showTap(normalizedX: Double, normalizedY: Double) {
        runOnMain { showTapInternal(normalizedX, normalizedY) }
    }

    fun setTemporarilyHiddenSync(hidden: Boolean) {
        val wasAttached = AtomicBoolean(false)
        if (Looper.myLooper() == Looper.getMainLooper()) {
            temporarilyHidden = hidden
            wasAttached.set(attached && dotView != null)
            dotView?.visibility = if (hidden) View.INVISIBLE else View.VISIBLE
            return
        }

        val latch = CountDownLatch(1)
        mainHandler.post {
            try {
                temporarilyHidden = hidden
                wasAttached.set(attached && dotView != null)
                dotView?.visibility = if (hidden) View.INVISIBLE else View.VISIBLE
            } finally {
                latch.countDown()
            }
        }
        latch.await(300L, TimeUnit.MILLISECONDS)
        if (hidden && wasAttached.get()) {
            try {
                Thread.sleep(50L)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
    }

    fun dismiss() {
        runOnMain { dismissInternal() }
    }

    private fun showTapInternal(normalizedX: Double, normalizedY: Double) {
        if (!Settings.canDrawOverlays(appContext)) {
            dismissInternal()
            return
        }
        val bounds = windowManager.currentWindowMetrics.bounds
        val screenWidth = bounds.width()
        val screenHeight = bounds.height()
        if (screenWidth <= 0 || screenHeight <= 0) {
            return
        }

        mainHandler.removeCallbacks(fadeOutRunnable)
        val (originX, originY) = TapIndicatorMath.computeOverlayOrigin(
            normalizedX = normalizedX,
            normalizedY = normalizedY,
            screenWidth = screenWidth,
            screenHeight = screenHeight,
            indicatorSizePx = indicatorSizePx
        )

        val existingView = dotView
        val existingParams = layoutParams
        val view: TapDotView
        val params: WindowManager.LayoutParams

        if (attached && existingView != null && existingParams != null) {
            existingView.animate().cancel()
            existingParams.x = originX
            existingParams.y = originY
            view = existingView
            params = existingParams
            try {
                windowManager.updateViewLayout(view, params)
            } catch (_: IllegalArgumentException) {
                dismissInternal()
                return
            } catch (_: SecurityException) {
                dismissInternal()
                return
            }
        } else {
            dismissInternal()
            view = TapDotView(appContext, density)
            params = WindowManager.LayoutParams(
                indicatorSizePx,
                indicatorSizePx,
                WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                    WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE or
                    WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                    WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS,
                PixelFormat.TRANSLUCENT
            ).apply {
                gravity = Gravity.TOP or Gravity.START
                x = originX
                y = originY
                layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                fitInsetsTypes = 0
            }
            try {
                windowManager.addView(view, params)
                dotView = view
                layoutParams = params
                attached = true
            } catch (_: WindowManager.BadTokenException) {
                cleanupRefs()
                return
            } catch (_: SecurityException) {
                cleanupRefs()
                return
            } catch (_: IllegalArgumentException) {
                cleanupRefs()
                return
            }
        }

        view.visibility = if (temporarilyHidden) View.INVISIBLE else View.VISIBLE
        view.alpha = 1f
        view.scaleX = 0.65f
        view.scaleY = 0.65f
        view.animate()
            .scaleX(1f)
            .scaleY(1f)
            .setDuration(POP_IN_DURATION_MS)
            .start()
        mainHandler.postDelayed(fadeOutRunnable, POP_IN_DURATION_MS + HOLD_DURATION_MS)
    }

    private fun dismissInternal() {
        mainHandler.removeCallbacks(fadeOutRunnable)
        val view = dotView
        view?.animate()?.cancel()
        if (attached && view != null) {
            try {
                windowManager.removeViewImmediate(view)
            } catch (_: IllegalArgumentException) {
                // Already removed.
            } catch (_: SecurityException) {
                // Overlay permission revoked.
            }
        }
        cleanupRefs()
    }

    private fun cleanupRefs() {
        dotView = null
        layoutParams = null
        attached = false
    }

    private fun runOnMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            block()
        } else {
            mainHandler.post(block)
        }
    }

    private class TapDotView(context: Context, private val density: Float) : View(context) {
        private val haloPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeWidth = 1.5f * density
            color = "#CCFFFFFF".toColorInt()
        }
        private val fillPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.FILL
            color = "#4DFF1744".toColorInt()
        }
        private val ringPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.STROKE
            strokeWidth = 2.5f * density
            color = "#EEFF1744".toColorInt()
        }
        private val centerPaint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            style = Paint.Style.FILL
            color = "#FFFF1744".toColorInt()
        }

        override fun onDraw(canvas: Canvas) {
            super.onDraw(canvas)
            val cx = width / 2f
            val cy = height / 2f
            val maxRadius = minOf(cx, cy)
            val ringRadius = (maxRadius - ringPaint.strokeWidth / 2f - 1f * density).coerceAtLeast(1f)
            val haloRadius = (ringRadius + haloPaint.strokeWidth / 2f).coerceAtMost(maxRadius)

            canvas.drawCircle(cx, cy, haloRadius, haloPaint)
            canvas.drawCircle(cx, cy, ringRadius, fillPaint)
            canvas.drawCircle(cx, cy, ringRadius, ringPaint)
            canvas.drawCircle(cx, cy, 2.5f * density, centerPaint)
        }
    }

    companion object {
        const val INDICATOR_SIZE_DP = 24f
        const val POP_IN_DURATION_MS = 110L
        const val HOLD_DURATION_MS = 750L
        const val FADE_OUT_DURATION_MS = 280L
    }
}
