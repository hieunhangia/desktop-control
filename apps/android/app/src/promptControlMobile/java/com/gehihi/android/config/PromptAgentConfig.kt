package com.gehihi.android.config

import com.gehihi.android.uniffi.AndroidLlmConfig
import com.gehihi.android.uniffi.PromptTaskConfig

data class PromptAgentConfig(
    val workerProvider: String = DEFAULT_WORKER_PROVIDER,
    val workerBaseUrl: String = "",
    val workerModel: String = DEFAULT_WORKER_MODEL,
    val workerApiKey: String = "",
    val workerTimeoutMs: String = "",
    val enableReflection: Boolean = true,
    val reflectionProvider: String = "",
    val reflectionBaseUrl: String = "",
    val reflectionModel: String = "",
    val reflectionApiKey: String = "",
    val reflectionTimeoutMs: String = "",
    val groundingProvider: String = "",
    val groundingBaseUrl: String = "",
    val groundingModel: String = "",
    val groundingApiKey: String = "",
    val groundingTimeoutMs: String = "",
    val tavilyApiKey: String = "",
    val maxSteps: Int = DEFAULT_MAX_STEPS,
    val maxTrajectoryImages: Int = DEFAULT_MAX_TRAJECTORY_IMAGES,
    val maxToolCallsPerTurn: Int = DEFAULT_MAX_TOOL_CALLS_PER_TURN,
    val toolTimeoutMs: String = "",
    val enabledTools: EnabledToolsConfig = EnabledToolsConfig(webSearch = false),
    val showTapIndicator: Boolean = true,
    val allowAiToSeeOverlay: Boolean = false
) {
    fun normalized(): PromptAgentConfig {
        val normWorkerProvider = LlmProviderSpec.normalizeProvider(workerProvider)
        val normReflectionProvider = LlmProviderSpec.normalizeProvider(reflectionProvider)
        val normGroundingProvider = LlmProviderSpec.normalizeProvider(groundingProvider)

        return PromptAgentConfig(
            workerProvider = normWorkerProvider,
            workerBaseUrl = if (normWorkerProvider == LlmProviderSpec.PROVIDER_OPENAI) {
                workerBaseUrl.trim()
            } else {
                ""
            },
            workerModel = workerModel.trim(),
            workerApiKey = workerApiKey.trim(),
            workerTimeoutMs = workerTimeoutMs.trim(),
            enableReflection = enableReflection,
            reflectionProvider = normReflectionProvider,
            reflectionBaseUrl = if (normReflectionProvider == LlmProviderSpec.PROVIDER_OPENAI) {
                reflectionBaseUrl.trim()
            } else {
                ""
            },
            reflectionModel = if (normReflectionProvider.isNotEmpty()) reflectionModel.trim() else "",
            reflectionApiKey = if (normReflectionProvider.isNotEmpty()) reflectionApiKey.trim() else "",
            reflectionTimeoutMs = if (normReflectionProvider.isNotEmpty()) reflectionTimeoutMs.trim() else "",
            groundingProvider = normGroundingProvider,
            groundingBaseUrl = if (normGroundingProvider == LlmProviderSpec.PROVIDER_OPENAI) {
                groundingBaseUrl.trim()
            } else {
                ""
            },
            groundingModel = if (normGroundingProvider.isNotEmpty()) groundingModel.trim() else "",
            groundingApiKey = if (normGroundingProvider.isNotEmpty()) groundingApiKey.trim() else "",
            groundingTimeoutMs = if (normGroundingProvider.isNotEmpty()) groundingTimeoutMs.trim() else "",
            tavilyApiKey = tavilyApiKey.trim(),
            maxSteps = maxSteps,
            maxTrajectoryImages = maxTrajectoryImages,
            maxToolCallsPerTurn = maxToolCallsPerTurn,
            toolTimeoutMs = toolTimeoutMs.trim(),
            enabledTools = enabledTools,
            showTapIndicator = showTapIndicator,
            allowAiToSeeOverlay = allowAiToSeeOverlay
        )
    }

    fun isDifferentFromDefaults(preserveApiKeys: Boolean = true): Boolean {
        val baseline = if (preserveApiKeys) {
            defaults().copy(
                workerApiKey = workerApiKey,
                tavilyApiKey = tavilyApiKey
            )
        } else {
            defaults()
        }
        return normalized() != baseline.normalized()
    }

    fun hasAnyReflectionOverride(): Boolean {
        val normProvider = LlmProviderSpec.normalizeProvider(reflectionProvider)
        return normProvider.isNotEmpty() ||
            reflectionBaseUrl.isNotBlank() ||
            reflectionModel.isNotBlank() ||
            reflectionApiKey.isNotBlank() ||
            reflectionTimeoutMs.isNotBlank()
    }

    fun isReflectionOverrideConfigured(): Boolean {
        if (!hasAnyReflectionOverride()) return false
        val errors = mutableListOf<String>()
        LlmProviderSpec.validateLlmEndpoint(
            label = "Reflection LLM",
            provider = reflectionProvider,
            baseUrl = reflectionBaseUrl,
            model = reflectionModel,
            apiKey = reflectionApiKey,
            timeoutMs = reflectionTimeoutMs,
            errors = errors
        )
        return errors.isEmpty()
    }

    fun hasAnyGroundingConfig(): Boolean {
        val normProvider = LlmProviderSpec.normalizeProvider(groundingProvider)
        return normProvider.isNotEmpty() ||
            groundingBaseUrl.isNotBlank() ||
            groundingModel.isNotBlank() ||
            groundingApiKey.isNotBlank() ||
            groundingTimeoutMs.isNotBlank()
    }

    fun isGroundingConfigured(): Boolean {
        if (!hasAnyGroundingConfig()) return false
        val errors = mutableListOf<String>()
        LlmProviderSpec.validateLlmEndpoint(
            label = "LLM API tọa độ",
            provider = groundingProvider,
            baseUrl = groundingBaseUrl,
            model = groundingModel,
            apiKey = groundingApiKey,
            timeoutMs = groundingTimeoutMs,
            errors = errors
        )
        return errors.isEmpty()
    }

    fun validate(): List<String> = buildList {
        LlmProviderSpec.validateLlmEndpoint(
            label = "Worker LLM",
            provider = workerProvider,
            baseUrl = workerBaseUrl,
            model = workerModel,
            apiKey = workerApiKey,
            timeoutMs = workerTimeoutMs,
            errors = this
        )
        if (enableReflection && hasAnyReflectionOverride()) {
            LlmProviderSpec.validateLlmEndpoint(
                label = "Reflection LLM",
                provider = reflectionProvider,
                baseUrl = reflectionBaseUrl,
                model = reflectionModel,
                apiKey = reflectionApiKey,
                timeoutMs = reflectionTimeoutMs,
                errors = this
            )
        }
        if (hasAnyGroundingConfig()) {
            LlmProviderSpec.validateLlmEndpoint(
                label = "LLM API tọa độ",
                provider = groundingProvider,
                baseUrl = groundingBaseUrl,
                model = groundingModel,
                apiKey = groundingApiKey,
                timeoutMs = groundingTimeoutMs,
                errors = this
            )
        }
        if (enabledTools.webSearch && tavilyApiKey.isBlank()) {
            add("Cần nhập khóa API Tavily khi bật tìm kiếm web (hoặc tắt công cụ tìm kiếm web).")
        }
        if (maxSteps !in MIN_MAX_STEPS..MAX_MAX_STEPS) {
            add("Số bước tối đa phải nằm trong khoảng $MIN_MAX_STEPS..$MAX_MAX_STEPS.")
        }
        if (maxTrajectoryImages !in MIN_MAX_TRAJECTORY_IMAGES..MAX_MAX_TRAJECTORY_IMAGES) {
            add(
                "Số ảnh lịch sử tối đa phải nằm trong khoảng " +
                    "$MIN_MAX_TRAJECTORY_IMAGES..$MAX_MAX_TRAJECTORY_IMAGES."
            )
        }
        if (maxToolCallsPerTurn !in MIN_MAX_TOOL_CALLS_PER_TURN..MAX_MAX_TOOL_CALLS_PER_TURN) {
            add(
                "Giới hạn tool mỗi lượt phải nằm trong khoảng " +
                    "$MIN_MAX_TOOL_CALLS_PER_TURN..$MAX_MAX_TOOL_CALLS_PER_TURN."
            )
        }
        val trimmedToolTimeout = toolTimeoutMs.trim()
        if (trimmedToolTimeout.isNotEmpty()) {
            val ms = trimmedToolTimeout.toLongOrNull()
            if (ms == null || ms <= 0L) {
                add("Timeout công cụ (ms) phải là số nguyên dương.")
            }
        }
    }

    fun toBridgeConfig(): PromptTaskConfig {
        val workerCfg = buildLlmConfig(
            provider = workerProvider,
            baseUrl = workerBaseUrl,
            model = workerModel,
            apiKey = workerApiKey,
            timeoutMs = workerTimeoutMs
        )
        val reflectionCfg = if (enableReflection && hasAnyReflectionOverride()) {
            buildLlmConfig(
                provider = reflectionProvider,
                baseUrl = reflectionBaseUrl,
                model = reflectionModel,
                apiKey = reflectionApiKey,
                timeoutMs = reflectionTimeoutMs
            )
        } else {
            null
        }
        val groundingCfg = if (hasAnyGroundingConfig()) {
            buildLlmConfig(
                provider = groundingProvider,
                baseUrl = groundingBaseUrl,
                model = groundingModel,
                apiKey = groundingApiKey,
                timeoutMs = groundingTimeoutMs
            )
        } else {
            null
        }

        return PromptTaskConfig(
            worker = workerCfg,
            reflection = reflectionCfg,
            grounding = groundingCfg,
            tavilyApiKey = tavilyApiKey.trim().takeIf { it.isNotEmpty() },
            enabledTools = enabledTools.toBridgeConfig(),
            maxSteps = maxSteps.toUInt(),
            maxTrajectoryImages = maxTrajectoryImages.toUInt(),
            enableReflection = enableReflection,
            maxToolCallsPerTurn = maxToolCallsPerTurn.toUInt(),
            toolTimeoutMs = toolTimeoutMs.trim().toLongOrNull()?.takeIf { it > 0L }?.toULong()
        )
    }

    override fun toString(): String =
        "PromptAgentConfig(" +
            "workerProvider=$workerProvider, " +
            "workerBaseUrl=$workerBaseUrl, " +
            "workerModel=$workerModel, " +
            "workerApiKey=${LlmProviderSpec.redactSecret(workerApiKey)}, " +
            "workerTimeoutMs=$workerTimeoutMs, " +
            "enableReflection=$enableReflection, " +
            "reflectionProvider=$reflectionProvider, " +
            "reflectionBaseUrl=$reflectionBaseUrl, " +
            "reflectionModel=$reflectionModel, " +
            "reflectionApiKey=${LlmProviderSpec.redactSecret(reflectionApiKey)}, " +
            "reflectionTimeoutMs=$reflectionTimeoutMs, " +
            "groundingProvider=$groundingProvider, " +
            "groundingBaseUrl=$groundingBaseUrl, " +
            "groundingModel=$groundingModel, " +
            "groundingApiKey=${LlmProviderSpec.redactSecret(groundingApiKey)}, " +
            "groundingTimeoutMs=$groundingTimeoutMs, " +
            "tavilyApiKey=${LlmProviderSpec.redactSecret(tavilyApiKey)}, " +
            "maxSteps=$maxSteps, " +
            "maxTrajectoryImages=$maxTrajectoryImages, " +
            "maxToolCallsPerTurn=$maxToolCallsPerTurn, " +
            "toolTimeoutMs=$toolTimeoutMs, " +
            "enabledTools=$enabledTools, " +
            "showTapIndicator=$showTapIndicator, " +
            "allowAiToSeeOverlay=$allowAiToSeeOverlay" +
            ")"

    private fun buildLlmConfig(
        provider: String,
        baseUrl: String,
        model: String,
        apiKey: String,
        timeoutMs: String
    ): AndroidLlmConfig {
        val normProvider = LlmProviderSpec.normalizeProvider(provider)
        return AndroidLlmConfig(
            provider = normProvider,
            baseUrl = if (LlmProviderSpec.usesHardcodedBaseUrl(normProvider)) {
                null
            } else {
                baseUrl.trim().takeIf { it.isNotEmpty() }
            },
            model = model.trim(),
            apiKey = apiKey.trim().takeIf { it.isNotEmpty() },
            timeoutMs = timeoutMs.trim().toLongOrNull()?.takeIf { it > 0L }?.toULong()
        )
    }

    companion object {
        const val DEFAULT_WORKER_PROVIDER = LlmProviderSpec.PROVIDER_GOOGLE
        const val DEFAULT_WORKER_MODEL = "gemini-2.5-flash"

        const val DEFAULT_MAX_STEPS = 20
        const val MIN_MAX_STEPS = 1
        const val MAX_MAX_STEPS = 200

        const val DEFAULT_MAX_TRAJECTORY_IMAGES = 8
        const val MIN_MAX_TRAJECTORY_IMAGES = 1
        const val MAX_MAX_TRAJECTORY_IMAGES = 32

        const val DEFAULT_MAX_TOOL_CALLS_PER_TURN = 50
        const val MIN_MAX_TOOL_CALLS_PER_TURN = 1
        const val MAX_MAX_TOOL_CALLS_PER_TURN = 500

        fun defaults(): PromptAgentConfig = PromptAgentConfig()
    }
}
