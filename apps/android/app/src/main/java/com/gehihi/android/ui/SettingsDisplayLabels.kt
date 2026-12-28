package com.gehihi.android.ui

import android.content.Context
import com.gehihi.android.R
import com.gehihi.android.config.CoreAgentConfig

object SettingsDisplayLabels {
    fun thinkingLevelOptions(context: Context): List<LabeledOption> = listOf(
        LabeledOption("minimal", context.getString(R.string.option_thinking_minimal)),
        LabeledOption("low", context.getString(R.string.option_thinking_low)),
        LabeledOption("medium", context.getString(R.string.option_thinking_medium)),
        LabeledOption("high", context.getString(R.string.option_thinking_high))
    )

    fun mediaResolutionOptions(context: Context): List<LabeledOption> = listOf(
        LabeledOption("low", context.getString(R.string.option_media_resolution_low)),
        LabeledOption("medium", context.getString(R.string.option_media_resolution_medium)),
        LabeledOption("high", context.getString(R.string.option_media_resolution_high)),
        LabeledOption("auto", context.getString(R.string.option_media_resolution_auto))
    )

    fun groundingProviderOptions(context: Context): List<LabeledOption> = listOf(
        LabeledOption(
            CoreAgentConfig.GROUNDING_PROVIDER_OFF,
            context.getString(R.string.option_grounding_off)
        ),
        LabeledOption(
            CoreAgentConfig.GROUNDING_PROVIDER_OPENAI,
            context.getString(R.string.option_grounding_openai)
        ),
        LabeledOption(
            CoreAgentConfig.GROUNDING_PROVIDER_GOOGLE,
            context.getString(R.string.option_grounding_google)
        ),
        LabeledOption(
            CoreAgentConfig.GROUNDING_PROVIDER_GEMINI_PLATFORM_EXPRESS,
            context.getString(R.string.option_grounding_gemini_platform_express)
        )
    )

    fun thinkingLevelLabel(context: Context, value: String): String =
        LabeledOptions.labelFor(thinkingLevelOptions(context), value)

    fun mediaResolutionLabel(context: Context, value: String): String =
        LabeledOptions.labelFor(mediaResolutionOptions(context), value)

    fun groundingProviderLabel(context: Context, value: String): String =
        LabeledOptions.labelFor(groundingProviderOptions(context), value)
}
