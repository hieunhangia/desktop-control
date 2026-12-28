package com.gehihi.android.ui

import com.gehihi.android.config.AgentConfig
import com.gehihi.android.config.CoreAgentConfig
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsStateAndLabelsTest {

    private val sampleOptions = listOf(
        LabeledOption("minimal", "Nhanh nhất (mặc định)"),
        LabeledOption("low", "Nhẹ"),
        LabeledOption("medium", "Cân bằng"),
        LabeledOption("high", "Suy nghĩ sâu")
    )

    @Test
    fun labeledOptions_labelFor_matchesCaseInsensitiveAndFallsBackToFirst() {
        assertEquals("Cân bằng", LabeledOptions.labelFor(sampleOptions, "medium"))
        assertEquals("Suy nghĩ sâu", LabeledOptions.labelFor(sampleOptions, "  HIGH  "))
        assertEquals("Nhanh nhất (mặc định)", LabeledOptions.labelFor(sampleOptions, "unknown"))
        assertEquals("Nhanh nhất (mặc định)", LabeledOptions.labelFor(sampleOptions, ""))
    }

    @Test
    fun labeledOptions_valueForLabel_matchesExactLabelCanonicalValueAndFallsBack() {
        assertEquals("medium", LabeledOptions.valueForLabel(sampleOptions, "Cân bằng", "minimal"))
        assertEquals("high", LabeledOptions.valueForLabel(sampleOptions, "  Suy nghĩ sâu  ", "minimal"))
        assertEquals("low", LabeledOptions.valueForLabel(sampleOptions, "  LOW ", "minimal"))
        assertEquals("minimal", LabeledOptions.valueForLabel(sampleOptions, "không khớp", "minimal"))
        assertEquals("minimal", LabeledOptions.valueForLabel(sampleOptions, "   ", "minimal"))
    }

    @Test
    fun computeSettingsActionState_unchangedDefaultWithApiKeys_disablesBoth() {
        val saved = AgentConfig.defaults().copy(
            geminiApiKey = "gem-key",
            tavilyApiKey = "tavily-key"
        ).normalized()
        val state = computeSettingsActionState(saved, saved)
        assertFalse(state.canSave)
        assertFalse(state.canResetToDefaults)
    }

    @Test
    fun computeSettingsActionState_changedApiKeyOnlyOnDefault_enablesSaveOnly() {
        val saved = AgentConfig.defaults().copy(
            geminiApiKey = "gem-key",
            tavilyApiKey = "tavily-key"
        ).normalized()
        val candidate = saved.copy(geminiApiKey = "gem-key-2")
        val state = computeSettingsActionState(saved, candidate)
        assertTrue(state.canSave)
        assertFalse(state.canResetToDefaults)
    }

    @Test
    fun computeSettingsActionState_changedNonKeyField_enablesBoth() {
        val saved = AgentConfig.defaults().normalized()
        val candidate = saved.copy(thinkingLevel = "high")
        val state = computeSettingsActionState(saved, candidate)
        assertTrue(state.canSave)
        assertTrue(state.canResetToDefaults)
    }

    @Test
    fun computeSettingsActionState_revertedWithWhitespaceAndStaleGroundingFields_disablesSave() {
        val saved = AgentConfig.defaults().copy(
            geminiApiKey = "gem",
            tavilyApiKey = "tavily"
        ).normalized()
        val candidate = saved.copy(
            geminiApiKey = "  gem  ",
            thinkingLevel = "  MINIMAL ",
            groundingProvider = CoreAgentConfig.GROUNDING_PROVIDER_OFF,
            groundingBaseUrl = "https://stale.example/v1",
            groundingModel = "stale-model",
            groundingApiKey = "stale-key",
            groundingTimeoutMs = "9999"
        )
        val state = computeSettingsActionState(saved, candidate)
        assertFalse(state.canSave)
        assertFalse(state.canResetToDefaults)
    }

    @Test
    fun computeSettingsActionState_savedNonDefaultUnchanged_disablesSaveEnablesReset() {
        val saved = AgentConfig.defaults().copy(
            maxToolCallsPerTurn = 80
        ).normalized()
        val state = computeSettingsActionState(saved, saved)
        assertFalse(state.canSave)
        assertTrue(state.canResetToDefaults)
    }

    @Test
    fun computeSettingsActionState_savedNonDefaultEditedBackToDefault_enablesSaveDisablesReset() {
        val saved = AgentConfig.defaults().copy(
            showTapIndicator = false
        ).normalized()
        val candidate = saved.copy(showTapIndicator = true)
        val state = computeSettingsActionState(saved, candidate)
        assertTrue(state.canSave)
        assertFalse(state.canResetToDefaults)
    }

    @Test
    fun computeSettingsActionState_savedExpressWithStaleBaseUrl_disablesSaveEnablesReset() {
        val saved = AgentConfig.defaults().copy(
            geminiApiKey = "gem",
            groundingProvider = CoreAgentConfig.GROUNDING_PROVIDER_GEMINI_PLATFORM_EXPRESS,
            groundingModel = "gemini-2.5-flash",
            groundingApiKey = "express-key"
        ).normalized()
        val candidate = saved.copy(
            groundingBaseUrl = "https://stale.example/v1"
        )
        val state = computeSettingsActionState(saved, candidate)
        assertFalse(state.canSave)
        assertTrue(state.canResetToDefaults)
    }

    @Test
    fun computeSettingsActionState_nullCandidate_enablesBoth() {
        val saved = AgentConfig.defaults().normalized()
        val state = computeSettingsActionState(saved, null)
        assertTrue(state.canSave)
        assertTrue(state.canResetToDefaults)
    }
}
