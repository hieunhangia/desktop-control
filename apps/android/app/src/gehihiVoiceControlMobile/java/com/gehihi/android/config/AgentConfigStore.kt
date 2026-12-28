package com.gehihi.android.config

import android.content.Context
import android.content.SharedPreferences

class AgentConfigStore(context: Context) : BaseAgentConfigStore(context) {
    override fun buildConfig(core: CoreAgentConfigData, prefs: SharedPreferences): AgentConfig {
        val voice = if (core.voice.trim() in AgentConfig.SUPPORTED_VOICES) {
            core.voice
        } else {
            AgentConfig.DEFAULT_VOICE
        }
        return AgentConfig.fromCore(core.copy(voice = voice))
    }
}
