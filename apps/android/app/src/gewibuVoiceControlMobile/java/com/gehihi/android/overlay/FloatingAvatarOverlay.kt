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
import android.util.TypedValue
import android.view.Gravity
import android.view.LayoutInflater
import android.view.MotionEvent
import android.view.TextureView
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.ImageButton
import android.widget.TextView
import androidx.core.graphics.toColorInt
import com.gehihi.android.R
import com.gehihi.android.avatar.AvatarRenderController
import com.gehihi.android.avatar.AvatarScalePreset
import com.gehihi.android.avatar.AvatarStorageManager
import com.gehihi.android.config.AgentConfig
import com.gehihi.android.config.AgentConfigStore
import com.gehihi.android.service.AgentRuntimeHub
import com.gehihi.android.service.AgentSessionUiState
import com.gehihi.android.service.SessionPhase
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.atomic.AtomicLong
import kotlin.math.abs

class FloatingAvatarOverlay(
    context: Context,
    initialConfig: AgentConfig,
    private val onMicToggle: () -> Unit,
    private val onCancelTools: () -> Unit,
    private val onStop: () -> Unit
) : AgentOverlay {
    private val appContext: Context = context.applicationContext
    private val windowManager = appContext.getSystemService(Context.WINDOW_SERVICE) as WindowManager
    private val mainHandler = Handler(Looper.getMainLooper())
    private val touchSlop = ViewConfiguration.get(appContext).scaledTouchSlop
    private val configStore = AgentConfigStore(appContext)

    private var rootView: View? = null
    private var expandedContainer: View? = null
    private var fallbackPillContainer: View? = null
    private var collapsedContainer: View? = null
    private var textureView: TextureView? = null
    private var avatarTopLeftPill: View? = null
    private var avatarTopRightPill: View? = null
    private var avatarBottomPill: View? = null
    private var avatarStatusDot: View? = null
    private var fallbackStatusDot: View? = null
    private var collapsedStatusDot: View? = null
    private var fallbackStatusText: TextView? = null
    private var btnAvatarScale: TextView? = null
    private var btnAvatarCancel: ImageButton? = null
    private var btnAvatarCollapse: ImageButton? = null
    private var btnAvatarMic: ImageButton? = null
    private var btnAvatarStop: ImageButton? = null
    private var btnFallbackMic: ImageButton? = null
    private var btnFallbackCancel: ImageButton? = null
    private var btnFallbackStop: ImageButton? = null
    private var btnFallbackCollapse: ImageButton? = null
    private var windowParams: WindowManager.LayoutParams? = null
    private var renderController: AvatarRenderController? = null

    private val configGeneration = AtomicLong(0L)
    private val configureLock = Any()

    @Volatile
    private var currentConfig: AgentConfig = initialConfig
    private var currentScale: AvatarScalePreset = AvatarScalePreset.fromKey(initialConfig.avatarScalePreset)
    @Volatile
    private var avatarModelReady: Boolean = false
    private var gpuFailed: Boolean = false
    private var attached: Boolean = false
    private var temporarilyHidden: Boolean = false
    private var collapsed: Boolean = false
    private var savedExpandedPos: Pair<Int, Int>? = null
    private var draggedWhileCollapsed: Boolean = false
    private var userMovedOverlay: Boolean = false
    private var positionedIn3dMode: Boolean = false
    private var lastState: AgentSessionUiState = AgentSessionUiState()
    private var currentAvatarWidthPx: Int = 0
    private var currentAvatarHeightPx: Int = 0

    override fun prepareBeforeSessionStart(config: AgentConfig) {
        val gen = configGeneration.incrementAndGet()
        currentConfig = config
        val ready = synchronized(configureLock) {
            if (gen != configGeneration.get()) {
                return@synchronized null
            }
            configureAvatarRuntime(config)
        } ?: return
        if (gen == configGeneration.get()) {
            avatarModelReady = ready
            runOnMain {
                if (gen != configGeneration.get()) return@runOnMain
                val nextScale = AvatarScalePreset.fromKey(config.avatarScalePreset)
                if (nextScale != currentScale) {
                    currentScale = nextScale
                }
                if (attached) {
                    applyPresentationMode()
                }
            }
        }
    }

    override fun onConfigUpdated(config: AgentConfig) {
        val gen = configGeneration.incrementAndGet()
        currentConfig = config
        runOnMain {
            if (gen != configGeneration.get()) return@runOnMain
            val nextScale = AvatarScalePreset.fromKey(config.avatarScalePreset)
            if (nextScale != currentScale) {
                applyScalePreset(nextScale, persist = false)
            }
        }
        try {
            avatarIoExecutor.execute {
                val ready = synchronized(configureLock) {
                    if (gen != configGeneration.get()) {
                        return@synchronized null
                    }
                    configureAvatarRuntime(config)
                } ?: return@execute
                if (gen != configGeneration.get()) return@execute
                avatarModelReady = ready
                runOnMain {
                    if (gen != configGeneration.get()) return@runOnMain
                    if (attached) {
                        applyPresentationMode()
                        if (ready && !gpuFailed && !collapsed) {
                            renderController?.requestResume()
                        }
                    }
                }
            }
        } catch (_: RejectedExecutionException) {
            // Executor already shut down.
        }
    }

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

    private fun configureAvatarRuntime(config: AgentConfig): Boolean {
        val runtime = AgentRuntimeHub.getOrInitRuntime(appContext) ?: return false
        val rootDir = AvatarStorageManager.avatarRootDir(appContext).absolutePath
        val selected = config.avatarModel.trim().takeIf { it.isNotEmpty() }
        return try {
            val status = runtime.configureAvatar(rootDir, selected)
            status.ready
        } catch (_: Throwable) {
            false
        }
    }

    @SuppressLint("InflateParams", "ClickableViewAccessibility")
    private fun showInternal() {
        if (attached) {
            applyPresentationMode()
            bindState(lastState)
            return
        }
        if (!Settings.canDrawOverlays(appContext)) {
            return
        }

        val view = LayoutInflater.from(appContext).inflate(R.layout.view_floating_avatar, null)
        val expanded = view.findViewById<View>(R.id.avatarExpandedContainer)
        val fallbackPill = view.findViewById<View>(R.id.avatarFallbackPillContainer)
        val collapsedView = view.findViewById<View>(R.id.avatarCollapsedContainer)
        val texView = view.findViewById<TextureView>(R.id.avatarTextureView)
        val topLeftPill = view.findViewById<View>(R.id.avatarTopLeftPill)
        val topRightPill = view.findViewById<View>(R.id.avatarTopRightPill)
        val bottomPill = view.findViewById<View>(R.id.avatarBottomPill)
        val dotAvatar = view.findViewById<View>(R.id.viewAvatarStatusDot)
        val dotFallback = view.findViewById<View>(R.id.viewFallbackStatusDot)
        val dotCollapsed = view.findViewById<View>(R.id.viewAvatarCollapsedDot)
        val statusFallback = view.findViewById<TextView>(R.id.textFallbackStatus)
        val scaleBtn = view.findViewById<TextView>(R.id.btnAvatarScale)
        val avatarCancel = view.findViewById<ImageButton>(R.id.btnAvatarCancel)
        val avatarCollapse = view.findViewById<ImageButton>(R.id.btnAvatarCollapse)
        val avatarMic = view.findViewById<ImageButton>(R.id.btnAvatarMic)
        val avatarStop = view.findViewById<ImageButton>(R.id.btnAvatarStop)
        val fallbackMic = view.findViewById<ImageButton>(R.id.btnFallbackMic)
        val fallbackCancel = view.findViewById<ImageButton>(R.id.btnFallbackCancel)
        val fallbackStop = view.findViewById<ImageButton>(R.id.btnFallbackStop)
        val fallbackCollapse = view.findViewById<ImageButton>(R.id.btnFallbackCollapse)

        texView.isOpaque = false
        val density = appContext.resources.displayMetrics.density
        val controller = AvatarRenderController(
            density = density,
            onGpuFailure = {
                gpuFailed = true
                if (attached) {
                    applyPresentationMode()
                }
            }
        )
        texView.surfaceTextureListener = controller

        avatarMic.setOnClickListener { onMicToggle() }
        fallbackMic.setOnClickListener { onMicToggle() }
        avatarCancel.setOnClickListener { onCancelTools() }
        fallbackCancel.setOnClickListener { onCancelTools() }
        avatarStop.setOnClickListener { onStop() }
        fallbackStop.setOnClickListener { onStop() }
        avatarCollapse.setOnClickListener { setCollapsed(true) }
        fallbackCollapse.setOnClickListener { setCollapsed(true) }
        scaleBtn.setOnClickListener {
            applyScalePreset(currentScale.next(), persist = true)
        }

        val cancelTint = ColorStateList.valueOf("#FFB74D".toColorInt())
        val stopTint = ColorStateList.valueOf("#FF6E6E".toColorInt())
        val collapseTint = ColorStateList.valueOf("#CFD8DC".toColorInt())
        avatarCancel.imageTintList = cancelTint
        fallbackCancel.imageTintList = cancelTint
        avatarStop.imageTintList = stopTint
        fallbackStop.imageTintList = stopTint
        avatarCollapse.imageTintList = collapseTint
        fallbackCollapse.imageTintList = collapseTint

        val metrics = windowManager.currentWindowMetrics
        val bounds = metrics.bounds
        val insets = metrics.windowInsets.getInsetsIgnoringVisibility(
            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
        )
        val (initialW, initialH) = FloatingAvatarMath.computeOverlaySize(
            preset = currentScale,
            screenWidthPx = bounds.width(),
            screenHeightPx = bounds.height(),
            insetLeft = insets.left,
            insetTop = insets.top,
            insetRight = insets.right,
            insetBottom = insets.bottom,
            density = density
        )
        currentAvatarWidthPx = initialW
        currentAvatarHeightPx = initialH
        val (initialX, initialY) = FloatingAvatarMath.computeInitialPosition(
            overlayWidth = initialW,
            overlayHeight = initialH,
            screenWidth = bounds.width(),
            screenHeight = bounds.height(),
            insetLeft = insets.left,
            insetTop = insets.top,
            insetRight = insets.right,
            insetBottom = insets.bottom,
            density = density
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

        var downRawX = 0f
        var downRawY = 0f
        var startX = 0
        var startY = 0
        var dragging = false

        val dragListener = View.OnTouchListener { v, event ->
            val targetRoot = rootView ?: return@OnTouchListener false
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
                        val safeInsets = currentMetrics.windowInsets.getInsetsIgnoringVisibility(
                            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
                        )
                        val (clampedX, clampedY) = FloatingPillMath.clampToSafeBounds(
                            x = startX + dx.toInt(),
                            y = startY + dy.toInt(),
                            overlayWidth = targetRoot.width,
                            overlayHeight = targetRoot.height,
                            screenWidth = screen.width(),
                            screenHeight = screen.height(),
                            insetLeft = safeInsets.left,
                            insetTop = safeInsets.top,
                            insetRight = safeInsets.right,
                            insetBottom = safeInsets.bottom
                        )
                        params.x = clampedX
                        params.y = clampedY
                        userMovedOverlay = true
                        updateLayoutSafely(targetRoot, params)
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
        texView.setOnTouchListener(dragListener)
        view.setOnApplyWindowInsetsListener { _, windowInsets ->
            mainHandler.post { handleScreenGeometryChanged() }
            windowInsets
        }
        view.addOnLayoutChangeListener { _, left, top, right, bottom, oldLeft, oldTop, oldRight, oldBottom ->
            if ((right - left) != (oldRight - oldLeft) || (bottom - top) != (oldBottom - oldTop)) {
                mainHandler.post { clampCurrentPosition() }
            }
        }

        view.visibility = if (temporarilyHidden) View.INVISIBLE else View.VISIBLE

        try {
            windowManager.addView(view, params)
            rootView = view
            expandedContainer = expanded
            fallbackPillContainer = fallbackPill
            collapsedContainer = collapsedView
            textureView = texView
            avatarTopLeftPill = topLeftPill
            avatarTopRightPill = topRightPill
            avatarBottomPill = bottomPill
            avatarStatusDot = dotAvatar
            fallbackStatusDot = dotFallback
            collapsedStatusDot = dotCollapsed
            fallbackStatusText = statusFallback
            btnAvatarScale = scaleBtn
            btnAvatarCancel = avatarCancel
            btnAvatarCollapse = avatarCollapse
            btnAvatarMic = avatarMic
            btnAvatarStop = avatarStop
            btnFallbackMic = fallbackMic
            btnFallbackCancel = fallbackCancel
            btnFallbackStop = fallbackStop
            btnFallbackCollapse = fallbackCollapse
            windowParams = params
            renderController = controller
            collapsed = false
            savedExpandedPos = null
            draggedWhileCollapsed = false
            attached = true
            applyPresentationMode()
            bindState(lastState)
        } catch (_: WindowManager.BadTokenException) {
            controller.destroy()
            cleanupRefs()
        } catch (_: SecurityException) {
            controller.destroy()
            cleanupRefs()
        } catch (_: IllegalArgumentException) {
            controller.destroy()
            cleanupRefs()
        }
    }

    private fun applyScalePreset(nextScale: AvatarScalePreset, persist: Boolean) {
        val oldScale = currentScale
        currentScale = nextScale
        if (persist) {
            configStore.saveAvatarScalePreset(nextScale.key)
            currentConfig = currentConfig.copy(avatarScalePreset = nextScale.key)
        }
        if (!attached) return
        btnAvatarScale?.text = nextScale.label
        if (!collapsed && avatarModelReady && !gpuFailed) {
            resizeAvatarAnchored(oldWidth = currentAvatarWidthPx, oldHeight = currentAvatarHeightPx)
            applyCompactHudStyling(nextScale.isCompact)
        } else if (oldScale != nextScale) {
            applyPresentationMode()
        }
    }

    private fun applyPresentationMode() {
        val view = rootView ?: return
        val params = windowParams ?: return
        if (!attached) return

        val show3d = avatarModelReady && !gpuFailed
        when {
            collapsed -> {
                expandedContainer?.visibility = View.GONE
                fallbackPillContainer?.visibility = View.GONE
                collapsedContainer?.visibility = View.VISIBLE
                view.contentDescription = appContext.getString(R.string.cd_pill_expand)
                renderController?.setPaused(true)
                params.width = WindowManager.LayoutParams.WRAP_CONTENT
                params.height = WindowManager.LayoutParams.WRAP_CONTENT
                updateLayoutSafely(view, params)
            }
            show3d -> {
                collapsedContainer?.visibility = View.GONE
                fallbackPillContainer?.visibility = View.GONE
                expandedContainer?.visibility = View.VISIBLE
                view.contentDescription = null
                btnAvatarScale?.text = currentScale.label
                applyCompactHudStyling(currentScale.isCompact)
                val (newW, newH) = computeCurrentOverlaySize()
                val oldW = if (currentAvatarWidthPx > 0) currentAvatarWidthPx else newW
                val oldH = if (currentAvatarHeightPx > 0) currentAvatarHeightPx else newH
                currentAvatarWidthPx = newW
                currentAvatarHeightPx = newH
                expandedContainer?.layoutParams = expandedContainer?.layoutParams?.apply {
                    width = newW
                    height = newH
                }
                params.width = WindowManager.LayoutParams.WRAP_CONTENT
                params.height = WindowManager.LayoutParams.WRAP_CONTENT
                val (nextX, nextY) = if (!positionedIn3dMode && !userMovedOverlay) {
                    positionedIn3dMode = true
                    val metrics = windowManager.currentWindowMetrics
                    val bounds = metrics.bounds
                    val insets = metrics.windowInsets.getInsetsIgnoringVisibility(
                        WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
                    )
                    FloatingAvatarMath.computeInitialPosition(
                        overlayWidth = newW,
                        overlayHeight = newH,
                        screenWidth = bounds.width(),
                        screenHeight = bounds.height(),
                        insetLeft = insets.left,
                        insetTop = insets.top,
                        insetRight = insets.right,
                        insetBottom = insets.bottom,
                        density = appContext.resources.displayMetrics.density
                    )
                } else {
                    computeAnchoredPosition(params.x, params.y, oldW, oldH, newW, newH)
                }
                params.x = nextX
                params.y = nextY
                updateLayoutSafely(view, params)
                renderController?.setPaused(false)
                renderController?.requestResume()
            }
            else -> {
                collapsedContainer?.visibility = View.GONE
                expandedContainer?.visibility = View.GONE
                fallbackPillContainer?.visibility = View.VISIBLE
                view.contentDescription = null
                renderController?.setPaused(true)
                params.width = WindowManager.LayoutParams.WRAP_CONTENT
                params.height = WindowManager.LayoutParams.WRAP_CONTENT
                updateLayoutSafely(view, params)
            }
        }
    }

    private fun applyCompactHudStyling(isCompact: Boolean) {
        val density = appContext.resources.displayMetrics.density
        val pillMarginPx = ((if (isCompact) 2f else 4f) * density).toInt()
        val topLeftHPadPx = ((if (isCompact) 4f else 6f) * density).toInt()
        val topLeftVPadPx = ((if (isCompact) 2f else 4f) * density).toInt()
        val statusDotSizePx = ((if (isCompact) 6f else 8f) * density).toInt()
        val topRightStartPadPx = ((if (isCompact) 2f else 4f) * density).toInt()
        val topRightEndPadPx = (2f * density).toInt()
        val topRightVPadPx = (2f * density).toInt()
        val topBtnSizePx = ((if (isCompact) 20f else 28f) * density).toInt()
        val topBtnPadPx = ((if (isCompact) 3f else 5f) * density).toInt()
        val scaleTextSp = if (isCompact) 8.5f else 11f
        val scaleHPadPx = ((if (isCompact) 3f else 8f) * density).toInt()
        val bottomHPadPx = ((if (isCompact) 3f else 4f) * density).toInt()
        val bottomVPadPx = (2f * density).toInt()
        val bottomBtnSizePx = ((if (isCompact) 22f else 28f) * density).toInt()
        val bottomBtnPadPx = ((if (isCompact) 3f else 5f) * density).toInt()
        val bottomBtnSpacingPx = ((if (isCompact) 2f else 4f) * density).toInt()

        avatarTopLeftPill?.let { pill ->
            pill.setPadding(topLeftHPadPx, topLeftVPadPx, topLeftHPadPx, topLeftVPadPx)
            (pill.layoutParams as? ViewGroup.MarginLayoutParams)?.let { lp ->
                lp.setMargins(pillMarginPx, pillMarginPx, pillMarginPx, pillMarginPx)
                pill.layoutParams = lp
            }
        }
        avatarStatusDot?.let { dot ->
            dot.layoutParams = dot.layoutParams.apply {
                width = statusDotSizePx
                height = statusDotSizePx
            }
        }
        avatarTopRightPill?.let { pill ->
            pill.setPadding(topRightStartPadPx, topRightVPadPx, topRightEndPadPx, topRightVPadPx)
            (pill.layoutParams as? ViewGroup.MarginLayoutParams)?.let { lp ->
                lp.setMargins(pillMarginPx, pillMarginPx, pillMarginPx, pillMarginPx)
                pill.layoutParams = lp
            }
        }
        avatarBottomPill?.let { pill ->
            pill.setPadding(bottomHPadPx, bottomVPadPx, bottomHPadPx, bottomVPadPx)
            (pill.layoutParams as? ViewGroup.MarginLayoutParams)?.let { lp ->
                lp.bottomMargin = pillMarginPx
                pill.layoutParams = lp
            }
        }

        listOfNotNull(btnAvatarMic, btnAvatarCancel, btnAvatarStop).forEach { btn ->
            btn.layoutParams = btn.layoutParams.apply {
                width = bottomBtnSizePx
                height = bottomBtnSizePx
            }
            btn.setPadding(bottomBtnPadPx, bottomBtnPadPx, bottomBtnPadPx, bottomBtnPadPx)
        }
        listOfNotNull(btnAvatarCancel, btnAvatarStop).forEach { btn ->
            (btn.layoutParams as? ViewGroup.MarginLayoutParams)?.let { lp ->
                lp.marginStart = bottomBtnSpacingPx
                btn.layoutParams = lp
            }
        }
        btnAvatarCollapse?.let { btn ->
            btn.layoutParams = btn.layoutParams.apply {
                width = topBtnSizePx
                height = topBtnSizePx
            }
            btn.setPadding(topBtnPadPx, topBtnPadPx, topBtnPadPx, topBtnPadPx)
        }
        btnAvatarScale?.setTextSize(TypedValue.COMPLEX_UNIT_SP, scaleTextSp)
        btnAvatarScale?.minHeight = topBtnSizePx
        btnAvatarScale?.setPadding(scaleHPadPx, 0, scaleHPadPx, 0)
    }

    private fun handleScreenGeometryChanged() {
        if (!attached) return
        if (!collapsed && avatarModelReady && !gpuFailed) {
            resizeAvatarAnchored(oldWidth = currentAvatarWidthPx, oldHeight = currentAvatarHeightPx)
        } else {
            clampCurrentPosition()
        }
    }

    private fun resizeAvatarAnchored(oldWidth: Int, oldHeight: Int) {
        val view = rootView ?: return
        val params = windowParams ?: return
        val (newW, newH) = computeCurrentOverlaySize()
        val prevW = if (oldWidth > 0) oldWidth else newW
        val prevH = if (oldHeight > 0) oldHeight else newH
        currentAvatarWidthPx = newW
        currentAvatarHeightPx = newH
        expandedContainer?.layoutParams = expandedContainer?.layoutParams?.apply {
            width = newW
            height = newH
        }
        val (nextX, nextY) = computeAnchoredPosition(params.x, params.y, prevW, prevH, newW, newH)
        params.x = nextX
        params.y = nextY
        updateLayoutSafely(view, params)
    }

    private fun computeCurrentOverlaySize(): Pair<Int, Int> {
        val metrics = windowManager.currentWindowMetrics
        val bounds = metrics.bounds
        val insets = metrics.windowInsets.getInsetsIgnoringVisibility(
            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
        )
        return FloatingAvatarMath.computeOverlaySize(
            preset = currentScale,
            screenWidthPx = bounds.width(),
            screenHeightPx = bounds.height(),
            insetLeft = insets.left,
            insetTop = insets.top,
            insetRight = insets.right,
            insetBottom = insets.bottom,
            density = appContext.resources.displayMetrics.density
        )
    }

    private fun computeAnchoredPosition(
        currentX: Int,
        currentY: Int,
        oldW: Int,
        oldH: Int,
        newW: Int,
        newH: Int
    ): Pair<Int, Int> {
        val metrics = windowManager.currentWindowMetrics
        val bounds = metrics.bounds
        val insets = metrics.windowInsets.getInsetsIgnoringVisibility(
            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
        )
        return FloatingAvatarMath.computeResizedPosition(
            currentX = currentX,
            currentY = currentY,
            oldWidth = oldW,
            oldHeight = oldH,
            newWidth = newW,
            newHeight = newH,
            screenWidth = bounds.width(),
            screenHeight = bounds.height(),
            insetLeft = insets.left,
            insetTop = insets.top,
            insetRight = insets.right,
            insetBottom = insets.bottom
        )
    }

    private fun clampCurrentPosition() {
        val view = rootView ?: return
        val params = windowParams ?: return
        if (!attached) return
        val currentMetrics = windowManager.currentWindowMetrics
        val screen = currentMetrics.bounds
        val insets = currentMetrics.windowInsets.getInsetsIgnoringVisibility(
            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()
        )
        val (clampedX, clampedY) = FloatingPillMath.clampToSafeBounds(
            x = params.x,
            y = params.y,
            overlayWidth = view.width,
            overlayHeight = view.height,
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
            updateLayoutSafely(view, params)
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
            params.x = cx
            params.y = cy
            applyPresentationMode()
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
            params.x = ex
            params.y = ey
            applyPresentationMode()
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
        renderController?.destroy()
        renderController = null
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
        fallbackStatusText?.text = state.statusText
        val micIcon = if (state.micMuted) R.drawable.ic_pill_mic_off else R.drawable.ic_pill_mic
        val micTint = ColorStateList.valueOf(
            if (state.micMuted) "#FF8A80".toColorInt() else Color.WHITE
        )
        val micCd = appContext.getString(
            if (state.micMuted) R.string.btn_unmute_mic else R.string.btn_mute_mic
        )
        listOf(btnAvatarMic, btnFallbackMic).forEach { btn ->
            btn?.setImageResource(micIcon)
            btn?.imageTintList = micTint
            btn?.contentDescription = micCd
        }

        val cancelVisibility = if (state.activityState == "tool_running") View.VISIBLE else View.GONE
        btnAvatarCancel?.visibility = cancelVisibility
        btnFallbackCancel?.visibility = cancelVisibility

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
        listOf(avatarStatusDot, fallbackStatusDot, collapsedStatusDot).forEach { dot ->
            (dot?.background?.mutate() as? GradientDrawable)?.setColor(dotColor)
        }
    }

    private fun cleanupRefs() {
        rootView = null
        expandedContainer = null
        fallbackPillContainer = null
        collapsedContainer = null
        textureView = null
        avatarTopLeftPill = null
        avatarTopRightPill = null
        avatarBottomPill = null
        avatarStatusDot = null
        fallbackStatusDot = null
        collapsedStatusDot = null
        fallbackStatusText = null
        btnAvatarScale = null
        btnAvatarCancel = null
        btnAvatarCollapse = null
        btnAvatarMic = null
        btnAvatarStop = null
        btnFallbackMic = null
        btnFallbackCancel = null
        btnFallbackStop = null
        btnFallbackCollapse = null
        windowParams = null
        renderController = null
        collapsed = false
        savedExpandedPos = null
        draggedWhileCollapsed = false
        userMovedOverlay = false
        positionedIn3dMode = false
        attached = false
    }

    private fun runOnMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            block()
        } else {
            mainHandler.post(block)
        }
    }

    private companion object {
        private val avatarIoExecutor = Executors.newSingleThreadExecutor { r ->
            Thread(r, "GewibuAvatarConfigIo").apply { isDaemon = true }
        }
    }
}
