package com.gehihi.android.overlay

import android.content.Context
import com.gehihi.android.config.AgentConfig

object AgentOverlayFactory {
    fun create(
        context: Context,
        @Suppress("UNUSED_PARAMETER") config: AgentConfig,
        onMicToggle: () -> Unit,
        onCancelTools: () -> Unit,
        onStop: () -> Unit
    ): AgentOverlay = FloatingPillOverlay(
        context = context,
        onMicToggle = onMicToggle,
        onCancelTools = onCancelTools,
        onStop = onStop
    )
}
