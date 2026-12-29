package com.gehihi.android.service

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationCompat
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import com.gehihi.android.R
import com.gehihi.android.accessibility.AgentAccessibilityService
import com.gehihi.android.config.AgentConfigStore
import com.gehihi.android.config.VariantIdentity
import com.gehihi.android.overlay.AgentOverlay
import com.gehihi.android.overlay.AgentOverlayFactory
import com.gehihi.android.overlay.TapIndicatorOverlay
import com.gehihi.android.ui.MainActivity
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.concurrent.Executors

class AgentForegroundService : Service() {

    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private lateinit var configStore: AgentConfigStore
    private lateinit var notificationManager: NotificationManager
    private var agentOverlay: AgentOverlay? = null
    private var tapIndicatorOverlay: TapIndicatorOverlay? = null
    private var stateObserverJob: Job? = null
    private var screenStreamJob: Job? = null
    private var sessionActiveInService: Boolean = false
    private var sawActivePhase: Boolean = false
    private var shuttingDown: Boolean = false

    companion object {
        private const val TAG = "AgentForegroundService"
        private val shutdownExecutor = Executors.newSingleThreadExecutor { r ->
            Thread(r, "AgentShutdown").apply { isDaemon = true }
        }
        private const val STREAM_INTERVAL_MS = 1000L
        private const val STREAM_ERROR_BACKOFF_MS = 500L
        private const val STREAM_MAX_DIMENSION = 768
        private const val STREAM_JPEG_QUALITY = 70

        const val CHANNEL_ID = VariantIdentity.NOTIFICATION_CHANNEL_ID
        const val NOTIFICATION_ID = 1001

        const val ACTION_START = "${VariantIdentity.ACTION_PREFIX}.START"
        const val ACTION_STOP = "${VariantIdentity.ACTION_PREFIX}.STOP"
        const val ACTION_TOGGLE_MIC = "${VariantIdentity.ACTION_PREFIX}.TOGGLE_MIC"
        const val ACTION_SET_SCREEN_ACTIVE = "${VariantIdentity.ACTION_PREFIX}.SET_SCREEN_ACTIVE"
        const val ACTION_CANCEL_TOOLS = "${VariantIdentity.ACTION_PREFIX}.CANCEL_TOOLS"
        const val EXTRA_SCREEN_ACTIVE = "extra_screen_active"

        fun start(context: Context) {
            val intent = Intent(context, AgentForegroundService::class.java).setAction(ACTION_START)
            try {
                ContextCompat.startForegroundService(context, intent)
            } catch (e: SecurityException) {
                Log.w(TAG, "Không thể khởi động foreground service (SecurityException)", e)
                AgentRuntimeHub.reportError(context.getString(R.string.err_start_service_failed))
            } catch (e: IllegalStateException) {
                Log.w(TAG, "Không thể khởi động foreground service (IllegalStateException)", e)
                AgentRuntimeHub.reportError(context.getString(R.string.err_start_service_failed))
            }
        }

        fun stop(context: Context) {
            val intent = Intent(context, AgentForegroundService::class.java).setAction(ACTION_STOP)
            try {
                context.startService(intent)
            } catch (e: IllegalStateException) {
                Log.w(TAG, "startService(ACTION_STOP) thất bại, dừng trực tiếp runtime", e)
                shutdownExecutor.execute {
                    AgentRuntimeHub.stopSession(preserveErrorState = false)
                }
            } catch (e: SecurityException) {
                Log.w(TAG, "startService(ACTION_STOP) bị từ chối, dừng trực tiếp runtime", e)
                shutdownExecutor.execute {
                    AgentRuntimeHub.stopSession(preserveErrorState = false)
                }
            }
        }

        fun toggleMic(context: Context) {
            val intent =
                Intent(context, AgentForegroundService::class.java).setAction(ACTION_TOGGLE_MIC)
            startActionSafely(context, intent, "ACTION_TOGGLE_MIC")
        }

        fun setScreenActive(context: Context, active: Boolean) {
            val intent = Intent(context, AgentForegroundService::class.java)
                .setAction(ACTION_SET_SCREEN_ACTIVE)
                .putExtra(EXTRA_SCREEN_ACTIVE, active)
            startActionSafely(context, intent, "ACTION_SET_SCREEN_ACTIVE")
        }

        fun cancelActiveTools(context: Context) {
            val intent =
                Intent(context, AgentForegroundService::class.java).setAction(ACTION_CANCEL_TOOLS)
            startActionSafely(context, intent, "ACTION_CANCEL_TOOLS")
        }

        private fun startActionSafely(context: Context, intent: Intent, label: String) {
            try {
                context.startService(intent)
            } catch (e: IllegalStateException) {
                Log.w(TAG, "Bỏ qua $label do không thể gọi startService: ${e.javaClass.simpleName}")
            } catch (e: SecurityException) {
                Log.w(TAG, "Bỏ qua $label do bị từ chối quyền: ${e.javaClass.simpleName}")
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        configStore = AgentConfigStore(applicationContext)
        notificationManager =
            getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        ensureNotificationChannel()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_START -> handleStart()
            ACTION_STOP -> shutdownService(resetToIdle = true)
            ACTION_TOGGLE_MIC -> handleToggleMic()
            ACTION_SET_SCREEN_ACTIVE -> {
                val active = intent.getBooleanExtra(EXTRA_SCREEN_ACTIVE, true)
                serviceScope.launch(Dispatchers.IO) {
                    AgentRuntimeHub.setScreenActive(active)
                }
            }
            ACTION_CANCEL_TOOLS -> {
                serviceScope.launch(Dispatchers.IO) {
                    AgentRuntimeHub.cancelActiveTools()
                }
            }
        }
        return START_NOT_STICKY
    }

    private fun handleStart() {
        val currentPhase = AgentRuntimeHub.state.value.phase
        if (sessionActiveInService || currentPhase == SessionPhase.STARTING || currentPhase == SessionPhase.RUNNING) {
            return
        }

        val initialState = AgentRuntimeHub.state.value.copy(
            phase = SessionPhase.STARTING,
            statusText = getString(R.string.status_starting)
        )

        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                buildNotification(initialState),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE
            )
        } catch (_: SecurityException) {
            AgentRuntimeHub.reportError(getString(R.string.err_missing_mic_permission))
            stopSelf()
            return
        } catch (e: IllegalStateException) {
            Log.w(TAG, "startForeground bị hệ thống từ chối: ${e.javaClass.simpleName}", e)
            AgentRuntimeHub.reportError(getString(R.string.err_start_service_failed))
            stopSelf()
            return
        }

