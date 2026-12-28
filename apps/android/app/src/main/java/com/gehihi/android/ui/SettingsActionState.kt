package com.gehihi.android.ui

data class SettingsActionState(
    val canSave: Boolean,
    val canResetToDefaults: Boolean
)

fun <T> computeSettingsActionState(
    savedNormalized: T,
    currentCandidate: T?,
    normalize: (T) -> T,
    isDifferentFromDefaults: (T) -> Boolean
): SettingsActionState {
    if (currentCandidate == null) {
        return SettingsActionState(
            canSave = true,
            canResetToDefaults = true
        )
    }
    val normalized = normalize(currentCandidate)
    return SettingsActionState(
        canSave = normalized != savedNormalized,
        canResetToDefaults = isDifferentFromDefaults(normalized)
    )
}
