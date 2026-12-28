package com.gehihi.android.overlay

import android.annotation.SuppressLint
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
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
import android.widget.ImageButton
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

    fun computeCollapsedPosition(
        expandedX: Int,
        expandedY: Int,
        expandedHeight: Int,
        collapsedSize: Int,
        screenWidth: Int,
        screenHeight: Int,
        insetLeft: Int,
        insetTop: Int,
        insetRight: Int,
        insetBottom: Int
    ): Pair<Int, Int> {
        val centeredY = expandedY + (expandedHeight - collapsedSize) / 2
        return clampToSafeBounds(
            x = expandedX,
            y = centeredY,
            overlayWidth = collapsedSize,
            overlayHeight = collapsedSize,
            screenWidth = screenWidth,
            screenHeight = screenHeight,
            insetLeft = insetLeft,
            insetTop = insetTop,
            insetRight = insetRight,
            insetBottom = insetBottom
        )
    }

    fun resolveExpandTargetPosition(
        currentX: Int,
        currentY: Int,
        savedExpandedPos: Pair<Int, Int>?,
        draggedWhileCollapsed: Boolean
    ): Pair<Int, Int> {
        return if (!draggedWhileCollapsed && savedExpandedPos != null) {
            savedExpandedPos
        } else {
            currentX to currentY
        }
    }
}

