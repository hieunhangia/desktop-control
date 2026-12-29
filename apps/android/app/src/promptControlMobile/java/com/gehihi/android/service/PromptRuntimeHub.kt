package com.gehihi.android.service

import android.content.Context
import com.gehihi.android.accessibility.AgentAccessibilityService
import com.gehihi.android.bridge.NativeBridge
import com.gehihi.android.bridge.PromptHostRequestDispatcher
import com.gehihi.android.config.PromptAgentConfig
import com.gehihi.android.config.VariantIdentity
import com.gehihi.android.system.AndroidSystemController
import com.gehihi.android.uniffi.PromptAndroidRuntime
import com.gehihi.android.uniffi.PromptBridgeEvent
import java.util.concurrent.atomic.AtomicLong
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

object PromptRuntimeHub {
    private val _state = MutableStateFlow(PromptUiState())
    val state: StateFlow<PromptUiState> = _state.asStateFlow()

    private val lifecycleLock = Any()
    private val launchSeq = AtomicLong(0L)
    private val cancelledSeq = AtomicLong(0L)

    @Volatile
    private var runtime: PromptAndroidRuntime? = null

    @Volatile
    private var overlayVisibilityHook: ((Boolean) -> Unit)? = null

    @Volatile
    private var tapIndicatorHook: ((Double, Double) -> Unit)? = null

    @Volatile
    private var tapIndicatorDismissHook: (() -> Unit)? = null

    @Volatile
    private var tapIndicatorEnabled: Boolean = true

    @Volatile
    private var allowAiToSeeOverlay: Boolean = false

    fun attachOverlayVisibilityHook(hook: ((Boolean) -> Unit)?) {
        overlayVisibilityHook = hook
    }

    fun setAllowAiToSeeOverlay(allowed: Boolean) {
        allowAiToSeeOverlay = allowed
    }

    fun isAllowAiToSeeOverlay(): Boolean = allowAiToSeeOverlay

    internal fun shouldHideFloatingOverlayForSnapshot(
        hidden: Boolean,
        allowAiToSeeOverlay: Boolean
    ): Boolean? = if (hidden) {
        if (!allowAiToSeeOverlay) true else null
    } else {
        false
    }

    fun attachTapIndicatorHooks(
        onShow: ((Double, Double) -> Unit)?,
        onDismiss: (() -> Unit)?
    ) {
        tapIndicatorHook = onShow
        tapIndicatorDismissHook = onDismiss
    }

    fun setTapIndicatorEnabled(enabled: Boolean) {
        tapIndicatorEnabled = enabled
        if (!enabled) {
            tapIndicatorDismissHook?.invoke()
        }
    }

    @Synchronized
    fun ensureInitialized(appContext: Context): Boolean {
        if (runtime != null) {
            return true
        }
        if (!NativeBridge.ensureLoaded()) {
            return false
        }

        val ctx = appContext.applicationContext
        if (!NativeBridge.nativeInitAndroidContext(ctx)) {
            return false
        }

        return try {
            val bridgeDispatcher = PromptHostRequestDispatcher(
                accessibilityProvider = { AgentAccessibilityService.instance },
                systemActions = AndroidSystemController(ctx),
                onSnapshotOverlayVisibility = { hidden -> overlayVisibilityHook?.invoke(hidden) },
                onTapIndicator = { x, y ->
                    if (tapIndicatorEnabled) {
                        tapIndicatorHook?.invoke(x, y)
                    }
                },
                onBridgeEvent = { onNativeEvent(it) }
            )
            val created = PromptAndroidRuntime(bridgeDispatcher)
            runtime = created
            true
        } catch (_: Throwable) {
            false
        }
    }

    fun prepareTaskLaunch(): Long = launchSeq.incrementAndGet()

    fun isLaunchCancelled(token: Long): Boolean = token <= cancelledSeq.get()

    fun isNativeRunning(): Boolean = try {
        runtime?.isRunning() == true
    } catch (_: Throwable) {
        false
    }

    private fun resetActiveStateToCancelled() {
        _state.update { current ->
            if (current.isActive) {
                current.copy(
                    phase = PromptPhase.IDLE,
                    statusText = "Đã hủy.",
                    activeTool = null
                )
            } else {
                current
            }
        }
    }

