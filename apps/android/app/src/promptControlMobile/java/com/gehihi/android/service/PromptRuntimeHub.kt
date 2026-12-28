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
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

object PromptRuntimeHub {
    private val _state = MutableStateFlow(PromptUiState())
    val state: StateFlow<PromptUiState> = _state.asStateFlow()

    private val lifecycleLock = Any()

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

    fun runTask(
        appContext: Context,
        instruction: String,
        config: PromptAgentConfig
    ): Result<Unit> = synchronized(lifecycleLock) {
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

        setTapIndicatorEnabled(config.showTapIndicator)
        setAllowAiToSeeOverlay(config.allowAiToSeeOverlay)

        if (!ensureInitialized(appContext.applicationContext)) {
            val message = "Không thể khởi tạo cầu nối native (lib${VariantIdentity.NATIVE_LIB_NAME}.so)."
            reportError(message)
            return Result.failure(IllegalStateException(message))
        }

        val rt = runtime ?: run {
            val message = "Runtime chưa sẵn sàng."
            reportError(message)
            return Result.failure(IllegalStateException(message))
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

        return try {
            rt.runTask(trimmedInstruction, config.toBridgeConfig())
            Result.success(Unit)
        } catch (t: Throwable) {
            val msg = t.message?.takeIf { it.isNotBlank() } ?: t.javaClass.simpleName
            reportError(msg)
            Result.failure(t)
        }
    }

    fun cancelTask() {
        val rt = runtime
        val nativeRunning = try {
            rt?.isRunning() == true
        } catch (_: Throwable) {
            false
        }
        if (!nativeRunning) {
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
            rt?.cancelTask()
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
            val nextLogs = (current.logs + PromptLogEntry(PromptLogKind.ERROR, message)).let { list ->
                if (list.size > MAX_PROMPT_LOG_ENTRIES) {
                    list.subList(list.size - MAX_PROMPT_LOG_ENTRIES, list.size)
                } else {
                    list
                }
            }
            current.copy(
                phase = PromptPhase.ERROR,
                statusText = message,
                activeTool = null,
                lastError = message,
                logs = nextLogs
            )
        }
    }

    private fun onNativeEvent(event: PromptBridgeEvent) {
        _state.update { current -> reducePromptState(current, event) }
    }
}
