package com.gehihi.android.ui

import com.gehihi.android.config.AgentConfig
import com.gehihi.android.config.CoreAgentConfigData

class SettingsActivity : BaseSettingsActivity() {
    override fun buildCandidateConfig(core: CoreAgentConfigData): AgentConfig =
        AgentConfig.fromCore(core)
}
