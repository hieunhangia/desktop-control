package com.gehihi.android.service

import com.gehihi.android.uniffi.PromptBridgeEvent

const val MAX_PROMPT_LOG_ENTRIES = 80

enum class PromptPhase {
    IDLE,
    RUNNING,
    CANCELLING,
    COMPLETED,
    FAILED,
    ERROR
}

enum class PromptLogKind {
    USER,
    STEP,
    REFLECTION,
    ASSISTANT,
    TOOL,
    NOTE,
    RESULT,
    ERROR
}

data class PromptLogEntry(
    val kind: PromptLogKind,
    val text: String
)

data class PromptUiState(
    val phase: PromptPhase = PromptPhase.IDLE,
    val statusText: String = "Chưa hoạt động",
    val currentStep: Int = 0,
    val maxSteps: Int = 0,
    val activeTool: String? = null,
    val lastError: String? = null,
    val logs: List<PromptLogEntry> = emptyList()
) {
    val isActive: Boolean
        get() = phase == PromptPhase.RUNNING || phase == PromptPhase.CANCELLING
}

internal fun List<PromptLogEntry>.appendCapped(entry: PromptLogEntry): List<PromptLogEntry> {
    val next = this + entry
    return if (next.size > MAX_PROMPT_LOG_ENTRIES) {
        next.subList(next.size - MAX_PROMPT_LOG_ENTRIES, next.size)
    } else {
        next
    }
}