        sessionActiveInService = true
        sawActivePhase = false
        shuttingDown = false

        val config = configStore.load()

        val indicator = tapIndicatorOverlay ?: TapIndicatorOverlay(applicationContext).also {
            tapIndicatorOverlay = it
        }
        AgentRuntimeHub.setTapIndicatorEnabled(config.showTapIndicator)
        AgentRuntimeHub.setAllowAiToSeeOverlay(config.allowAiToSeeOverlay)

        val overlay = agentOverlay ?: AgentOverlayFactory.create(
            context = applicationContext,
            config = config,
            onMicToggle = { handleToggleMic() },
            onCancelTools = {
                serviceScope.launch(Dispatchers.IO) {
                    AgentRuntimeHub.cancelActiveTools()
                }
            },
            onStop = { shutdownService(resetToIdle = true) }
        ).also { agentOverlay = it }
        overlay.show()
        AgentRuntimeHub.attachOverlayVisibilityHook { hidden ->
            applyOverlayHiddenForSnapshot(hidden)
        }
        AgentRuntimeHub.attachConfigUpdateHook { updated ->
            agentOverlay?.onConfigUpdated(updated)
        }
        AgentRuntimeHub.attachTapIndicatorHooks(
            onShow = { x, y -> indicator.showTap(x, y) },
            onDismiss = { indicator.dismiss() }
        )

        observeState()
        startScreenStream()

