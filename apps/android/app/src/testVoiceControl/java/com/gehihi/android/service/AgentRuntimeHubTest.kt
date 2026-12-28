package com.gehihi.android.service

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class AgentRuntimeHubTest {

    @Test
    fun shouldHideFloatingOverlayForSnapshot_handlesAllFourStates() {
        // hidden = true, allow = false -> hide overlay
        assertEquals(
            true,
            AgentRuntimeHub.shouldHideFloatingOverlayForSnapshot(
                hidden = true,
                allowAiToSeeOverlay = false
            )
        )
        // hidden = true, allow = true -> leave overlay visible
        assertNull(
            AgentRuntimeHub.shouldHideFloatingOverlayForSnapshot(
                hidden = true,
                allowAiToSeeOverlay = true
            )
        )
        // hidden = false, allow = false -> restore overlay visibility
        assertEquals(
            false,
            AgentRuntimeHub.shouldHideFloatingOverlayForSnapshot(
                hidden = false,
                allowAiToSeeOverlay = false
            )
        )
        // hidden = false, allow = true -> still restore visibility (mid-snapshot toggle recovery)
        assertEquals(
            false,
            AgentRuntimeHub.shouldHideFloatingOverlayForSnapshot(
                hidden = false,
                allowAiToSeeOverlay = true
            )
        )
    }
}