    fun forceIdleOnCancelTimeout() {
        _state.update { current ->
            if (current.phase == PromptPhase.CANCELLING) {
                current.copy(
                    phase = PromptPhase.IDLE,
                    statusText = "Đã hủy.",
                    activeTool = null
                )
            } else {
                current
            }
        }
    }

    fun runTask(
        appContext: Context,
        instruction: String,
        config: PromptAgentConfig,
        launchToken: Long? = null
    ): Result<Unit> {
        val trimmedInstruction = instruction.trim()
        if (trimmedInstruction.isEmpty()) {
            val message = "Vui lòng nhập lệnh cần thực hiện."
            reportError(message)
            return Result.failure(IllegalArgumentException(message))
        }

        val validationErrors = config.validate()
        if (validationErrors.isNotEmpty()) {
            val message = validationErrors.joinToString("\n")
            reportError(message)
            return Result.failure(IllegalArgumentException(message))
        }

        val effectiveToken = launchToken ?: prepareTaskLaunch()
        if (isLaunchCancelled(effectiveToken)) {
            resetActiveStateToCancelled()
            return Result.failure(IllegalStateException("Cancelled before start"))
        }

        setTapIndicatorEnabled(config.showTapIndicator)
        setAllowAiToSeeOverlay(config.allowAiToSeeOverlay)

        if (!ensureInitialized(appContext.applicationContext)) {
            val message = "Không thể khởi tạo cầu nối native (lib${VariantIdentity.NATIVE_LIB_NAME}.so)."
            reportError(message)
            return Result.failure(IllegalStateException(message))
        }

        return synchronized(lifecycleLock) {
            if (effectiveToken <= cancelledSeq.get()) {
                resetActiveStateToCancelled()
                return@synchronized Result.failure(IllegalStateException("Cancelled before start"))
            }

            val rt = runtime ?: run {
                val message = "Runtime chưa sẵn sàng."
                reportError(message)
                return@synchronized Result.failure(IllegalStateException(message))
            }

            _state.update {
                it.copy(
                    phase = PromptPhase.RUNNING,
                    statusText = "Đang khởi chạy lệnh...",
                    currentStep = 0,
                    maxSteps = config.maxSteps,
                    activeTool = null,
                    lastError = null
                )
            }

            try {
                rt.runTask(trimmedInstruction, config.toBridgeConfig())
                if (effectiveToken <= cancelledSeq.get()) {
                    _state.update { current ->
                        if (current.phase == PromptPhase.RUNNING || current.phase == PromptPhase.IDLE) {
                            current.copy(
                                phase = PromptPhase.CANCELLING,
                                statusText = "Đang hủy lệnh..."
                            )
                        } else {
                            current
                        }
                    }
                    try {
                        rt.cancelTask()
                    } catch (_: Throwable) {
                        // Best-effort cancellation.
                    }
                    return@synchronized Result.failure(IllegalStateException("Cancelled during start"))
                }
                Result.success(Unit)
            } catch (t: Throwable) {
                val msg = t.message?.takeIf { it.isNotBlank() } ?: t.javaClass.simpleName
                reportError(msg)
                Result.failure(t)
            }
        }
    }

    fun cancelTask() {
        cancelledSeq.updateAndGet { maxOf(it, launchSeq.get()) }
        if (!isNativeRunning()) {
            resetActiveStateToCancelled()
            return
        }
        _state.update { current ->
            if (current.phase == PromptPhase.RUNNING) {
                current.copy(
                    phase = PromptPhase.CANCELLING,
                    statusText = "Đang hủy lệnh..."
                )
            } else {
                current
            }
        }
        try {
            runtime?.cancelTask()
        } catch (_: Throwable) {
            // Best-effort cancellation.
        }
    }

    fun clearLogs() {
        _state.update { current ->
            current.copy(logs = emptyList())
        }
    }

    fun reportError(message: String) {
        _state.update { current ->
            current.copy(
                phase = PromptPhase.ERROR,
                statusText = message,
                activeTool = null,
                lastError = message,
                logs = current.logs.appendCapped(PromptLogEntry(PromptLogKind.ERROR, message))
            )
        }
    }

    private fun onNativeEvent(event: PromptBridgeEvent) {
        _state.update { current -> reducePromptState(current, event) }
    }
}
