package com.gehihi.android.avatar

import android.view.Surface
import com.gehihi.android.bridge.NativeBridge

object AvatarNativeBridge {
    fun ensureLoaded(): Boolean = NativeBridge.ensureLoaded()

    @JvmStatic
    external fun nativeCreateRenderer(): Long

    @JvmStatic
    external fun nativeAttachSurface(
        handle: Long,
        surface: Surface,
        width: Int,
        height: Int,
        density: Float
    ): Boolean

    @JvmStatic
    external fun nativeResizeSurface(
        handle: Long,
        width: Int,
        height: Int,
        density: Float
    ): Boolean

    @JvmStatic
    external fun nativeRenderFrame(handle: Long): Int

    @JvmStatic
    external fun nativeDetachSurface(handle: Long)

    @JvmStatic
    external fun nativeDestroyRenderer(handle: Long)
}
