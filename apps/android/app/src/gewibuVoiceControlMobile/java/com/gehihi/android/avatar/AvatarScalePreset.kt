package com.gehihi.android.avatar

enum class AvatarScalePreset(
    val key: String,
    val multiplier: Float,
    val label: String
) {
    ONE_X("1x", 1.0f, "1x"),
    ONE_POINT_THREE_X("1.3x", 1.3f, "1.3x"),
    ONE_POINT_SIX_X("1.6x", 1.6f, "1.6x"),
    TWO_X("2x", 2.0f, "2x"),
    HALF("0.5x", 0.5f, "0.5x");

    fun next(): AvatarScalePreset = when (this) {
        ONE_X -> ONE_POINT_THREE_X
        ONE_POINT_THREE_X -> ONE_POINT_SIX_X
        ONE_POINT_SIX_X -> TWO_X
        TWO_X -> HALF
        HALF -> ONE_X
    }

    val isCompact: Boolean
        get() = this == HALF

    companion object {
        const val DEFAULT_KEY = "1x"

        val ALL_KEYS: List<String> = entries.map { it.key }

        fun fromKey(raw: String?): AvatarScalePreset {
            val normalized = raw?.trim()?.lowercase().orEmpty()
            return entries.firstOrNull { it.key == normalized } ?: ONE_X
        }

        fun isValidKey(raw: String?): Boolean {
            val normalized = raw?.trim()?.lowercase().orEmpty()
            return entries.any { it.key == normalized }
        }
    }
}
