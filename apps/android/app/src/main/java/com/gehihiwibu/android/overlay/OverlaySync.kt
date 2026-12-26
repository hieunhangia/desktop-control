package com.gehihiwibu.android.overlay

import android.os.Handler
import android.os.Looper
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean

private const val OVERLAY_SYNC_TIMEOUT_MS = 300L
private const val OVERLAY_HIDE_SETTLE_MS = 50L

/**
 * Applies an overlay visibility change synchronously on the main thread.
 * When hiding an already-attached overlay from a background thread, waits briefly
 * for the compositor frame to settle before screenshot capture proceeds.
 */
internal fun setOverlayTemporarilyHiddenSync(
    mainHandler: Handler,
    hidden: Boolean,
    applyVisibility: () -> Boolean
) {
    val isMainThread = Looper.myLooper() == Looper.getMainLooper()
    val wasAttached = if (isMainThread) {
        applyVisibility()
    } else {
        val attachedRef = AtomicBoolean(false)
        val latch = CountDownLatch(1)
        mainHandler.post {
            try {
                attachedRef.set(applyVisibility())
            } finally {
                latch.countDown()
            }
        }
        latch.await(OVERLAY_SYNC_TIMEOUT_MS, TimeUnit.MILLISECONDS)
        attachedRef.get()
    }

    if (!isMainThread && hidden && wasAttached) {
        try {
            Thread.sleep(OVERLAY_HIDE_SETTLE_MS)
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
        }
    }
}
