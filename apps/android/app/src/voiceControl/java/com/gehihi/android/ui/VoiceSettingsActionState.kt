package com.gehihi.android.ui

import com.gehihi.android.config.AgentConfig

fun computeSettingsActionState(
    savedNormalized: AgentConfig,
    currentCandidate: AgentConfig?
): SettingsActionState = computeSettingsActionState(
    savedNormalized = savedNormalized,
    currentCandidate = currentCandidate,
    normalize = { it.normalized() },
    isDifferentFromDefaults = { it.isDifferentFromDefaults(preserveApiKeys = true) }
)
