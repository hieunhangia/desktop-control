package com.gehihi.android.overlay

import android.content.Context
import androidx.core.graphics.toColorInt
import com.gehihi.android.R
import com.gehihi.android.service.PromptPhase
import com.gehihi.android.service.PromptUiState

class PromptFloatingPillOverlay(
    context: Context,
    onStop: () -> Unit
) : BaseFloatingPillOverlay<PromptUiState>(
    context = context,
    initialState = PromptUiState(),
    onStop = onStop
) {

    override val layoutResId: Int = R.layout.view_prompt_floating_pill

    override fun onBindState(state: PromptUiState) {
        val pillLabel = when {
            state.phase == PromptPhase.CANCELLING -> appContext.getString(R.string.status_cancelling_task)
            state.activeTool != null && state.maxSteps > 0 ->
                "B${state.currentStep}/${state.maxSteps} · ${state.activeTool}"
            state.activeTool != null -> state.activeTool
            state.phase == PromptPhase.RUNNING && state.maxSteps > 0 ->
                "B${state.currentStep}/${state.maxSteps}"
            else -> state.statusText
        }
        setStatusText(pillLabel)

        val dotColor = when (state.phase) {
            PromptPhase.ERROR, PromptPhase.FAILED -> "#FF5252".toColorInt()
            PromptPhase.CANCELLING -> "#FFC107".toColorInt()
            PromptPhase.COMPLETED -> "#4CAF50".toColorInt()
            PromptPhase.RUNNING -> if (state.activeTool != null) {
                "#FF9800".toColorInt()
            } else {
                "#448AFF".toColorInt()
            }
            PromptPhase.IDLE -> "#9E9E9E".toColorInt()
        }
        setStatusDotColor(dotColor)
    }
}
