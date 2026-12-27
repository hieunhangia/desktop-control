package com.gehihi.android.config

import org.junit.Assert.assertEquals
import org.junit.Test

class AgentConfigTest {

    @Test
    fun variantIdentity_matchesGehihiVoiceControlMobile() {
        assertEquals("android_bridge_gehihi_voice_control_mobile", VariantIdentity.NATIVE_LIB_NAME)
        assertEquals("gehihi_voice_control_mobile_config", VariantIdentity.PREFS_NAME)
        assertEquals("gehihi_voice_control_mobile_agent", VariantIdentity.NOTIFICATION_CHANNEL_ID)
        assertEquals("com.gehihivoicecontrolmobile.android.action", VariantIdentity.ACTION_PREFIX)
        assertEquals("gehihi-voice-control-mobile", VariantIdentity.CLIPBOARD_LABEL)
        assertEquals("Aoede", VariantIdentity.DEFAULT_VOICE)
    }

    @Test
    fun defaults_matchGehihiVariantSpecifics() {
        val config = AgentConfig.defaults()
        assertEquals("Aoede", config.voice)
        assertEquals("medium", config.secondarySummaryValue())
        assertEquals("Aoede", config.toBridgeConfig().voice)
    }
}
