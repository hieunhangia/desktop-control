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
import com.gehihi.android.config.PromptAgentConfigStore
import com.gehihi.android.config.VariantIdentity
import com.gehihi.android.overlay.PromptFloatingPillOverlay
import com.gehihi.android.overlay.TapIndicatorOverlay
import com.gehihi.android.ui.MainActivity
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

class PromptForegroundService : Service() {

    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private lateinit var configStore: PromptAgentConfigStore
    private lateinit var notificationManager: NotificationManager
    private var pillOverlay: PromptFloatingPillOverlay? = null
    private var tapIndicatorOverlay: TapIndicatorOverlay? = null
    private var stateObserverJob: Job? = null
    private var taskJob: Job? = null
    private var cancelFallbackJob: Job? = null
    private var taskActiveInService: Boolean = false
    private var sawActivePhase: Boolean = false
    @Volatile
    private var shuttingDown: Boolean = false
    private var lastNotifiedPhase: PromptPhase? = null
    private var lastNotifiedStatusText: String? = null

    companion object {
        private const val TAG = "PromptForegroundService"
        private const val CANCEL_FALLBACK_TIMEOUT_MS = 3500L

        const val CHANNEL_ID = VariantIdentity.NOTIFICATION_CHANNEL_ID
        const val NOTIFICATION_ID = 2001

        const val ACTION_RUN_TASK = "${VariantIdentity.ACTION_PREFIX}.RUN_TASK"
        const val ACTION_CANCEL = "${VariantIdentity.ACTION_PREFIX}.CANCEL"
        const val EXTRA_INSTRUCTION = "extra_instruction"

        fun runTask(context: Context, instruction: String) {
            val intent = Intent(context, PromptForegroundService::class.java)
                .setAction(ACTION_RUN_TASK)
                .putExtra(EXTRA_INSTRUCTION, instruction)
            try {
                ContextCompat.startForegroundService(context, intent)
            } catch (e: SecurityException) {
                Log.w(TAG, "Không thể khởi động foreground service (SecurityException)", e)
                PromptRuntimeHub.reportError(context.getString(R.string.err_start_service_failed))
            } catch (e: IllegalStateException) {
                Log.w(TAG, "Không thể khởi động foreground service (IllegalStateException)", e)
                PromptRuntimeHub.reportError(context.getString(R.string.err_start_service_failed))
            }
        }

        fun cancel(context: Context) {
            val intent = Intent(context, PromptForegroundService::class.java).setAction(ACTION_CANCEL)
            try {
                context.startService(intent)
            } catch (e: IllegalStateException) {
                Log.w(TAG, "startService(ACTION_CANCEL) thất bại, hủy trực tiếp runtime", e)
                PromptRuntimeHub.cancelTask()
            } catch (e: SecurityException) {
                Log.w(TAG, "startService(ACTION_CANCEL) bị từ chối, hủy trực tiếp runtime", e)
                PromptRuntimeHub.cancelTask()
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        configStore = PromptAgentConfigStore(applicationContext)
        notificationManager =
            getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        ensureNotificationChannel()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_RUN_TASK -> {
                val instruction = intent.getStringExtra(EXTRA_INSTRUCTION).orEmpty()
                handleRunTask(instruction)
            }
            ACTION_CANCEL -> handleCancel()
        }
        return START_NOT_STICKY
    }

    private fun handleRunTask(instruction: String) {
        if (taskActiveInService || PromptRuntimeHub.state.value.isActive) {
            return
        }

        val initialState = PromptRuntimeHub.state.value.copy(
            phase = PromptPhase.RUNNING,
            statusText = getString(R.string.status_starting_task)
        )

        try {
            ServiceCompat.startForeground(
                this,
                NOTIFICATION_ID,
                buildNotification(initialState),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC
            )
        } catch (e: SecurityException) {
            Log.w(TAG, "startForeground bị từ chối (SecurityException)", e)
            PromptRuntimeHub.reportError(getString(R.string.err_start_service_failed))
            stopSelf()
            return
        } catch (e: IllegalStateException) {
            Log.w(TAG, "startForeground bị từ chối (IllegalStateException)", e)
            PromptRuntimeHub.reportError(getString(R.string.err_start_service_failed))
            stopSelf()
            return
        }

        taskActiveInService = true
        sawActivePhase = false
        lastNotifiedPhase = initialState.phase
        lastNotifiedStatusText = initialState.statusText
        cancelFallbackJob?.cancel()
        cancelFallbackJob = null
        shuttingDown = false

        val config = configStore.load()
        val indicator = tapIndicatorOverlay ?: TapIndicatorOverlay(applicationContext).also {
            tapIndicatorOverlay = it
        }
        PromptRuntimeHub.setTapIndicatorEnabled(config.showTapIndicator)
        PromptRuntimeHub.setAllowAiToSeeOverlay(config.allowAiToSeeOverlay)

        val overlay = pillOverlay ?: PromptFloatingPillOverlay(
            context = applicationContext,
            onStop = { handleCancel() }
        ).also { pillOverlay = it }
        overlay.show()

        PromptRuntimeHub.attachOverlayVisibilityHook { hidden ->
            PromptRuntimeHub.shouldHideFloatingOverlayForSnapshot(
                hidden = hidden,
                allowAiToSeeOverlay = PromptRuntimeHub.isAllowAiToSeeOverlay()
            )?.let { pillOverlay?.setTemporarilyHiddenSync(it) }
            tapIndicatorOverlay?.setTemporarilyHiddenSync(hidden)
        }
        PromptRuntimeHub.attachTapIndicatorHooks(
            onShow = { x, y -> indicator.showTap(x, y) },
            onDismiss = { indicator.dismiss() }
        )

        observeState()

        val token = PromptRuntimeHub.prepareTaskLaunch()
        taskJob?.cancel()
        taskJob = serviceScope.launch(Dispatchers.IO) {
            val result = PromptRuntimeHub.runTask(
                appContext = applicationContext,
                instruction = instruction,
                config = config,
                launchToken = token
            )
            withContext(Dispatchers.Main.immediate) {
                if (result.isFailure) {
                    shutdownService()
                } else {
                    sawActivePhase = true
                    if (!PromptRuntimeHub.state.value.isActive) {
                        shutdownService()
                    }
                }
            }
        }
    }

    private fun handleCancel() {
        cancelFallbackJob?.cancel()
        cancelFallbackJob = serviceScope.launch(Dispatchers.IO) {
            PromptRuntimeHub.cancelTask()
            if (!PromptRuntimeHub.state.value.isActive) {
                withContext(Dispatchers.Main.immediate) {
                    if (!shuttingDown) {
                        shutdownService()
                    }
                }
                return@launch
            }
            delay(CANCEL_FALLBACK_TIMEOUT_MS)
            if (!shuttingDown && PromptRuntimeHub.state.value.isActive) {
                PromptRuntimeHub.cancelTask()
                PromptRuntimeHub.forceIdleOnCancelTimeout()
                withContext(Dispatchers.Main.immediate) {
                    if (!shuttingDown) {
                        shutdownService()
                    }
                }
            }
        }
    }

    private fun observeState() {
        stateObserverJob?.cancel()
        stateObserverJob = serviceScope.launch {
            PromptRuntimeHub.state.collectLatest { state ->
                if (state.isActive) {
                    sawActivePhase = true
                }
                if (state.phase != lastNotifiedPhase || state.statusText != lastNotifiedStatusText) {
                    lastNotifiedPhase = state.phase
                    lastNotifiedStatusText = state.statusText
                    notificationManager.notify(NOTIFICATION_ID, buildNotification(state))
                }
                pillOverlay?.updateState(state)
                if (shouldShutdownPromptService(sawActivePhase, shuttingDown, state)) {
                    shutdownService()
                }
            }
        }
    }

    private fun shutdownService() {
        if (shuttingDown) {
            return
        }
        shuttingDown = true
        taskActiveInService = false
        sawActivePhase = false
        lastNotifiedPhase = null
        lastNotifiedStatusText = null
        cancelFallbackJob?.cancel()
        cancelFallbackJob = null
        taskJob?.cancel()
        taskJob = null
        stateObserverJob?.cancel()
        stateObserverJob = null

        PromptRuntimeHub.attachOverlayVisibilityHook(null)
        PromptRuntimeHub.attachTapIndicatorHooks(null, null)
        tapIndicatorOverlay?.dismiss()
        tapIndicatorOverlay = null
        pillOverlay?.hide()
        pillOverlay = null

        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        if (taskActiveInService && !shuttingDown) {
            PromptRuntimeHub.cancelTask()
        }
        cancelFallbackJob?.cancel()
        cancelFallbackJob = null
        sawActivePhase = false
        taskJob?.cancel()
        taskJob = null
        stateObserverJob?.cancel()
        stateObserverJob = null
        PromptRuntimeHub.attachOverlayVisibilityHook(null)
        PromptRuntimeHub.attachTapIndicatorHooks(null, null)
        tapIndicatorOverlay?.dismiss()
        tapIndicatorOverlay = null
        pillOverlay?.hide()
        pillOverlay = null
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

    private fun buildNotification(state: PromptUiState): Notification {
        val openAppIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val contentPendingIntent = PendingIntent.getActivity(
            this,
            0,
            openAppIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        val cancelIntent = Intent(this, PromptForegroundService::class.java).setAction(ACTION_CANCEL)
        val cancelPendingIntent = PendingIntent.getService(
            this,
            1,
            cancelIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )

        return NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_menu_send)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(state.statusText)
            .setContentIntent(contentPendingIntent)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .addAction(0, getString(R.string.pill_stop), cancelPendingIntent)
            .build()
    }
}
