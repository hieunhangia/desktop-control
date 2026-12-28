package com.gehihi.android.overlay

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.PixelFormat
import android.graphics.drawable.GradientDrawable
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.view.Gravity
import android.view.LayoutInflater
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.TextView
import androidx.core.graphics.toColorInt
import com.gehihi.android.R
import com.gehihi.android.service.AgentSessionUiState
import com.gehihi.android.service.SessionPhase
import kotlin.math.abs

internal object FloatingPillMath {
    fun clampToSafeBounds(
        x: Int,
        y: Int,
        overlayWidth: Int,
        overlayHeight: Int,
        screenWidth: Int,
        screenHeight: Int,
        insetLeft: Int,
        insetTop: Int,
        insetRight: Int,
        insetBottom: Int
    ): Pair<Int, Int> {
        val minX = insetLeft.coerceAtLeast(0)
        val maxX = (screenWidth - overlayWidth - insetRight).coerceAtLeast(minX)
        val minY = insetTop.coerceAtLeast(0)
        val maxY = (screenHeight - overlayHeight - insetBottom).coerceAtLeast(minY)
        return x.coerceIn(minX, maxX) to y.coerceIn(minY, maxY)
    }
}

class FloatingPillOverlay(
    context: Context,
    private val onMicToggle: () -> Unit,
    private val onCancelTools: () -> Unit,
    private val onStop: () -> Unit
) {
    private val appContext: Context = context.applicationContext
    private val windowManager = appContext.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val mainHandler = Handler(Looper.getMainLooper())
    private val touchSlop = ViewConfiguration.get(appContext).scaledTouchSlop

    private var rootView: View? = null
    private var statusDot: View? = null
    private var statusText: TextView? = null
    private var micButton: TextView? = null
    private var cancelButton: TextView? = null
    private var stopButton: TextView? = null
    private var attached: Boolean = false
    private var temporarilyHidden: Boolean = false
    private var lastState: AgentSessionUiState = AgentSessionUiState()

    fun show() {
        runOnMain { showInternal() }
    }

    fun hide() {
        runOnMain { hideInternal() }
    }

    fun setTemporarilyHiddenSync(hidden: Boolean) {
        setOverlayTemporarilyHiddenSync(mainHandler, hidden) {
            temporarilyHidden = hidden
            val view = rootView
            view?.visibility = if (hidden) View.INVISIBLE else View.VISIBLE
            attached && view != null
        }
    }

    fun updateState(state: AgentSessionUiState) {
        runOnMain {
            lastState = state
            if (!attached && !temporarilyHidden) {
                if (!Settings.canDrawOverlays(appContext)) {
                    return@runOnMain
                }
                showInternal()
            }
            if (!attached) {
                return@runOnMain
            }
            if (!Settings.canDrawOverlays(appContext)) {
                hideInternal()
                return@runOnMain
            }
            bindState(state)
        }
    }

    @SuppressLint("InflateParams", "ClickableViewAccessibility")
    private fun showInternal() {
        if (attached) {
            bindState(lastState)
            return
        }
        if (!Settings.canDrawOverlays(appContext)) {
            return
        }

        val view = LayoutInflater.from(appContext).inflate(R.layout.view_floating_pill, null)
        val dot = view.findViewById<View>(R.id.viewPillStatusDot)
        val status = view.findViewById<TextView>(R.id.textPillStatus)
        val btnMic = view.findViewById<TextView>(R.id.btnPillMic)
        val btnCancel = view.findViewById<TextView>(R.id.btnPillCancel)
        val btnStop = view.findViewById<TextView>(R.id.btnPillStop)

        btnMic.setOnClickListener { onMicToggle() }
        btnCancel.setOnClickListener { onCancelTools() }
        btnStop.setOnClickListener { onStop() }

        val metrics = windowManager.currentWindowMetrics
        val bounds = metrics.bounds
        val safeInsets = metrics.windowInsets.getInsetsIgnoringVisibility(
            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
        )
        val density = appContext.resources.displayMetrics.density
        val rawInitialX = safeInsets.left + (16f * density).toInt()
        val rawInitialY = maxOf(
            (bounds.height() * 0.14f).toInt(),
            safeInsets.top + (8f * density).toInt()
        )
        val (initialX, initialY) = FloatingPillMath.clampToSafeBounds(
            x = rawInitialX,
            y = rawInitialY,
            overlayWidth = 0,
            overlayHeight = 0,
            screenWidth = bounds.width(),
            screenHeight = bounds.height(),
            insetLeft = safeInsets.left,
            insetTop = safeInsets.top,
            insetRight = safeInsets.right,
            insetBottom = safeInsets.bottom
        )

        val params = WindowManager.LayoutParams(
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.WRAP_CONTENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY,
            WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN,
            PixelFormat.TRANSLUCENT
        ).apply {
            gravity = Gravity.TOP or Gravity.START
            x = initialX
            y = initialY
        }

        fun clampAndUpdate(targetView: View) {
            if (!attached) return
            val currentMetrics = windowManager.currentWindowMetrics
            val screen = currentMetrics.bounds
            val insets = currentMetrics.windowInsets.getInsetsIgnoringVisibility(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
            )
            val (clampedX, clampedY) = FloatingPillMath.clampToSafeBounds(
                x = params.x,
                y = params.y,
                overlayWidth = targetView.width,
                overlayHeight = targetView.height,
                screenWidth = screen.width(),
                screenHeight = screen.height(),
                insetLeft = insets.left,
                insetTop = insets.top,
                insetRight = insets.right,
                insetBottom = insets.bottom
            )
            if (clampedX != params.x || clampedY != params.y) {
                params.x = clampedX
                params.y = clampedY
                try {
                    windowManager.updateViewLayout(targetView, params)
                } catch (_: IllegalArgumentException) {
                    // View was detached concurrently.
                } catch (_: SecurityException) {
                    hideInternal()
                }
            }
        }

        var downRawX = 0f
        var downRawY = 0f
        var startX = 0
        var startY = 0
        var dragging = false

        val dragListener = View.OnTouchListener { v, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downRawX = event.rawX
                    downRawY = event.rawY
                    startX = params.x
                    startY = params.y
                    dragging = false
                    true
                }

                MotionEvent.ACTION_MOVE -> {
                    val dx = event.rawX - downRawX
                    val dy = event.rawY - downRawY
                    if (!dragging && (abs(dx) > touchSlop || abs(dy) > touchSlop)) {
                        dragging = true
                    }
                    if (dragging && attached) {
                        val currentMetrics = windowManager.currentWindowMetrics
                        val screen = currentMetrics.bounds
                        val insets = currentMetrics.windowInsets.getInsetsIgnoringVisibility(
                            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
                        )
                        val (clampedX, clampedY) = FloatingPillMath.clampToSafeBounds(
                            x = startX + dx.toInt(),
                            y = startY + dy.toInt(),
                            overlayWidth = rootView?.width ?: 0,
                            overlayHeight = rootView?.height ?: 0,
                            screenWidth = screen.width(),
                            screenHeight = screen.height(),
                            insetLeft = insets.left,
                            insetTop = insets.top,
                            insetRight = insets.right,
                            insetBottom = insets.bottom
                        )
                        params.x = clampedX
                        params.y = clampedY
                        try {
                            windowManager.updateViewLayout(v, params)
                        } catch (_: IllegalArgumentException) {
                            // View was detached concurrently.
                        } catch (_: SecurityException) {
                            hideInternal()
                        }
                    }
                    true
                }

                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    dragging = false
                    true
                }

                else -> false
            }
        }
        view.setOnTouchListener(dragListener)
        view.setOnApplyWindowInsetsListener { v, insets ->
            mainHandler.post { clampAndUpdate(v) }
            insets
        }

        view.visibility = if (temporarilyHidden) View.INVISIBLE else View.VISIBLE

        try {
            windowManager.addView(view, params)
            rootView = view
            statusDot = dot
            statusText = status
            micButton = btnMic
            cancelButton = btnCancel
            stopButton = btnStop
            attached = true
            bindState(lastState)
        } catch (_: WindowManager.BadTokenException) {
            cleanupRefs()
        } catch (_: SecurityException) {
            cleanupRefs()
        } catch (_: IllegalArgumentException) {
            cleanupRefs()
        }
    }

    private fun hideInternal() {
        val view = rootView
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

    private fun bindState(state: AgentSessionUiState) {
        statusText?.text = state.statusText
        micButton?.text = appContext.getString(
            if (state.micMuted) R.string.pill_mic_muted else R.string.pill_mic
        )
        cancelButton?.visibility =
            if (state.activityState == "tool_running") View.VISIBLE else View.GONE

        val dotColor = when {
            state.phase == SessionPhase.ERROR -> "#FF5252".toColorInt()
            state.phase == SessionPhase.STARTING -> "#FFC107".toColorInt()
            state.phase == SessionPhase.RUNNING && state.activityState == "reconnecting" ->
                "#FFC107".toColorInt()
            state.phase == SessionPhase.RUNNING && state.activityState == "tool_running" ->
                "#FF9800".toColorInt()
            state.phase == SessionPhase.RUNNING && state.activityState == "thinking" ->
                "#448AFF".toColorInt()
            state.phase == SessionPhase.RUNNING && state.playing ->
                "#18FFFF".toColorInt()
            state.phase == SessionPhase.RUNNING && state.micMuted ->
                "#9E9E9E".toColorInt()
            state.phase == SessionPhase.RUNNING ->
                "#4CAF50".toColorInt()
            else -> "#9E9E9E".toColorInt()
        }
        (statusDot?.background as? GradientDrawable)?.setColor(dotColor)
    }

    private fun cleanupRefs() {
        rootView = null
        statusDot = null
        statusText = null
        micButton = null
        cancelButton = null
        stopButton = null
        attached = false
    }

    private fun runOnMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            block()
        } else {
            mainHandler.post(block)
        }
    }
}
