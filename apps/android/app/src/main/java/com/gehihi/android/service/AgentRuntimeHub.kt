package com.gehihi.android.service

import android.content.Context
import com.gehihi.android.accessibility.AgentAccessibilityService
import com.gehihi.android.bridge.HostRequestDispatcher
import com.gehihi.android.bridge.NativeBridge
import com.gehihi.android.config.AgentConfig
import com.gehihi.android.config.VariantIdentity
import com.gehihi.android.system.AndroidSystemController
import com.gehihi.android.uniffi.AndroidBridgeEvent
import com.gehihi.android.uniffi.AndroidRuntime
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update

object AgentRuntimeHub {
    private val _state = MutableStateFlow(AgentSessionUiState())
    val state: StateFlow<AgentSessionUiState> = _state.asStateFlow()

    private val lifecycleLock = Any()

    @Volatile
    private var runtime: AndroidRuntime? = null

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

    @Volatile
    private var configUpdateHook: ((AgentConfig) -> Unit)? = null

    fun attachOverlayVisibilityHook(hook: ((Boolean) -> Unit)?) {
        overlayVisibilityHook = hook
    }

    fun attachConfigUpdateHook(hook: ((AgentConfig) -> Unit)?) {
        configUpdateHook = hook
    }

    fun notifyConfigUpdated(config: AgentConfig) {
        configUpdateHook?.invoke(config)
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
            val bridgeDispatcher = HostRequestDispatcher(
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
            val created = AndroidRuntime(bridgeDispatcher)
            runtime = created
            true
        } catch (_: Throwable) {
            false
        }
    }

    fun getOrInitRuntime(appContext: Context): AndroidRuntime? =
        if (ensureInitialized(appContext.applicationContext)) runtime else null

    fun startSession(appContext: Context, config: AgentConfig): Result<Unit> =
        synchronized(lifecycleLock) {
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
                    phase = SessionPhase.STARTING,
                    statusText = "Đang kết nối trợ lý...",
                    activityState = "idle",
                    activeTool = null,
                    playing = false,
                    micMuted = false,
                    screenActive = true,
                    stopped = false,
                    lastError = null
                )
            }

            try {
                rt.startSession(config.toBridgeConfig())
                Result.success(Unit)
            } catch (t: Throwable) {
                val msg = t.message?.takeIf { it.isNotBlank() } ?: t.javaClass.simpleName
                reportError(msg)
                Result.failure(t)
            }
        }

    fun stopSession(preserveErrorState: Boolean = false) = synchronized(lifecycleLock) {
        runtime?.stopSession()
        if (!preserveErrorState) {
            _state.update {
                it.copy(
                    phase = SessionPhase.IDLE,
                    statusText = "Đã dừng.",
                    activityState = "idle",
                    activeTool = null,
                    playing = false,
                    stopped = true,
                    lastError = null
                )
            }
        }
    }

    fun setMicMuted(muted: Boolean): Result<Unit> {
        val rt = runtime ?: return Result.failure(IllegalStateException("Trợ lý chưa được khởi tạo."))
        return try {
            rt.setMicMuted(muted)
            Result.success(Unit)
        } catch (t: Throwable) {
            Result.failure(t)
        }
    }

    fun setScreenActive(active: Boolean): Result<Unit> {
        val rt = runtime ?: return Result.failure(IllegalStateException("Trợ lý chưa được khởi tạo."))
        return try {
            rt.setScreenActive(active)
            Result.success(Unit)
        } catch (t: Throwable) {
            Result.failure(t)
        }
    }

    fun cancelActiveTools(): Result<Unit> {
        val rt = runtime ?: return Result.failure(IllegalStateException("Trợ lý chưa được khởi tạo."))
        return try {
            rt.cancelActiveTools()
            Result.success(Unit)
        } catch (t: Throwable) {
            Result.failure(t)
        }
    }

    fun sendVideoFrame(mimeType: String, data: ByteArray): Boolean {
        val rt = runtime ?: return false
        if (_state.value.phase != SessionPhase.RUNNING) {
            return false
        }
        return try {
            rt.sendVideoFrame(mimeType, data)
        } catch (_: Throwable) {
            false
        }
    }

    fun resetErrorIfIdle() {
        _state.update { current ->
            if (current.phase == SessionPhase.ERROR) {
                current.copy(
                    phase = SessionPhase.IDLE,
                    statusText = "Chưa hoạt động",
                    stopped = false,
                    lastError = null
                )
            } else {
                current
            }
        }
    }

    fun reportError(message: String) {
        _state.update {
            it.copy(
                phase = SessionPhase.ERROR,
                statusText = message,
                lastError = message,
                activityState = "idle",
                activeTool = null,
                playing = false,
                stopped = false
            )
        }
    }

    private fun onNativeEvent(event: AndroidBridgeEvent) {
        _state.update { current -> reduceSessionState(current, event) }
    }
}
