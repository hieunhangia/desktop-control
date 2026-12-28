package com.gehihi.android.overlay

import android.content.Context
import com.gehihi.android.config.AgentConfig

object AgentOverlayFactory {
    fun create(
        context: Context,
        config: AgentConfig,
        onMicToggle: () -> Unit,
        onCancelTools: () -> Unit,
        onStop: () -> Unit
    ): AgentOverlay = FloatingAvatarOverlay(
        context = context,
        initialConfig = config,
        onMicToggle = onMicToggle,
        onCancelTools = onCancelTools,
        onStop = onStop
    )
}
