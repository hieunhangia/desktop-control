package com.gehihi.android.bridge

import com.gehihi.android.accessibility.AccessibilityActions
import com.gehihi.android.accessibility.ClickNodeResultData
import com.gehihi.android.accessibility.RawSnapshot
import com.gehihi.android.accessibility.UiBoundsData
import com.gehihi.android.accessibility.UiNodeData
import com.gehihi.android.accessibility.UiTreeSnapshotData
import com.gehihi.android.system.AppEntry
import com.gehihi.android.system.BatteryData
import com.gehihi.android.system.BrightnessData
import com.gehihi.android.system.ConnectivityData
import com.gehihi.android.system.SystemActions
import com.gehihi.android.system.SystemStatusData
import com.gehihi.android.system.VolumeData
import com.gehihi.android.uniffi.BridgeException
import com.gehihi.android.uniffi.PromptBridgeEvent
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assert.fail
import org.junit.Test

class PromptHostRequestDispatcherTest {

    private class FakeAccessibility : AccessibilityActions {
        var calls = mutableListOf<String>()
        var lastSnapshot = RawSnapshot("image/jpeg", byteArrayOf(4, 5, 6), 768, 1280, 1080, 2400)

        override fun tap(x: Double, y: Double, button: String, doubleClick: Boolean) {
            calls.add("tap:$x,$y,$button,$doubleClick")
        }

        override fun scroll(x: Double?, y: Double?, direction: String, ticks: Int) {
            calls.add("scroll:$x,$y,$direction,$ticks")
        }

        override fun drag(fromX: Double, fromY: Double, toX: Double, toY: Double) {
            calls.add("drag:$fromX,$fromY->$toX,$toY")
        }

        override fun captureRawSnapshot(maxDimension: Int, jpegQuality: Int): RawSnapshot {
            calls.add("snapshot:$maxDimension,$jpegQuality")
            return lastSnapshot
        }

        override fun typeText(text: String) {
            calls.add("type:$text")
        }

        override fun navigate(action: String) {
            calls.add("nav:$action")
        }

        override fun inspectUi(query: String?, maxNodes: Int): UiTreeSnapshotData {
            calls.add("inspect:$query,$maxNodes")
            return UiTreeSnapshotData(
                snapshotId = 9L,
                packageName = "com.android.settings",
                windowCount = 1,
                totalNodes = 1,
                truncated = false,
                nodes = listOf(
                    UiNodeData(
                        id = 1,
                        role = "button",
                        text = "Bluetooth",
                        desc = null,
                        resourceId = "bt",
                        clickable = true,
                        longClickable = false,
                        editable = false,
                        scrollable = false,
                        checkable = true,
                        checked = false,
                        enabled = true,
                        bounds = UiBoundsData(0.1, 0.2, 0.3, 0.1)
                    )
                )
            )
        }

        override fun clickNode(
            snapshotId: Long?,
            nodeId: Int?,
            query: String?,
            longClick: Boolean
        ): ClickNodeResultData {
            calls.add("click_node:$snapshotId,$nodeId,$query,$longClick")
            return ClickNodeResultData("accessibility", nodeId, "Bluetooth", 0.3, 0.4)
        }
    }

    private class FakeSystem : SystemActions {
        var clipboard: String? = "hello"

        override fun clipboardGet(): String? = clipboard
        override fun clipboardSet(text: String) { clipboard = text }
        override fun clipboardClear() { clipboard = null }
        override fun getBrightness(): BrightnessData = BrightnessData(50, "android")
        override fun setBrightness(percent: Int): BrightnessData = BrightnessData(percent, "android")
        override fun getVolume(): VolumeData = VolumeData(40, false, "android")
        override fun setVolume(percent: Int): VolumeData = VolumeData(percent, false, "android")
        override fun setMute(muted: Boolean?): VolumeData = VolumeData(40, muted ?: true, "android")
        override fun mediaAction(action: String) {}
        override fun getSystemStatus(): SystemStatusData = SystemStatusData(
            os = "android",
            desktop = null,
            brightness = BrightnessData(50, "android"),
            volume = VolumeData(40, false, "android"),
            battery = BatteryData(85, "Discharging"),
            connectivity = ConnectivityData(true, "Office", false, false, false)
        )
        override fun openApp(query: String): AppEntry = AppEntry("com.example", query)
        override fun listApps(filter: String?, limit: Int): List<AppEntry> =
            listOf(AppEntry("com.example", "Example"))
        override fun openSettings(target: String) {}
    }

    @Test
    fun dispatcher_forwardsDeviceCallbacksAndPromptEvents() {
        val acc = FakeAccessibility()
        val sys = FakeSystem()
        val overlayEvents = mutableListOf<Boolean>()
        val tapIndicators = mutableListOf<Pair<Double, Double>>()
        val bridgeEvents = mutableListOf<PromptBridgeEvent>()

        val dispatcher = PromptHostRequestDispatcher(
            accessibilityProvider = { acc },
            systemActions = sys,
            onSnapshotOverlayVisibility = { overlayEvents.add(it) },
            onTapIndicator = { x, y -> tapIndicators.add(x to y) },
            onBridgeEvent = { bridgeEvents.add(it) }
        )

        dispatcher.tap(0.1, 0.2, "left", false)
        val snap = dispatcher.captureSnapshot(768u, 70u)
        assertArrayEquals(byteArrayOf(4, 5, 6), snap.jpegBytes)
        assertEquals(listOf(true, false), overlayEvents)

        val status = dispatcher.getSystemStatus()
        assertEquals(85.toUByte(), status.battery?.percent)

        val clicked = dispatcher.deviceClickNode(9uL, 1u, null, false)
        assertEquals("accessibility", clicked.method)
        assertEquals(listOf(0.1 to 0.2, 0.3 to 0.4), tapIndicators)

        val event = PromptBridgeEvent.TaskCompleted("Done", 1u)
        dispatcher.onEvent(event)
        assertEquals(listOf<PromptBridgeEvent>(event), bridgeEvents)
    }

    @Test
    fun missingAccessibility_throwsBridgeException() {
        val dispatcher = PromptHostRequestDispatcher(
            accessibilityProvider = { null },
            systemActions = FakeSystem(),
            onBridgeEvent = {}
        )
        try {
            dispatcher.deviceInspectUi(null, 10u)
            fail("Expected BridgeException.Message")
        } catch (e: BridgeException.Message) {
            assertTrue(e.detail.contains("AccessibilityService"))
        }
    }
}
