package com.gehihi.android.config

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit

class PromptAgentConfigStore(
    context: Context,
    private val secretCipher: SecretCipher =
        AndroidKeyStoreCipher(SecretStoreHelper.defaultAlias(VariantIdentity.PREFS_NAME))
) {
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(VariantIdentity.PREFS_NAME, Context.MODE_PRIVATE)

    private fun loadSecret(key: String): String =
        secretCipher.decrypt(prefs.getString(key, "").orEmpty())

    fun load(): PromptAgentConfig {
        val workerProvider = LlmProviderSpec.normalizeProvider(
            prefs.getString(KEY_WORKER_PROVIDER, PromptAgentConfig.DEFAULT_WORKER_PROVIDER).orEmpty()
        ).ifEmpty { PromptAgentConfig.DEFAULT_WORKER_PROVIDER }
        val workerBaseUrl = if (workerProvider == LlmProviderSpec.PROVIDER_OPENAI) {
            prefs.getString(KEY_WORKER_BASE_URL, "").orEmpty()
        } else {
            ""
        }

        val reflectionProvider = LlmProviderSpec.normalizeProvider(
            prefs.getString(KEY_REFLECTION_PROVIDER, "").orEmpty()
        )
        val reflectionBaseUrl = if (reflectionProvider == LlmProviderSpec.PROVIDER_OPENAI) {
            prefs.getString(KEY_REFLECTION_BASE_URL, "").orEmpty()
        } else {
            ""
        }

        val groundingProvider = LlmProviderSpec.normalizeProvider(
            prefs.getString(KEY_GROUNDING_PROVIDER, "").orEmpty()
        )
        val groundingBaseUrl = if (groundingProvider == LlmProviderSpec.PROVIDER_OPENAI) {
            prefs.getString(KEY_GROUNDING_BASE_URL, "").orEmpty()
        } else {
            ""
        }

        return PromptAgentConfig(
            workerProvider = workerProvider,
            workerBaseUrl = workerBaseUrl,
            workerModel = prefs.getString(KEY_WORKER_MODEL, PromptAgentConfig.DEFAULT_WORKER_MODEL)
                ?: PromptAgentConfig.DEFAULT_WORKER_MODEL,
            workerApiKey = loadSecret(KEY_WORKER_API_KEY),
            workerTimeoutMs = prefs.getString(KEY_WORKER_TIMEOUT_MS, "").orEmpty(),
            enableReflection = prefs.getBoolean(KEY_ENABLE_REFLECTION, true),
            reflectionProvider = reflectionProvider,
            reflectionBaseUrl = reflectionBaseUrl,
            reflectionModel = if (reflectionProvider.isNotEmpty()) {
                prefs.getString(KEY_REFLECTION_MODEL, "").orEmpty()
            } else {
                ""
            },
            reflectionApiKey = if (reflectionProvider.isNotEmpty()) {
                loadSecret(KEY_REFLECTION_API_KEY)
            } else {
                ""
            },
            reflectionTimeoutMs = if (reflectionProvider.isNotEmpty()) {
                prefs.getString(KEY_REFLECTION_TIMEOUT_MS, "").orEmpty()
            } else {
                ""
            },
            groundingProvider = groundingProvider,
            groundingBaseUrl = groundingBaseUrl,
            groundingModel = if (groundingProvider.isNotEmpty()) {
                prefs.getString(KEY_GROUNDING_MODEL, "").orEmpty()
            } else {
                ""
            },
            groundingApiKey = if (groundingProvider.isNotEmpty()) {
                loadSecret(KEY_GROUNDING_API_KEY)
            } else {
                ""
            },
            groundingTimeoutMs = if (groundingProvider.isNotEmpty()) {
                prefs.getString(KEY_GROUNDING_TIMEOUT_MS, "").orEmpty()
            } else {
                ""
            },
            tavilyApiKey = loadSecret(KEY_TAVILY_API_KEY),
            maxSteps = prefs.getInt(KEY_MAX_STEPS, PromptAgentConfig.DEFAULT_MAX_STEPS)
                .coerceIn(PromptAgentConfig.MIN_MAX_STEPS, PromptAgentConfig.MAX_MAX_STEPS),
            maxTrajectoryImages = prefs.getInt(
                KEY_MAX_TRAJECTORY_IMAGES,
                PromptAgentConfig.DEFAULT_MAX_TRAJECTORY_IMAGES
            ).coerceIn(
                PromptAgentConfig.MIN_MAX_TRAJECTORY_IMAGES,
                PromptAgentConfig.MAX_MAX_TRAJECTORY_IMAGES
            ),
            maxToolCallsPerTurn = prefs.getInt(
                KEY_MAX_TOOL_CALLS_PER_TURN,
                PromptAgentConfig.DEFAULT_MAX_TOOL_CALLS_PER_TURN
            ).coerceIn(
                PromptAgentConfig.MIN_MAX_TOOL_CALLS_PER_TURN,
                PromptAgentConfig.MAX_MAX_TOOL_CALLS_PER_TURN
            ),
            toolTimeoutMs = prefs.getString(KEY_TOOL_TIMEOUT_MS, "").orEmpty(),
            enabledTools = EnabledToolsConfig(
                webSearch = prefs.getBoolean(KEY_TOOL_WEB_SEARCH, false),
                typeText = prefs.getBoolean(KEY_TOOL_TYPE_TEXT, true),
                clipboard = prefs.getBoolean(KEY_TOOL_CLIPBOARD, true),
                clickScreen = prefs.getBoolean(KEY_TOOL_CLICK_SCREEN, true),
                scrollScreen = prefs.getBoolean(KEY_TOOL_SCROLL_SCREEN, true),
                dragScreen = prefs.getBoolean(KEY_TOOL_DRAG_SCREEN, true),
                systemControl = prefs.getBoolean(KEY_TOOL_SYSTEM_CONTROL, true),
                deviceControl = prefs.getBoolean(KEY_TOOL_DEVICE_CONTROL, true)
            ),
            showTapIndicator = prefs.getBoolean(KEY_SHOW_TAP_INDICATOR, true),
            allowAiToSeeOverlay = prefs.getBoolean(KEY_ALLOW_AI_TO_SEE_OVERLAY, false)
        )
    }

    fun save(config: PromptAgentConfig) {
        val norm = config.normalized()
        prefs.edit {
            putString(KEY_WORKER_PROVIDER, norm.workerProvider)
            putString(KEY_WORKER_BASE_URL, norm.workerBaseUrl)
            putString(KEY_WORKER_MODEL, norm.workerModel)
            putString(KEY_WORKER_API_KEY, secretCipher.encrypt(norm.workerApiKey))
            putString(KEY_WORKER_TIMEOUT_MS, norm.workerTimeoutMs)
            putBoolean(KEY_ENABLE_REFLECTION, norm.enableReflection)
            putString(KEY_REFLECTION_PROVIDER, norm.reflectionProvider)
            putString(KEY_REFLECTION_BASE_URL, norm.reflectionBaseUrl)
            putString(KEY_REFLECTION_MODEL, norm.reflectionModel)
            putString(KEY_REFLECTION_API_KEY, secretCipher.encrypt(norm.reflectionApiKey))
            putString(KEY_REFLECTION_TIMEOUT_MS, norm.reflectionTimeoutMs)
            putString(KEY_GROUNDING_PROVIDER, norm.groundingProvider)
            putString(KEY_GROUNDING_BASE_URL, norm.groundingBaseUrl)
            putString(KEY_GROUNDING_MODEL, norm.groundingModel)
            putString(KEY_GROUNDING_API_KEY, secretCipher.encrypt(norm.groundingApiKey))
            putString(KEY_GROUNDING_TIMEOUT_MS, norm.groundingTimeoutMs)
            putString(KEY_TAVILY_API_KEY, secretCipher.encrypt(norm.tavilyApiKey))
            putInt(KEY_MAX_STEPS, norm.maxSteps)
            putInt(KEY_MAX_TRAJECTORY_IMAGES, norm.maxTrajectoryImages)
            putInt(KEY_MAX_TOOL_CALLS_PER_TURN, norm.maxToolCallsPerTurn)
            putString(KEY_TOOL_TIMEOUT_MS, norm.toolTimeoutMs)
            putBoolean(KEY_TOOL_WEB_SEARCH, norm.enabledTools.webSearch)
            putBoolean(KEY_TOOL_TYPE_TEXT, norm.enabledTools.typeText)
            putBoolean(KEY_TOOL_CLIPBOARD, norm.enabledTools.clipboard)
            putBoolean(KEY_TOOL_CLICK_SCREEN, norm.enabledTools.clickScreen)
            putBoolean(KEY_TOOL_SCROLL_SCREEN, norm.enabledTools.scrollScreen)
            putBoolean(KEY_TOOL_DRAG_SCREEN, norm.enabledTools.dragScreen)
            putBoolean(KEY_TOOL_SYSTEM_CONTROL, norm.enabledTools.systemControl)
            putBoolean(KEY_TOOL_DEVICE_CONTROL, norm.enabledTools.deviceControl)
            putBoolean(KEY_SHOW_TAP_INDICATOR, norm.showTapIndicator)
            putBoolean(KEY_ALLOW_AI_TO_SEE_OVERLAY, norm.allowAiToSeeOverlay)
        }
    }

    fun resetToDefaults(preserveApiKeys: Boolean = true): PromptAgentConfig {
        val current = if (preserveApiKeys) load() else null
        val defaults = if (current != null) {
            PromptAgentConfig.defaults().copy(
                workerApiKey = current.workerApiKey,
                tavilyApiKey = current.tavilyApiKey
            )
        } else {
            PromptAgentConfig.defaults()
        }
        save(defaults)
        return defaults
    }

    companion object {
        const val PREFS_NAME = VariantIdentity.PREFS_NAME

        private const val KEY_WORKER_PROVIDER = "worker_provider"
        private const val KEY_WORKER_BASE_URL = "worker_base_url"
        private const val KEY_WORKER_MODEL = "worker_model"
        private const val KEY_WORKER_API_KEY = "worker_api_key"
        private const val KEY_WORKER_TIMEOUT_MS = "worker_timeout_ms"

        private const val KEY_ENABLE_REFLECTION = "enable_reflection"
        private const val KEY_REFLECTION_PROVIDER = "reflection_provider"
        private const val KEY_REFLECTION_BASE_URL = "reflection_base_url"
        private const val KEY_REFLECTION_MODEL = "reflection_model"
        private const val KEY_REFLECTION_API_KEY = "reflection_api_key"
        private const val KEY_REFLECTION_TIMEOUT_MS = "reflection_timeout_ms"

        private const val KEY_GROUNDING_PROVIDER = "grounding_provider"
        private const val KEY_GROUNDING_BASE_URL = "grounding_base_url"
        private const val KEY_GROUNDING_MODEL = "grounding_model"
        private const val KEY_GROUNDING_API_KEY = "grounding_api_key"
        private const val KEY_GROUNDING_TIMEOUT_MS = "grounding_timeout_ms"

        private const val KEY_TAVILY_API_KEY = "tavily_api_key"
        private const val KEY_MAX_STEPS = "max_steps"
        private const val KEY_MAX_TRAJECTORY_IMAGES = "max_trajectory_images"
        private const val KEY_MAX_TOOL_CALLS_PER_TURN = "max_tool_calls_per_turn"
        private const val KEY_TOOL_TIMEOUT_MS = "tool_timeout_ms"

        private const val KEY_TOOL_WEB_SEARCH = "tool_web_search_enabled"
        private const val KEY_TOOL_TYPE_TEXT = "tool_type_text_enabled"
        private const val KEY_TOOL_CLIPBOARD = "tool_clipboard_enabled"
        private const val KEY_TOOL_CLICK_SCREEN = "tool_click_screen_enabled"
        private const val KEY_TOOL_SCROLL_SCREEN = "tool_scroll_screen_enabled"
        private const val KEY_TOOL_DRAG_SCREEN = "tool_drag_screen_enabled"
        private const val KEY_TOOL_SYSTEM_CONTROL = "tool_system_control_enabled"
        private const val KEY_TOOL_DEVICE_CONTROL = "tool_device_control_enabled"
        private const val KEY_SHOW_TAP_INDICATOR = "show_tap_indicator"
        private const val KEY_ALLOW_AI_TO_SEE_OVERLAY = "allow_ai_to_see_overlay"
    }
}
