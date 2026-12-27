package com.gehihi.android.config

import android.content.Context
import android.content.SharedPreferences

class AgentConfigStore(context: Context) : BaseAgentConfigStore(context) {
    override fun buildConfig(core: CoreAgentConfigData, prefs: SharedPreferences): AgentConfig =
        AgentConfig.fromCore(core)
}