fun reducePromptState(
    current: PromptUiState,
    event: PromptBridgeEvent
): PromptUiState {
    return when (event) {
        is PromptBridgeEvent.TaskStarted -> current.copy(
            phase = if (current.phase == PromptPhase.CANCELLING) {
                PromptPhase.CANCELLING
            } else {
                PromptPhase.RUNNING
            },
            statusText = if (current.phase == PromptPhase.CANCELLING) {
                current.statusText
            } else {
                "Đang khởi chạy lệnh..."
            },
            currentStep = 0,
            activeTool = null,
            lastError = null,
            logs = current.logs.appendCapped(
                PromptLogEntry(PromptLogKind.USER, "Lệnh: ${event.instruction}")
            )
        )

        is PromptBridgeEvent.StepStarted -> {
            val step = event.step.toInt()
            val max = event.maxSteps.toInt()
            current.copy(
                phase = if (current.phase == PromptPhase.CANCELLING) {
                    PromptPhase.CANCELLING
                } else {
                    PromptPhase.RUNNING
                },
                statusText = if (current.phase == PromptPhase.CANCELLING) {
                    current.statusText
                } else {
                    "Bước $step/$max"
                },
                currentStep = step,
                maxSteps = max,
                logs = current.logs.appendCapped(
                    PromptLogEntry(PromptLogKind.STEP, "Bước $step/$max")
                )
            )
        }

        is PromptBridgeEvent.Reflection -> current.copy(
            logs = current.logs.appendCapped(
                PromptLogEntry(PromptLogKind.REFLECTION, "[Suy ngẫm B${event.step}] ${event.text}")
            )
        )

        is PromptBridgeEvent.AssistantMessage -> current.copy(
            logs = current.logs.appendCapped(
                PromptLogEntry(PromptLogKind.ASSISTANT, "[AI B${event.step}] ${event.text}")
            )
        )

        is PromptBridgeEvent.ToolStarted -> current.copy(
            statusText = if (current.phase == PromptPhase.CANCELLING) {
                current.statusText
            } else {
                event.statusText.ifBlank { "Đang chạy ${event.tool}..." }
            },
            activeTool = event.tool,
            logs = current.logs.appendCapped(
                PromptLogEntry(
                    PromptLogKind.TOOL,
                    "-> B${event.step} ${event.tool}: ${event.statusText}"
                )
            )
        )

        is PromptBridgeEvent.ToolFinished -> {
            val badge = when {
                event.failed -> "LỖI"
                event.verified == true -> "OK (đã xác minh)"
                event.verified == false -> "Chưa xác minh"
                else -> "Xong"
            }
            current.copy(
                activeTool = null,
                logs = current.logs.appendCapped(
                    PromptLogEntry(
                        if (event.failed) PromptLogKind.ERROR else PromptLogKind.TOOL,
                        "<- B${event.step} ${event.tool} [$badge]: ${event.summary}"
                    )
                )
            )
        }

        is PromptBridgeEvent.NoteSaved -> current.copy(
            logs = current.logs.appendCapped(
                PromptLogEntry(PromptLogKind.NOTE, "[Ghi chú B${event.step}] ${event.note}")
            )
        )

        is PromptBridgeEvent.GuardrailBlocked -> {
            val prefix = if (event.hardStop) "CHẶN CỨNG" else "Cảnh báo"
            current.copy(
                activeTool = null,
                logs = current.logs.appendCapped(
                    PromptLogEntry(
                        PromptLogKind.ERROR,
                        "[$prefix B${event.step} ${event.tool}] ${event.reason}: ${event.message}"
                    )
                )
            )
        }

        is PromptBridgeEvent.TaskCompleted -> current.copy(
            phase = PromptPhase.COMPLETED,
            statusText = "Hoàn thành (${event.stepsUsed} bước)",
            currentStep = event.stepsUsed.toInt(),
            activeTool = null,
            lastError = null,
            logs = current.logs.appendCapped(
                PromptLogEntry(
                    PromptLogKind.RESULT,
                    "Hoàn thành sau ${event.stepsUsed} bước: ${event.summary}"
                )
            )
        )

        is PromptBridgeEvent.TaskFailed -> current.copy(
            phase = PromptPhase.FAILED,
            statusText = "Thất bại: ${event.reason}",
            currentStep = event.stepsUsed.toInt(),
            activeTool = null,
            lastError = event.reason,
            logs = current.logs.appendCapped(
                PromptLogEntry(
                    PromptLogKind.ERROR,
                    "Thất bại sau ${event.stepsUsed} bước: ${event.reason}"
                )
            )
        )

        is PromptBridgeEvent.TaskCancelled -> current.copy(
            phase = PromptPhase.IDLE,
            statusText = "Đã hủy (${event.stepsUsed} bước)",
            currentStep = event.stepsUsed.toInt(),
            activeTool = null,
            lastError = null,
            logs = current.logs.appendCapped(
                PromptLogEntry(PromptLogKind.RESULT, "Đã hủy sau ${event.stepsUsed} bước.")
            )
        )

        is PromptBridgeEvent.TaskMaxStepsReached -> {
            val detail = event.lastMessage?.takeIf { it.isNotBlank() }
                ?.let { ": $it" }
                .orEmpty()
            current.copy(
                phase = PromptPhase.FAILED,
                statusText = "Đạt giới hạn ${event.stepsUsed} bước",
                currentStep = event.stepsUsed.toInt(),
                activeTool = null,
                lastError = "Đã đạt giới hạn ${event.stepsUsed} bước$detail",
                logs = current.logs.appendCapped(
                    PromptLogEntry(
                        PromptLogKind.ERROR,
                        "Đã đạt giới hạn ${event.stepsUsed} bước$detail"
                    )
                )
            )
        }

        is PromptBridgeEvent.TaskStoppedByGuardrail -> current.copy(
            phase = PromptPhase.FAILED,
            statusText = "Dừng bởi bảo vệ: ${event.reason}",
            currentStep = event.stepsUsed.toInt(),
            activeTool = null,
            lastError = "${event.reason}: ${event.message}",
            logs = current.logs.appendCapped(
                PromptLogEntry(
                    PromptLogKind.ERROR,
                    "Dừng bởi bảo vệ sau ${event.stepsUsed} bước (${event.reason}): ${event.message}"
                )
            )
        )

        is PromptBridgeEvent.TaskError -> current.copy(
            phase = PromptPhase.ERROR,
            statusText = event.message,
            currentStep = event.stepsUsed.toInt(),
            activeTool = null,
            lastError = event.message,
            logs = current.logs.appendCapped(
                PromptLogEntry(
                    PromptLogKind.ERROR,
                    "Lỗi sau ${event.stepsUsed} bước: ${event.message}"
                )
            )
        )
    }
}

internal fun shouldShutdownPromptService(
    sawActivePhase: Boolean,
    shuttingDown: Boolean,
    state: PromptUiState
): Boolean = sawActivePhase && !shuttingDown && !state.isActive
