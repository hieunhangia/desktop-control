package com.gehihi.android.bridge

import com.gehihi.android.accessibility.AccessibilityActions
import com.gehihi.android.system.SystemActions
import com.gehihi.android.uniffi.PromptBridgeEvent
import com.gehihi.android.uniffi.PromptHostCallback

class PromptHostRequestDispatcher(
    accessibilityProvider: () -> AccessibilityActions?,
    systemActions: SystemActions,
    onSnapshotOverlayVisibility: ((Boolean) -> Unit)? = null,
    onTapIndicator: ((Double, Double) -> Unit)? = null,
    private val onBridgeEvent: (PromptBridgeEvent) -> Unit
) : BaseHostRequestDispatcher(
    accessibilityProvider = accessibilityProvider,
    systemActions = systemActions,
    onSnapshotOverlayVisibility = onSnapshotOverlayVisibility,
    onTapIndicator = onTapIndicator
), PromptHostCallback {

    override fun onEvent(event: PromptBridgeEvent) {
        onBridgeEvent(event)
    }
}
