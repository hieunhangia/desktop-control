package com.gehihi.android.bridge

import com.gehihi.android.accessibility.AccessibilityActions
import com.gehihi.android.system.SystemActions
import com.gehihi.android.uniffi.AndroidBridgeEvent
import com.gehihi.android.uniffi.AndroidHostCallback

class HostRequestDispatcher(
    accessibilityProvider: () -> AccessibilityActions?,
    systemActions: SystemActions,
    onSnapshotOverlayVisibility: ((Boolean) -> Unit)? = null,
    onTapIndicator: ((Double, Double) -> Unit)? = null,
    private val onBridgeEvent: (AndroidBridgeEvent) -> Unit
) : BaseHostRequestDispatcher(
    accessibilityProvider = accessibilityProvider,
    systemActions = systemActions,
    onSnapshotOverlayVisibility = onSnapshotOverlayVisibility,
    onTapIndicator = onTapIndicator
), AndroidHostCallback {

    override fun onEvent(event: AndroidBridgeEvent) {
        onBridgeEvent(event)
    }
}
