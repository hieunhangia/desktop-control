package com.gehihi.android.config

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class AgentConfigTest {

    @Test
    fun variantIdentity_matchesGewibuVoiceControlMobile() {
        assertEquals("android_bridge_gewibu_voice_control_mobile", VariantIdentity.NATIVE_LIB_NAME)
        assertEquals("gewibu_voice_control_mobile_config", VariantIdentity.PREFS_NAME)
        assertEquals("gewibu_voice_control_mobile_agent", VariantIdentity.NOTIFICATION_CHANNEL_ID)
        assertEquals("com.gewibuvoicecontrolmobile.android.action", VariantIdentity.ACTION_PREFIX)
        assertEquals("gewibu-voice-control-mobile", VariantIdentity.CLIPBOARD_LABEL)
        assertEquals("ja-jp-assistant-7", VariantIdentity.DEFAULT_VOICE)
    }

    @Test
    fun defaults_matchGewibuVariantSpecifics() {
        val config = AgentConfig.defaults()
        assertEquals("ja-jp-assistant-7", config.voice)
        assertEquals("anime_cute", config.voiceFxPreset)
        assertEquals("", config.voicePitchSemitones)
        assertEquals("", config.voiceFormantBrightness)
        assertEquals("", config.voiceChestCutDb)
        assertEquals("", config.avatarModel)
        assertEquals("1x", config.avatarScalePreset)
    }

    @Test
    fun validate_rejectsInvalidVoiceFxValues() {
        assertFalse(AgentConfig(geminiApiKey = "k", voiceFxPreset = "chipmunk").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", voicePitchSemitones = "20.0").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", voicePitchSemitones = "NaN").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", voiceFormantBrightness = "1.5").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", voiceChestCutDb = "-13.0").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", voiceChestCutDb = "7.0").validate().isEmpty())
        assertFalse(AgentConfig(geminiApiKey = "k", avatarScalePreset = "9x").validate().isEmpty())
    }

    @Test
    fun toBridgeConfig_emitsVoiceFxDefaultsAndOverrides() {
        val defaults = AgentConfig(geminiApiKey = "k").toBridgeConfig()
        assertEquals("ja-jp-assistant-7", defaults.voice)
        assertEquals("anime_cute", defaults.voiceFx.preset)
        assertNull(defaults.voiceFx.pitchSemitones)
        assertNull(defaults.voiceFx.formantBrightness)
        assertNull(defaults.voiceFx.chestCutDb)

        val overrides = AgentConfig(
            geminiApiKey = "k",
            voiceFxPreset = "anime_soft",
            voicePitchSemitones = "2.4",
            voiceFormantBrightness = "0.35",
            voiceChestCutDb = "-4.5"
        ).toBridgeConfig()
        assertEquals("anime_soft", overrides.voiceFx.preset)
        assertEquals(2.4f, overrides.voiceFx.pitchSemitones!!, 1e-5f)
        assertEquals(0.35f, overrides.voiceFx.formantBrightness!!, 1e-5f)
        assertEquals(-4.5f, overrides.voiceFx.chestCutDb!!, 1e-5f)
    }

    @Test
    fun toString_includesVoiceFxFields() {
        val rendered = AgentConfig(
            geminiApiKey = "gem-secret-123",
            voiceFxPreset = "anime_soft",
            voicePitchSemitones = "2.4",
            voiceFormantBrightness = "0.35",
            voiceChestCutDb = "-4.5",
            avatarModel = "miku",
            avatarScalePreset = "1.3x"
        ).toString()
        assertTrue(rendered.contains("voiceFxPreset=anime_soft"))
        assertTrue(rendered.contains("voicePitchSemitones=2.4"))
        assertTrue(rendered.contains("voiceFormantBrightness=0.35"))
        assertTrue(rendered.contains("voiceChestCutDb=-4.5"))
        assertTrue(rendered.contains("avatarModel=miku"))
        assertTrue(rendered.contains("avatarScalePreset=1.3x"))
        assertFalse(rendered.contains("gem-secret-123"))
    }

    @Test
    fun validate_acceptsFreeTextVoice() {
        val cfg = AgentConfig(
            geminiApiKey = "k",
            voice = "custom-anime-voice-42",
            enabledTools = EnabledToolsConfig(webSearch = false)
        )
        assertTrue(cfg.validate().isEmpty())
    }

    @Test
    fun normalizedAndDifferentFromDefaults_handlesVoiceFxOff() {
        val offWithStaleOverrides = AgentConfig.defaults().copy(
            geminiApiKey = "gem",
            tavilyApiKey = "tvly",
            voiceFxPreset = "  OFF  ",
            voicePitchSemitones = "  2.5  ",
            voiceFormantBrightness = " 0.3 ",
            voiceChestCutDb = " -3.0 "
        ).normalized()
        assertEquals("off", offWithStaleOverrides.voiceFxPreset)
        assertEquals("", offWithStaleOverrides.voicePitchSemitones)
        assertEquals("", offWithStaleOverrides.voiceFormantBrightness)
        assertEquals("", offWithStaleOverrides.voiceChestCutDb)

        val defaultWithKeys = AgentConfig.defaults().copy(
            geminiApiKey = "gem",
            tavilyApiKey = "tvly"
        )
        assertFalse(defaultWithKeys.isDifferentFromDefaults(preserveApiKeys = true))
        assertTrue(defaultWithKeys.isDifferentFromDefaults(preserveApiKeys = false))

        val changedFx = defaultWithKeys.copy(voiceFxPreset = "anime_soft")
        assertTrue(changedFx.isDifferentFromDefaults(preserveApiKeys = true))

        val changedAvatar = defaultWithKeys.copy(
            avatarModel = "  miku  ",
            avatarScalePreset = "  1.6X  "
        )
        assertTrue(changedAvatar.isDifferentFromDefaults(preserveApiKeys = true))
        val normAvatar = changedAvatar.normalized()
        assertEquals("miku", normAvatar.avatarModel)
        assertEquals("1.6x", normAvatar.avatarScalePreset)

        val allowOverlay = defaultWithKeys.copy(allowAiToSeeOverlay = true)
        assertTrue(allowOverlay.isDifferentFromDefaults(preserveApiKeys = true))
        assertTrue(allowOverlay.normalized().allowAiToSeeOverlay)
        assertTrue(allowOverlay.toString().contains("allowAiToSeeOverlay=true"))
        assertFalse(defaultWithKeys.allowAiToSeeOverlay)
    }
}