        serviceScope.launch(Dispatchers.IO) {
            overlay.prepareBeforeSessionStart(config)
            val result = AgentRuntimeHub.startSession(applicationContext, config)
            if (result.isFailure) {
                withContext(Dispatchers.Main.immediate) {
                    shutdownService(resetToIdle = false)
                }
            }
        }
    }

    private fun handleToggleMic() {
        val targetMuted = !AgentRuntimeHub.state.value.micMuted
        serviceScope.launch(Dispatchers.IO) {
            AgentRuntimeHub.setMicMuted(targetMuted)
        }
    }

    private fun observeState() {
        stateObserverJob?.cancel()
        stateObserverJob = serviceScope.launch {
            AgentRuntimeHub.state.collectLatest { state ->
                if (state.phase == SessionPhase.STARTING || state.phase == SessionPhase.RUNNING) {
                    sawActivePhase = true
                }

                notificationManager.notify(NOTIFICATION_ID, buildNotification(state))
                agentOverlay?.updateState(state)

                if (sawActivePhase &&
                    !shuttingDown &&
                    (state.phase == SessionPhase.IDLE || state.phase == SessionPhase.ERROR)
                ) {
                    shutdownService(resetToIdle = false)
                }
            }
        }
    }

    private fun applyOverlayHiddenForSnapshot(hidden: Boolean) {
        AgentRuntimeHub.shouldHideFloatingOverlayForSnapshot(
            hidden = hidden,
            allowAiToSeeOverlay = AgentRuntimeHub.isAllowAiToSeeOverlay()
        )?.let { agentOverlay?.setTemporarilyHiddenSync(it) }
        tapIndicatorOverlay?.setTemporarilyHiddenSync(hidden)
    }

    private fun startScreenStream() {
        screenStreamJob?.cancel()
        screenStreamJob = serviceScope.launch(Dispatchers.IO) {
            while (isActive && !shuttingDown) {
                val tickStart = System.currentTimeMillis()
                val current = AgentRuntimeHub.state.value
                val acc = AgentAccessibilityService.instance
                if (shouldCapturePeriodicScreenFrame(current) && acc != null) {
                    try {
                        val snap = try {
                            applyOverlayHiddenForSnapshot(true)
                            acc.captureRawSnapshot(
                                maxDimension = STREAM_MAX_DIMENSION,
                                jpegQuality = STREAM_JPEG_QUALITY
                            )
                        } finally {
                            applyOverlayHiddenForSnapshot(false)
                        }
                        AgentRuntimeHub.sendVideoFrame(snap.mimeType, snap.jpegBytes)
                    } catch (ce: CancellationException) {
                        throw ce
                    } catch (t: Throwable) {
                        Log.w(TAG, "Bỏ qua khung hình stream do lỗi tạm thời: ${t.javaClass.simpleName}")
                        delay(STREAM_ERROR_BACKOFF_MS)
                    }
                }
                val elapsed = System.currentTimeMillis() - tickStart
                val remaining = (STREAM_INTERVAL_MS - elapsed).coerceAtLeast(100L)
                delay(remaining)
            }
        }
    }

    private fun shutdownService(resetToIdle: Boolean) {
        if (shuttingDown) {
            return
        }
        shuttingDown = true
        sessionActiveInService = false
        screenStreamJob?.cancel()
        screenStreamJob = null
        stateObserverJob?.cancel()
        stateObserverJob = null

        AgentRuntimeHub.attachOverlayVisibilityHook(null)
        AgentRuntimeHub.attachConfigUpdateHook(null)
        AgentRuntimeHub.attachTapIndicatorHooks(null, null)
        tapIndicatorOverlay?.dismiss()
        tapIndicatorOverlay = null
        agentOverlay?.hide()
        agentOverlay = null

        shutdownExecutor.execute {
            AgentRuntimeHub.stopSession(preserveErrorState = !resetToIdle)
        }

        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        screenStreamJob?.cancel()
        screenStreamJob = null
        AgentRuntimeHub.attachOverlayVisibilityHook(null)
        AgentRuntimeHub.attachConfigUpdateHook(null)
        AgentRuntimeHub.attachTapIndicatorHooks(null, null)
        tapIndicatorOverlay?.dismiss()
        tapIndicatorOverlay = null
        agentOverlay?.hide()
        agentOverlay = null
        stateObserverJob?.cancel()
        stateObserverJob = null
        if (sessionActiveInService && !shuttingDown) {
            shuttingDown = true
            sessionActiveInService = false
            shutdownExecutor.execute {
                AgentRuntimeHub.stopSession()
            }
        }
        serviceScope.cancel()
        super.onDestroy()
    }

    private fun ensureNotificationChannel() {
        val channel = NotificationChannel(
            CHANNEL_ID,
            getString(R.string.notification_channel_name),
            NotificationManager.IMPORTANCE_LOW
        ).apply {
            description = getString(R.string.notification_channel_desc)
            setShowBadge(false)
        }
        notificationManager.createNotificationChannel(channel)
    }

    private fun buildNotification(state: AgentSessionUiState): Notification {
        val openAppIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val contentPendingIntent = PendingIntent.getActivity(
            this,
            0,
            openAppIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val micIntent = Intent(this, AgentForegroundService::class.java).setAction(ACTION_TOGGLE_MIC)
        val micPendingIntent = PendingIntent.getService(
            this,
            1,
            micIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val stopIntent = Intent(this, AgentForegroundService::class.java).setAction(ACTION_STOP)
        val stopPendingIntent = PendingIntent.getService(
            this,
            2,
            stopIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val micLabel = getString(
            if (state.micMuted) R.string.btn_unmute_mic else R.string.btn_mute_mic
        )

        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_btn_speak_now)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(state.statusText)
            .setContentIntent(contentPendingIntent)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .addAction(0, micLabel, micPendingIntent)
            .addAction(0, getString(R.string.pill_stop), stopPendingIntent)
            .build()
    }
}
