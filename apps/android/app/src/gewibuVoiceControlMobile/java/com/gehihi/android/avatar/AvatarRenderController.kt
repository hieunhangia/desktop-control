package com.gehihi.android.avatar

import android.graphics.SurfaceTexture
import android.os.Handler
import android.os.Looper
import android.view.Choreographer
import android.view.Surface
import android.view.TextureView
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.RejectedExecutionException
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

internal class AvatarRenderController(
    private val density: Float,
    private val onGpuFailure: () -> Unit
) : TextureView.SurfaceTextureListener, Choreographer.FrameCallback {

    private val mainHandler = Handler(Looper.getMainLooper())
    private val choreographer = Choreographer.getInstance()
    private val gpuExecutor: ExecutorService = Executors.newSingleThreadExecutor { r ->
        Thread(r, "GewibuAvatarGpu").apply { isDaemon = true }
    }

    private val frameInFlight = AtomicBoolean(false)

    // Accessed strictly on gpuExecutor.
    private var rendererHandle: Long = 0L

    @Volatile
    private var surfaceAttached: Boolean = false

    @Volatile
    private var paused: Boolean = false

    @Volatile
    private var destroyed: Boolean = false

    @Volatile
    private var schedulingActive: Boolean = false

    @Volatile
    private var nextAllowedFrameNanos: Long = 0L

    override fun onSurfaceTextureAvailable(surfaceTexture: SurfaceTexture, width: Int, height: Int) {
        if (destroyed) return
        val surface = Surface(surfaceTexture)
        val safeDensity = if (density.isFinite() && density > 0f) density else 1f
        val submitted = submitGpu {
            try {
                if (destroyed) return@submitGpu
                if (!AvatarNativeBridge.ensureLoaded()) {
                    surfaceAttached = false
                    notifyGpuFailureOnMain()
                    return@submitGpu
                }
                if (rendererHandle == 0L) {
                    rendererHandle = AvatarNativeBridge.nativeCreateRenderer()
                }
                val handle = rendererHandle
                if (handle == 0L) {
                    surfaceAttached = false
                    notifyGpuFailureOnMain()
                    return@submitGpu
                }
                val ok = AvatarNativeBridge.nativeAttachSurface(
                    handle = handle,
                    surface = surface,
                    width = width.coerceAtLeast(1),
                    height = height.coerceAtLeast(1),
                    density = safeDensity
                )
                if (!ok) {
                    surfaceAttached = false
                    notifyGpuFailureOnMain()
                } else {
                    surfaceAttached = true
                    nextAllowedFrameNanos = 0L
                    mainHandler.post {
                        if (!paused && !destroyed && surfaceAttached) {
                            startScheduling()
                        }
                    }
                }
            } finally {
                surface.release()
            }
        }
        if (!submitted) {
            surface.release()
        }
    }

    override fun onSurfaceTextureSizeChanged(surfaceTexture: SurfaceTexture, width: Int, height: Int) {
        if (destroyed || !surfaceAttached) return
        val safeDensity = if (density.isFinite() && density > 0f) density else 1f
        submitGpu {
            val handle = rendererHandle
            if (!destroyed && surfaceAttached && handle != 0L) {
                val ok = AvatarNativeBridge.nativeResizeSurface(
                    handle = handle,
                    width = width.coerceAtLeast(1),
                    height = height.coerceAtLeast(1),
                    density = safeDensity
                )
                if (!ok) {
                    AvatarNativeBridge.nativeDetachSurface(handle)
                    surfaceAttached = false
                    notifyGpuFailureOnMain()
                }
            }
        }
    }

    override fun onSurfaceTextureDestroyed(surfaceTexture: SurfaceTexture): Boolean {
        stopScheduling()
        surfaceAttached = false
        val latch = CountDownLatch(1)
        val submitted = submitGpu {
            try {
                val handle = rendererHandle
                if (handle != 0L) {
                    AvatarNativeBridge.nativeDetachSurface(handle)
                }
            } finally {
                latch.countDown()
            }
        }
        if (submitted) {
            try {
                latch.await(DETACH_TIMEOUT_MS, TimeUnit.MILLISECONDS)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
        return true
    }

    override fun onSurfaceTextureUpdated(surfaceTexture: SurfaceTexture) {
        // No-op: frame pacing is driven by Choreographer.
    }

    override fun doFrame(frameTimeNanos: Long) {
        schedulingActive = false
        if (paused || destroyed || !surfaceAttached) {
            return
        }
        if (frameTimeNanos < nextAllowedFrameNanos || !frameInFlight.compareAndSet(false, true)) {
            scheduleNextFrame()
            return
        }

        val submitted = submitGpu {
            var reschedule = false
            try {
                val handle = rendererHandle
                if (destroyed || !surfaceAttached || handle == 0L) {
                    return@submitGpu
                }
                val result = AvatarNativeBridge.nativeRenderFrame(handle)
                when {
                    result > 0 -> {
                        nextAllowedFrameNanos = frameTimeNanos + result * NANOS_PER_MS
                        reschedule = !paused && !destroyed && surfaceAttached
                    }
                    result == 0 -> {
                        // No model active; remain idle until requestResume() is called.
                        reschedule = false
                    }
                    else -> {
                        // Fatal GPU / OOM error.
                        AvatarNativeBridge.nativeDetachSurface(handle)
                        surfaceAttached = false
                        reschedule = false
                        notifyGpuFailureOnMain()
                    }
                }
            } finally {
                frameInFlight.set(false)
                if (reschedule) {
                    mainHandler.post {
                        if (!paused && !destroyed && surfaceAttached) {
                            scheduleNextFrame()
                        }
                    }
                }
            }
        }
        if (!submitted) {
            frameInFlight.set(false)
        }
    }

    fun setPaused(targetPaused: Boolean) {
        paused = targetPaused
        if (targetPaused) {
            stopScheduling()
        } else if (!destroyed && surfaceAttached) {
            startScheduling()
        }
    }

    fun requestResume() {
        if (paused || destroyed || !surfaceAttached) {
            return
        }
        runOnMain {
            if (!paused && !destroyed && surfaceAttached) {
                nextAllowedFrameNanos = 0L
                startScheduling()
            }
        }
    }

    fun destroy() {
        if (destroyed) return
        destroyed = true
        stopScheduling()
        surfaceAttached = false

        val latch = CountDownLatch(1)
        val submitted = submitGpu {
            try {
                val handle = rendererHandle
                rendererHandle = 0L
                if (handle != 0L) {
                    AvatarNativeBridge.nativeDetachSurface(handle)
                    AvatarNativeBridge.nativeDestroyRenderer(handle)
                }
            } finally {
                latch.countDown()
            }
        }
        if (submitted) {
            try {
                latch.await(DETACH_TIMEOUT_MS, TimeUnit.MILLISECONDS)
            } catch (_: InterruptedException) {
                Thread.currentThread().interrupt()
            }
        }
        gpuExecutor.shutdownNow()
    }

    private fun startScheduling() {
        runOnMain {
            if (!paused && !destroyed && surfaceAttached && !schedulingActive) {
                scheduleNextFrame()
            }
        }
    }

    private fun scheduleNextFrame() {
        if (schedulingActive || paused || destroyed || !surfaceAttached) return
        schedulingActive = true
        choreographer.postFrameCallback(this)
    }

    private fun stopScheduling() {
        runOnMain {
            schedulingActive = false
            choreographer.removeFrameCallback(this)
        }
    }

    private fun notifyGpuFailureOnMain() {
        mainHandler.post {
            if (!destroyed) {
                onGpuFailure()
            }
        }
    }

    private fun submitGpu(block: () -> Unit): Boolean {
        return try {
            gpuExecutor.execute(block)
            true
        } catch (_: RejectedExecutionException) {
            false
        }
    }

    private fun runOnMain(block: () -> Unit) {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            block()
        } else {
            mainHandler.post(block)
        }
    }

    private companion object {
        private const val DETACH_TIMEOUT_MS = 500L
        private const val NANOS_PER_MS = 1_000_000L
    }
}
