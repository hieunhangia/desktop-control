package com.gehihi.android.service

import com.gehihi.android.uniffi.PromptBridgeEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PromptEventReducerTest {

    @Test
    fun reducePromptState_handlesAllLifecycleEvents() {
        var state = PromptUiState()

        state = reducePromptState(state, PromptBridgeEvent.TaskStarted("Mở Wi-Fi"))
        assertEquals(PromptPhase.RUNNING, state.phase)
        assertEquals(1, state.logs.size)

        state = reducePromptState(state, PromptBridgeEvent.StepStarted(1u, 10u))
        assertEquals(1, state.currentStep)
        assertEquals(10, state.maxSteps)

        state = reducePromptState(state, PromptBridgeEvent.Reflection(1u, "Cần mở cài đặt"))
        assertEquals(PromptLogKind.REFLECTION, state.logs.last().kind)

        state = reducePromptState(state, PromptBridgeEvent.AssistantMessage(1u, "Đang mở Settings"))
        assertEquals(PromptLogKind.ASSISTANT, state.logs.last().kind)

        state = reducePromptState(
            state,
            PromptBridgeEvent.ToolStarted(1u, "device_open_settings", "Mở Cài đặt")
        )
        assertEquals("device_open_settings", state.activeTool)

        state = reducePromptState(
            state,
            PromptBridgeEvent.ToolFinished(1u, "device_open_settings", false, true, "OK")
        )
        assertNull(state.activeTool)
        assertTrue(state.logs.last().text.contains("OK"))

        state = reducePromptState(state, PromptBridgeEvent.NoteSaved(1u, "Đã vào màn hình Wi-Fi"))
        assertEquals(PromptLogKind.NOTE, state.logs.last().kind)

        state = reducePromptState(
            state,
            PromptBridgeEvent.GuardrailBlocked(1u, "tap", "rate", false, "Chậm lại")
        )
        assertEquals(PromptLogKind.ERROR, state.logs.last().kind)

        state = reducePromptState(state, PromptBridgeEvent.TaskCompleted("Xong", 2u))
        assertEquals(PromptPhase.COMPLETED, state.phase)
        assertEquals(2, state.currentStep)
        assertNull(state.lastError)
    }

    @Test
    fun reducePromptState_handlesFailureCancelledMaxStepsGuardrailAndError() {
        val base = PromptUiState(phase = PromptPhase.RUNNING)

        val failed = reducePromptState(base, PromptBridgeEvent.TaskFailed("Timeout", 3u))
        assertEquals(PromptPhase.FAILED, failed.phase)
        assertEquals("Timeout", failed.lastError)

        val cancelled = reducePromptState(base, PromptBridgeEvent.TaskCancelled(4u))
        assertEquals(PromptPhase.IDLE, cancelled.phase)
        assertNull(cancelled.lastError)

        val maxSteps = reducePromptState(base, PromptBridgeEvent.TaskMaxStepsReached(20u, "Chưa xong"))
        assertEquals(PromptPhase.FAILED, maxSteps.phase)
        assertTrue(maxSteps.lastError!!.contains("Chưa xong"))

        val stopped = reducePromptState(
            base,
            PromptBridgeEvent.TaskStoppedByGuardrail("loop", "Lặp vô hạn", 5u)
        )
        assertEquals(PromptPhase.FAILED, stopped.phase)
        assertTrue(stopped.lastError!!.contains("loop"))

        val error = reducePromptState(base, PromptBridgeEvent.TaskError("Mạng lỗi", 1u))
        assertEquals(PromptPhase.ERROR, error.phase)
        assertEquals("Mạng lỗi", error.lastError)
    }

    @Test
    fun reducePromptState_capsLogEntriesAndEvictsOldest() {
        var state = PromptUiState()
        for (i in 1..(MAX_PROMPT_LOG_ENTRIES + 15)) {
            state = reducePromptState(state, PromptBridgeEvent.NoteSaved(i.toUInt(), "note-$i"))
        }
        assertEquals(MAX_PROMPT_LOG_ENTRIES, state.logs.size)
        assertTrue(state.logs.first().text.contains("note-16"))
        assertTrue(state.logs.last().text.contains("note-${MAX_PROMPT_LOG_ENTRIES + 15}"))
    }

    @Test
    fun reducePromptState_activeEventsPreserveCancellingPhaseAndStatusText() {
        val cancelling = PromptUiState(phase = PromptPhase.CANCELLING, statusText = "Đang hủy lệnh...")

        val started = reducePromptState(cancelling, PromptBridgeEvent.TaskStarted("Mở Wi-Fi"))
        assertEquals(PromptPhase.CANCELLING, started.phase)
        assertEquals("Đang hủy lệnh...", started.statusText)

        val stepped = reducePromptState(cancelling, PromptBridgeEvent.StepStarted(2u, 10u))
        assertEquals(PromptPhase.CANCELLING, stepped.phase)
        assertEquals("Đang hủy lệnh...", stepped.statusText)

        val toolStarted = reducePromptState(
            cancelling,
            PromptBridgeEvent.ToolStarted(2u, "click_screen", "Đang chạm nút...")
        )
        assertEquals(PromptPhase.CANCELLING, toolStarted.phase)
        assertEquals("Đang hủy lệnh...", toolStarted.statusText)
    }

    @Test
    fun promptRuntimeHub_cancelTaskMarksLaunchTokenCancelled() {
        val token = PromptRuntimeHub.prepareTaskLaunch()
        assertFalse(PromptRuntimeHub.isLaunchCancelled(token))
        PromptRuntimeHub.cancelTask()
        assertTrue(PromptRuntimeHub.isLaunchCancelled(token))
    }

    @Test
    fun shouldShutdownPromptService_coversPreActiveActiveAndTerminalTransitions() {
        assertFalse(shouldShutdownPromptService(sawActivePhase = false, shuttingDown = false, state = PromptUiState(phase = PromptPhase.IDLE)))
        assertFalse(shouldShutdownPromptService(sawActivePhase = false, shuttingDown = false, state = PromptUiState(phase = PromptPhase.COMPLETED)))
        assertFalse(shouldShutdownPromptService(sawActivePhase = true, shuttingDown = true, state = PromptUiState(phase = PromptPhase.COMPLETED)))
        assertFalse(shouldShutdownPromptService(sawActivePhase = true, shuttingDown = false, state = PromptUiState(phase = PromptPhase.RUNNING)))
        assertFalse(shouldShutdownPromptService(sawActivePhase = true, shuttingDown = false, state = PromptUiState(phase = PromptPhase.CANCELLING)))
        assertTrue(shouldShutdownPromptService(sawActivePhase = true, shuttingDown = false, state = PromptUiState(phase = PromptPhase.COMPLETED)))
        assertTrue(shouldShutdownPromptService(sawActivePhase = true, shuttingDown = false, state = PromptUiState(phase = PromptPhase.FAILED)))
        assertTrue(shouldShutdownPromptService(sawActivePhase = true, shuttingDown = false, state = PromptUiState(phase = PromptPhase.ERROR)))
        assertTrue(shouldShutdownPromptService(sawActivePhase = true, shuttingDown = false, state = PromptUiState(phase = PromptPhase.IDLE)))
    }
}
