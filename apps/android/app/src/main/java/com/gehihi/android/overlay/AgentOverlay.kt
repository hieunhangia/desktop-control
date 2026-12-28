package com.gehihi.android.overlay

import com.gehihi.android.config.AgentConfig
import com.gehihi.android.service.AgentSessionUiState

interface AgentOverlay {
    fun show()
    fun hide()
    fun setTemporarilyHiddenSync(hidden: Boolean)
    fun updateState(state: AgentSessionUiState)
    fun prepareBeforeSessionStart(config: AgentConfig) {}
    fun onConfigUpdated(config: AgentConfig) {}
}
