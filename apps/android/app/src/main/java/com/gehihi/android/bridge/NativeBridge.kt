package com.gehihi.android.bridge

import android.content.Context
import com.gehihi.android.config.VariantIdentity

/**
 * Minimal JNI initializer for native tracing/TLS setup (all flavors) and registering Android
 * Context with Rust's `ndk_context` (voice variants requiring `cpal`/Oboe audio).
 * All application calls go through typed UniFFI bindings (`com.gehihi.android.uniffi`).
 */
object NativeBridge {
    @Volatile
    private var loaded: Boolean = false

    @Synchronized
    fun ensureLoaded(): Boolean {
        if (loaded) {
            return true
        }
        return try {
            System.loadLibrary(VariantIdentity.NATIVE_LIB_NAME)
            loaded = true
            true
        } catch (_: UnsatisfiedLinkError) {
            false
        }
    }

    @JvmStatic
    external fun nativeInitAndroidContext(appContext: Context): Boolean
}
