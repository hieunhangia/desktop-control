package com.gehihiwibu.android.service

import com.gehihiwibu.android.uniffi.AndroidBridgeEvent
import com.gehihiwibu.android.uniffi.AndroidUiStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SessionEventParserTest {

    @Test
    fun reduceSessionState_fullLifecycleWithError() {
        var state = AgentSessionUiState(
            phase = SessionPhase.STARTING,
            statusText = "Đang kết nối trợ lý..."
        )

        state = reduceSessionState(state, AndroidBridgeEvent.Ready("gemini-4-live", "Aoede", true))
        assertEquals(SessionPhase.RUNNING, state.phase)
        assertEquals("Đang lắng nghe...", state.statusText)
        assertEquals("gemini-4-live", state.model)
        assertEquals("Aoede", state.voice)
        assertFalse(state.stopped)
        assertNull(state.lastError)

        state = reduceSessionState(
            state,
            AndroidBridgeEvent.UiStateChanged(
                AndroidUiStatus(
                    phase = "running",
                    kind = "tool_running",
                    tone = "busy",
                    statusText = "Mở Cài đặt",
                    activityState = "tool_running",
                    activeTool = "device_control",
                    playing = false,
                    micMuted = false,
                    screenActive = true
                )
            )
        )
        assertEquals(SessionPhase.RUNNING, state.phase)
        assertEquals("tool_running", state.activityState)
        assertEquals("device_control", state.activeTool)
        assertEquals("Mở Cài đặt", state.statusText)

        state = reduceSessionState(state, AndroidBridgeEvent.GoAway("5s"))
        assertEquals(SessionPhase.RUNNING, state.phase)

        state = reduceSessionState(state, AndroidBridgeEvent.ToolError("tap", "Chưa bật trợ năng"))
        assertEquals("Chưa bật trợ năng", state.lastError)
        assertEquals(SessionPhase.RUNNING, state.phase)

        state = reduceSessionState(state, AndroidBridgeEvent.Error("Mất kết nối mạng"))
        assertEquals(SessionPhase.ERROR, state.phase)
        assertEquals("Mất kết nối mạng", state.lastError)
        assertEquals("Mất kết nối mạng", state.statusText)

        state = reduceSessionState(state, AndroidBridgeEvent.Stopped)
        assertEquals(SessionPhase.ERROR, state.phase)
        assertEquals("idle", state.activityState)
        assertNull(state.activeTool)
        assertFalse(state.playing)
        assertFalse(state.stopped)
        assertEquals("Mất kết nối mạng", state.statusText)
    }

    @Test
    fun reduceSessionState_cleanStopReturnsIdle() {
        val running = AgentSessionUiState(
            phase = SessionPhase.RUNNING,
            statusText = "Đang nói...",
            activityState = "tool_running",
            activeTool = "device_open_app",
            playing = true,
            lastError = null
        )

        val stopped = reduceSessionState(running, AndroidBridgeEvent.Stopped)
        assertEquals(SessionPhase.IDLE, stopped.phase)
        assertEquals("idle", stopped.activityState)
        assertNull(stopped.activeTool)
        assertFalse(stopped.playing)
        assertTrue(stopped.stopped)
        assertEquals("Đã dừng.", stopped.statusText)

        val idleAfterStop = reduceSessionState(
            stopped,
            AndroidBridgeEvent.UiStateChanged(
                AndroidUiStatus(
                    phase = "idle",
                    kind = "idle",
                    tone = "idle",
                    statusText = "Sẵn sàng nói chuyện",
                    activityState = "idle",
                    activeTool = null,
                    playing = false,
                    micMuted = false,
                    screenActive = true
                )
            )
        )
        assertEquals(SessionPhase.IDLE, idleAfterStop.phase)
        assertTrue(idleAfterStop.stopped)
    }

    @Test
    fun reduceSessionState_toolErrorFollowedByCleanStopResetsToIdle() {
        var state = AgentSessionUiState(
            phase = SessionPhase.RUNNING,
            statusText = "Đang lắng nghe...",
            activityState = "tool_running",
            activeTool = "tap"
        )

        state = reduceSessionState(state, AndroidBridgeEvent.ToolError("tap", "Chưa bật trợ năng"))
        assertEquals(SessionPhase.RUNNING, state.phase)
        assertEquals("Chưa bật trợ năng", state.lastError)

        val stopped = reduceSessionState(state, AndroidBridgeEvent.Stopped)
        assertEquals(SessionPhase.IDLE, stopped.phase)
        assertEquals("idle", stopped.activityState)
        assertNull(stopped.activeTool)
        assertFalse(stopped.playing)
        assertTrue(stopped.stopped)
        assertNull(stopped.lastError)
        assertEquals("Đã dừng.", stopped.statusText)
    }

    @Test
    fun reduceSessionState_preservesErrorWhenIdleUiStateArrives() {
        val errored = AgentSessionUiState(
            phase = SessionPhase.ERROR,
            statusText = "Mất mạng",
            lastError = "Mất mạng"
        )
        val updated = reduceSessionState(
            errored,
            AndroidBridgeEvent.UiStateChanged(
                AndroidUiStatus(
                    phase = "idle",
                    kind = "idle",
                    tone = "idle",
                    statusText = "Sẵn sàng nói chuyện",
                    activityState = "idle",
                    activeTool = null,
                    playing = false,
                    micMuted = false,
                    screenActive = true
                )
            )
        )
        assertEquals(SessionPhase.ERROR, updated.phase)
        assertEquals("Mất mạng", updated.statusText)
        assertTrue(updated.screenActive)
    }

    @Test
    fun shouldCapturePeriodicScreenFrame_streamsContinuouslyExceptToolRunningAndReconnecting() {
        val base = AgentSessionUiState(
            phase = SessionPhase.RUNNING,
            screenActive = true,
            playing = false,
            activityState = "idle",
            micMuted = false
        )
        assertTrue(shouldCapturePeriodicScreenFrame(base))
        assertTrue(shouldCapturePeriodicScreenFrame(base.copy(micMuted = true)))
        assertTrue(shouldCapturePeriodicScreenFrame(base.copy(playing = true)))
        assertTrue(shouldCapturePeriodicScreenFrame(base.copy(activityState = "thinking")))
        assertFalse(shouldCapturePeriodicScreenFrame(base.copy(activityState = "tool_running")))
        assertFalse(shouldCapturePeriodicScreenFrame(base.copy(activityState = "reconnecting")))
        assertFalse(shouldCapturePeriodicScreenFrame(base.copy(screenActive = false)))
        assertFalse(shouldCapturePeriodicScreenFrame(base.copy(phase = SessionPhase.IDLE)))
        assertFalse(shouldCapturePeriodicScreenFrame(base.copy(phase = SessionPhase.STARTING)))
        assertFalse(shouldCapturePeriodicScreenFrame(base.copy(phase = SessionPhase.ERROR)))
    }
}