class FloatingPillOverlay(
    context: Context,
    private val onMicToggle: () -> Unit,
    private val onCancelTools: () -> Unit,
    private val onStop: () -> Unit
) : AgentOverlay {
    private val appContext: Context = context.applicationContext
    private val windowManager = appContext.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val mainHandler = Handler(Looper.getMainLooper())
    private val touchSlop = ViewConfiguration.get(appContext).scaledTouchSlop

    private var rootView: View? = null
    private var expandedContainer: View? = null
    private var collapsedContainer: View? = null
    private var statusDot: View? = null
    private var collapsedStatusDot: View? = null
    private var statusText: TextView? = null
    private var micButton: ImageButton? = null
    private var cancelButton: ImageButton? = null
    private var stopButton: ImageButton? = null
    private var collapseButton: ImageButton? = null
    private var windowParams: WindowManager.LayoutParams? = null
    private var attached: Boolean = false
    private var temporarilyHidden: Boolean = false
    private var collapsed: Boolean = false
    private var savedExpandedPos: Pair<Int, Int>? = null
    private var draggedWhileCollapsed: Boolean = false
    private var lastState: AgentSessionUiState = AgentSessionUiState()

    override fun show() {
        runOnMain { showInternal() }
    }

    override fun hide() {
        runOnMain { hideInternal() }
    }

    override fun setTemporarilyHiddenSync(hidden: Boolean) {
        setOverlayTemporarilyHiddenSync(mainHandler, hidden) {
            temporarilyHidden = hidden
            val view = rootView
            view?.visibility = if (hidden) View.INVISIBLE else View.VISIBLE
            attached && view != null
        }
    }

    override fun updateState(state: AgentSessionUiState) {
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
        val expanded = view.findViewById<View>(R.id.pillExpandedContainer)
        val collapsedView = view.findViewById<View>(R.id.pillCollapsedContainer)
        val dot = view.findViewById<View>(R.id.viewPillStatusDot)
        val collapsedDot = view.findViewById<View>(R.id.viewCollapsedStatusDot)
        val status = view.findViewById<TextView>(R.id.textPillStatus)
        val btnMic = view.findViewById<ImageButton>(R.id.btnPillMic)
        val btnCancel = view.findViewById<ImageButton>(R.id.btnPillCancel)
        val btnStop = view.findViewById<ImageButton>(R.id.btnPillStop)
        val btnCollapse = view.findViewById<ImageButton>(R.id.btnPillCollapse)

        btnMic.setOnClickListener { onMicToggle() }
        btnCancel.setOnClickListener { onCancelTools() }
        btnStop.setOnClickListener { onStop() }
        btnCollapse.setOnClickListener { setCollapsed(true) }

        btnCancel.imageTintList = ColorStateList.valueOf("#FFB74D".toColorInt())
        btnStop.imageTintList = ColorStateList.valueOf("#FF6E6E".toColorInt())
        btnCollapse.imageTintList = ColorStateList.valueOf("#CFD8DC".toColorInt())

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
                updateLayoutSafely(targetView, params)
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
                        if (collapsed) {
                            draggedWhileCollapsed = true
                        }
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
                        updateLayoutSafely(v, params)
                    }
                    true
                }

                MotionEvent.ACTION_UP -> {
                    val wasDragging = dragging
                    dragging = false
                    if (!wasDragging && collapsed) {
                        v.performClick()
                        setCollapsed(false)
                    }
                    true
                }

                MotionEvent.ACTION_CANCEL -> {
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
        view.addOnLayoutChangeListener { v, left, top, right, bottom, oldLeft, oldTop, oldRight, oldBottom ->
            if ((right - left) != (oldRight - oldLeft) || (bottom - top) != (oldBottom - oldTop)) {
                mainHandler.post { clampAndUpdate(v) }
            }
        }

        view.visibility = if (temporarilyHidden) View.INVISIBLE else View.VISIBLE

        try {
            windowManager.addView(view, params)
            rootView = view
            expandedContainer = expanded
            collapsedContainer = collapsedView
            statusDot = dot
            collapsedStatusDot = collapsedDot
            statusText = status
            micButton = btnMic
            cancelButton = btnCancel
            stopButton = btnStop
            collapseButton = btnCollapse
            windowParams = params
            collapsed = false
            savedExpandedPos = null
            draggedWhileCollapsed = false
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

    private fun setCollapsed(targetCollapsed: Boolean) {
        val view = rootView ?: return
        val params = windowParams ?: return
        if (!attached || collapsed == targetCollapsed) {
            return
        }

        if (targetCollapsed) {
            savedExpandedPos = params.x to params.y
            draggedWhileCollapsed = false

            val currentMetrics = windowManager.currentWindowMetrics
            val screen = currentMetrics.bounds
            val insets = currentMetrics.windowInsets.getInsetsIgnoringVisibility(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
            )
            val collapsedSize = (40f * appContext.resources.displayMetrics.density).toInt()
            val (cx, cy) = FloatingPillMath.computeCollapsedPosition(
                expandedX = params.x,
                expandedY = params.y,
                expandedHeight = view.height,
                collapsedSize = collapsedSize,
                screenWidth = screen.width(),
                screenHeight = screen.height(),
                insetLeft = insets.left,
                insetTop = insets.top,
                insetRight = insets.right,
                insetBottom = insets.bottom
            )

            collapsed = true
            expandedContainer?.visibility = View.GONE
            collapsedContainer?.visibility = View.VISIBLE
            view.contentDescription = appContext.getString(R.string.cd_pill_expand)
            params.x = cx
            params.y = cy
            updateLayoutSafely(view, params)
        } else {
            val (ex, ey) = FloatingPillMath.resolveExpandTargetPosition(
                currentX = params.x,
                currentY = params.y,
                savedExpandedPos = savedExpandedPos,
                draggedWhileCollapsed = draggedWhileCollapsed
            )

            collapsed = false
            savedExpandedPos = null
            draggedWhileCollapsed = false
            collapsedContainer?.visibility = View.GONE
            expandedContainer?.visibility = View.VISIBLE
            view.contentDescription = null
            params.x = ex
            params.y = ey
            updateLayoutSafely(view, params)
        }
    }

    private fun updateLayoutSafely(view: View, params: WindowManager.LayoutParams) {
        try {
            windowManager.updateViewLayout(view, params)
        } catch (_: IllegalArgumentException) {
            // View was detached concurrently.
        } catch (_: SecurityException) {
            hideInternal()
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
        micButton?.setImageResource(
            if (state.micMuted) R.drawable.ic_pill_mic_off else R.drawable.ic_pill_mic
        )
        micButton?.imageTintList = ColorStateList.valueOf(
            if (state.micMuted) "#FF8A80".toColorInt() else Color.WHITE
        )
        micButton?.contentDescription = appContext.getString(
            if (state.micMuted) R.string.btn_unmute_mic else R.string.btn_mute_mic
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
        (statusDot?.background?.mutate() as? GradientDrawable)?.setColor(dotColor)
        (collapsedStatusDot?.background?.mutate() as? GradientDrawable)?.setColor(dotColor)
    }

    private fun cleanupRefs() {
        rootView = null
        expandedContainer = null
        collapsedContainer = null
        statusDot = null
        collapsedStatusDot = null
        statusText = null
        micButton = null
        cancelButton = null
        stopButton = null
        collapseButton = null
        windowParams = null
        collapsed = false
        savedExpandedPos = null
        draggedWhileCollapsed = false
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
