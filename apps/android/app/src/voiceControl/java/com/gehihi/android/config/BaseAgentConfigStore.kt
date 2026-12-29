package com.gehihi.android.config

import android.content.Context
import android.content.SharedPreferences
import androidx.core.content.edit

abstract class BaseAgentConfigStore(
    context: Context,
    private val secretCipher: SecretCipher =
        AndroidKeyStoreCipher(SecretStoreHelper.defaultAlias(VariantIdentity.PREFS_NAME))
) {
    protected val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(VariantIdentity.PREFS_NAME, Context.MODE_PRIVATE)

    private fun loadSecret(key: String): String =
        secretCipher.decrypt(prefs.getString(key, "").orEmpty())

    fun load(): AgentConfig = buildConfig(loadCore(), prefs)

    fun save(config: AgentConfig) {
        prefs.edit {
            saveCore(this, config)
            saveExtra(this, config)
        }
    }

    fun resetToDefaults(preserveApiKeys: Boolean = false): AgentConfig {
        val current = if (preserveApiKeys) load() else null
        val defaults = if (current != null) {
            AgentConfig.defaults().copy(
                geminiApiKey = current.geminiApiKey,
                tavilyApiKey = current.tavilyApiKey
            )
        } else {
            AgentConfig.defaults()
        }
        save(defaults)
        return defaults
    }

    protected abstract fun buildConfig(core: CoreAgentConfigData, prefs: SharedPreferences): AgentConfig

    protected open fun saveExtra(editor: SharedPreferences.Editor, config: AgentConfig) {}

    private fun loadCore(): CoreAgentConfigData {
        val rawThinking = prefs.getString(KEY_THINKING_LEVEL, CoreAgentConfig.DEFAULT_THINKING_LEVEL)
            ?.trim()
            ?.lowercase()
            .orEmpty()
        val thinkingLevel = if (rawThinking in CoreAgentConfig.THINKING_LEVELS) {
            rawThinking
        } else {
            CoreAgentConfig.DEFAULT_THINKING_LEVEL
        }

        val rawMediaRes = prefs.getString(KEY_MEDIA_RESOLUTION, CoreAgentConfig.DEFAULT_MEDIA_RESOLUTION)
            ?.trim()
            ?.lowercase()
            .orEmpty()
        val mediaResolution = if (rawMediaRes in CoreAgentConfig.MEDIA_RESOLUTIONS) {
            rawMediaRes
        } else {
            CoreAgentConfig.DEFAULT_MEDIA_RESOLUTION
        }

        val groundingProvider = CoreAgentConfig.normalizeGroundingProvider(
            prefs.getString(KEY_GROUNDING_PROVIDER, "").orEmpty()
        )

        val rawGroundingBaseUrl = prefs.getString(KEY_GROUNDING_BASE_URL, "") ?: ""
        val groundingBaseUrl =
            if (groundingProvider != CoreAgentConfig.GROUNDING_PROVIDER_OPENAI) {
                ""
            } else {
                rawGroundingBaseUrl
            }

        return CoreAgentConfigData(
            geminiApiKey = loadSecret(KEY_GEMINI_API_KEY),
            voice = prefs.getString(KEY_VOICE, VariantIdentity.DEFAULT_VOICE)
                ?.takeIf { it.isNotBlank() }
                ?: VariantIdentity.DEFAULT_VOICE,
            thinkingLevel = thinkingLevel,
            mediaResolution = mediaResolution,
            tavilyApiKey = loadSecret(KEY_TAVILY_API_KEY),
            maxToolCallsPerTurn = prefs.getInt(
                KEY_MAX_TOOL_CALLS_PER_TURN,
                CoreAgentConfig.DEFAULT_MAX_TOOL_CALLS_PER_TURN
            ).coerceIn(
                CoreAgentConfig.MIN_MAX_TOOL_CALLS_PER_TURN,
                CoreAgentConfig.MAX_MAX_TOOL_CALLS_PER_TURN
            ),
            enabledTools = EnabledToolsConfig(
                webSearch = prefs.getBoolean(KEY_TOOL_WEB_SEARCH, true),
                typeText = prefs.getBoolean(KEY_TOOL_TYPE_TEXT, true),
                clipboard = prefs.getBoolean(KEY_TOOL_CLIPBOARD, true),
                clickScreen = prefs.getBoolean(KEY_TOOL_CLICK_SCREEN, true),
                scrollScreen = prefs.getBoolean(KEY_TOOL_SCROLL_SCREEN, true),
                dragScreen = prefs.getBoolean(KEY_TOOL_DRAG_SCREEN, true),
                systemControl = prefs.getBoolean(KEY_TOOL_SYSTEM_CONTROL, true),
                deviceControl = prefs.getBoolean(KEY_TOOL_DEVICE_CONTROL, true)
            ),
            groundingProvider = groundingProvider,
            groundingBaseUrl = groundingBaseUrl,
            groundingModel = prefs.getString(KEY_GROUNDING_MODEL, "") ?: "",
            groundingApiKey = loadSecret(KEY_GROUNDING_API_KEY),
            groundingTimeoutMs = prefs.getString(KEY_GROUNDING_TIMEOUT_MS, "") ?: "",
            showTapIndicator = prefs.getBoolean(KEY_SHOW_TAP_INDICATOR, true),
            allowAiToSeeOverlay = prefs.getBoolean(KEY_ALLOW_AI_TO_SEE_OVERLAY, false)
        )
    }

    private fun saveCore(editor: SharedPreferences.Editor, config: CoreAgentConfig) {
        val groundingProvider = CoreAgentConfig.normalizeGroundingProvider(config.groundingProvider)
        val groundingBaseUrl =
            if (groundingProvider != CoreAgentConfig.GROUNDING_PROVIDER_OPENAI) {
                ""
            } else {
                config.groundingBaseUrl.trim()
            }
        editor.putString(KEY_GEMINI_API_KEY, secretCipher.encrypt(config.geminiApiKey.trim()))
        editor.putString(KEY_VOICE, config.voice.trim())
        editor.putString(KEY_THINKING_LEVEL, config.thinkingLevel.trim().lowercase())
        editor.putString(KEY_MEDIA_RESOLUTION, config.mediaResolution.trim().lowercase())
        editor.putString(KEY_TAVILY_API_KEY, secretCipher.encrypt(config.tavilyApiKey.trim()))
        editor.putInt(KEY_MAX_TOOL_CALLS_PER_TURN, config.maxToolCallsPerTurn)
        editor.putBoolean(KEY_TOOL_WEB_SEARCH, config.enabledTools.webSearch)
        editor.putBoolean(KEY_TOOL_TYPE_TEXT, config.enabledTools.typeText)
        editor.putBoolean(KEY_TOOL_CLIPBOARD, config.enabledTools.clipboard)
        editor.putBoolean(KEY_TOOL_CLICK_SCREEN, config.enabledTools.clickScreen)
        editor.putBoolean(KEY_TOOL_SCROLL_SCREEN, config.enabledTools.scrollScreen)
        editor.putBoolean(KEY_TOOL_DRAG_SCREEN, config.enabledTools.dragScreen)
        editor.putBoolean(KEY_TOOL_SYSTEM_CONTROL, config.enabledTools.systemControl)
        editor.putBoolean(KEY_TOOL_DEVICE_CONTROL, config.enabledTools.deviceControl)
        editor.putString(KEY_GROUNDING_PROVIDER, groundingProvider)
        editor.putString(KEY_GROUNDING_BASE_URL, groundingBaseUrl)
        editor.putString(KEY_GROUNDING_MODEL, config.groundingModel.trim())
        editor.putString(KEY_GROUNDING_API_KEY, secretCipher.encrypt(config.groundingApiKey.trim()))
        editor.putString(KEY_GROUNDING_TIMEOUT_MS, config.groundingTimeoutMs.trim())
        editor.putBoolean(KEY_SHOW_TAP_INDICATOR, config.showTapIndicator)
        editor.putBoolean(KEY_ALLOW_AI_TO_SEE_OVERLAY, config.allowAiToSeeOverlay)
    }

    companion object {
        const val PREFS_NAME = VariantIdentity.PREFS_NAME

        private const val KEY_GEMINI_API_KEY = "gemini_api_key"
        private const val KEY_VOICE = "voice"
        private const val KEY_THINKING_LEVEL = "thinking_level"
        private const val KEY_MEDIA_RESOLUTION = "media_resolution"
        private const val KEY_TAVILY_API_KEY = "tavily_api_key"
        private const val KEY_MAX_TOOL_CALLS_PER_TURN = "max_tool_calls_per_turn"
        private const val KEY_TOOL_WEB_SEARCH = "tool_web_search_enabled"
        private const val KEY_TOOL_TYPE_TEXT = "tool_type_text_enabled"
        private const val KEY_TOOL_CLIPBOARD = "tool_clipboard_enabled"
        private const val KEY_TOOL_CLICK_SCREEN = "tool_click_screen_enabled"
        private const val KEY_TOOL_SCROLL_SCREEN = "tool_scroll_screen_enabled"
        private const val KEY_TOOL_DRAG_SCREEN = "tool_drag_screen_enabled"
        private const val KEY_TOOL_SYSTEM_CONTROL = "tool_system_control_enabled"
        private const val KEY_TOOL_DEVICE_CONTROL = "tool_device_control_enabled"
        private const val KEY_GROUNDING_PROVIDER = "grounding_provider"
        private const val KEY_GROUNDING_BASE_URL = "grounding_base_url"
        private const val KEY_GROUNDING_MODEL = "grounding_model"
        private const val KEY_GROUNDING_API_KEY = "grounding_api_key"
        private const val KEY_GROUNDING_TIMEOUT_MS = "grounding_timeout_ms"
        private const val KEY_SHOW_TAP_INDICATOR = "show_tap_indicator"
        private const val KEY_ALLOW_AI_TO_SEE_OVERLAY = "allow_ai_to_see_overlay"
    }
}
