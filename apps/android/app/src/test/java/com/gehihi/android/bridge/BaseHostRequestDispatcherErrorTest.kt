package com.gehihi.android.bridge

import com.gehihi.android.system.AppEntry
import com.gehihi.android.system.BrightnessData
import com.gehihi.android.system.SystemActions
import com.gehihi.android.system.SystemStatusData
import com.gehihi.android.system.VolumeData
import com.gehihi.android.uniffi.BridgeException
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class BaseHostRequestDispatcherErrorTest {

    private class ThrowingSystem(private val throwable: Throwable) : SystemActions {
        override fun clipboardGet(): String? {
            throw throwable
        }

        override fun clipboardSet(text: String) {}
        override fun clipboardClear() {}
        override fun getBrightness(): BrightnessData = BrightnessData(50, "android")
        override fun setBrightness(percent: Int): BrightnessData = BrightnessData(percent, "android")
        override fun getVolume(): VolumeData = VolumeData(50, false, "android")
        override fun setVolume(percent: Int): VolumeData = VolumeData(percent, false, "android")
        override fun setMute(muted: Boolean?): VolumeData = VolumeData(50, muted ?: false, "android")
        override fun mediaAction(action: String) {}
        override fun getSystemStatus(): SystemStatusData = SystemStatusData(
            os = "android",
            desktop = null,
            brightness = null,
            volume = null,
            battery = null,
            connectivity = null
        )

        override fun openApp(query: String): AppEntry = AppEntry("com.example", query)
        override fun listApps(filter: String?, limit: Int): List<AppEntry> = emptyList()
        override fun openSettings(target: String) {}
    }

    @Test
    fun runTyped_wrapsExceptionsAsBridgeExceptionMessage() {
        val dispatcher = BaseHostRequestDispatcher(
            accessibilityProvider = { null },
            systemActions = ThrowingSystem(IllegalStateException("boom"))
        )
        try {
            dispatcher.clipboardGet()
            fail("Expected BridgeException.Message")
        } catch (e: BridgeException.Message) {
            assertTrue(e.detail.contains("boom"))
        }
    }

    @Test(expected = AssertionError::class)
    fun runTyped_doesNotSwallowAssertionError() {
        val dispatcher = BaseHostRequestDispatcher(
            accessibilityProvider = { null },
            systemActions = ThrowingSystem(AssertionError("fatal assertion"))
        )
        dispatcher.clipboardGet()
    }

    @Test(expected = OutOfMemoryError::class)
    fun runTyped_doesNotSwallowOutOfMemoryError() {
        val dispatcher = BaseHostRequestDispatcher(
            accessibilityProvider = { null },
            systemActions = ThrowingSystem(OutOfMemoryError("oom"))
        )
        dispatcher.clipboardGet()
    }
}
