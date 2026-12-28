package com.gehihi.android.config

import java.net.URI

object LlmProviderSpec {
    const val PROVIDER_OFF = "off"
    const val PROVIDER_OPENAI = "openai-compatible"
    const val PROVIDER_GOOGLE = "google-ai-studio"
    const val PROVIDER_GEMINI_PLATFORM_EXPRESS = "gemini-platform-express"

    val PROVIDERS: List<String> = listOf(
        PROVIDER_OPENAI,
        PROVIDER_GOOGLE,
        PROVIDER_GEMINI_PLATFORM_EXPRESS
    )

    val PROVIDER_OPTIONS: List<String> = listOf(PROVIDER_OFF) + PROVIDERS

    fun normalizeProvider(raw: String): String {
        val normalized = raw.trim().lowercase()
        return if (normalized == PROVIDER_OFF) "" else normalized
    }

    fun usesHardcodedBaseUrl(provider: String): Boolean =
        provider == PROVIDER_GOOGLE || provider == PROVIDER_GEMINI_PLATFORM_EXPRESS

    fun isValidHttpUrl(raw: String): Boolean {
        if (raw.isEmpty()) return false
        return try {
            val uri = URI(raw)
            val scheme = uri.scheme?.lowercase()
            (scheme == "http" || scheme == "https") && !uri.host.isNullOrBlank()
        } catch (_: Exception) {
            false
        }
    }

    fun redactSecret(value: String): String =
        if (value.isNotBlank()) "[REDACTED]" else ""

    fun validateLlmEndpoint(
        label: String,
        provider: String,
        baseUrl: String,
        model: String,
        apiKey: String,
        timeoutMs: String,
        errors: MutableList<String>
    ) {
        val normalizedProvider = normalizeProvider(provider)
        if (normalizedProvider !in PROVIDERS) {
            errors.add("Nhà cung cấp $label không hợp lệ (chọn: ${PROVIDERS.joinToString(", ")}).")
        }
        val trimmedModel = model.trim()
        if (trimmedModel.isEmpty()) {
            errors.add("Model $label không được để trống.")
        }
        val trimmedBaseUrl = baseUrl.trim()
        when (normalizedProvider) {
            PROVIDER_OPENAI -> {
                if (!isValidHttpUrl(trimmedBaseUrl)) {
                    errors.add("OpenAI-compatible Base URL phải bắt đầu bằng http:// hoặc https:// và hợp lệ.")
                }
            }
            PROVIDER_GOOGLE -> {
                if (trimmedModel.isNotEmpty()) {
                    val normalizedModel = trimmedModel.removePrefix("models/")
                    if (normalizedModel.isEmpty() ||
                        normalizedModel.any { it.isWhitespace() || it == '?' || it == '#' || it == '/' }
                    ) {
                        errors.add("Model Google AI Studio không hợp lệ (không được chứa khoảng trắng, ?, #, /).")
                    }
                }
                if (apiKey.trim().isEmpty()) {
                    errors.add("Google AI Studio API Key không được để trống.")
                }
                if (trimmedBaseUrl.isNotEmpty()) {
                    errors.add("Google AI Studio dùng địa chỉ máy chủ mặc định, không hỗ trợ nhập địa chỉ tùy chỉnh.")
                }
            }
            PROVIDER_GEMINI_PLATFORM_EXPRESS -> {
                if (trimmedModel.isNotEmpty()) {
                    val normalizedModel = if (trimmedModel.startsWith("publishers/google/models/")) {
                        trimmedModel.removePrefix("publishers/google/models/")
                    } else {
                        trimmedModel.removePrefix("models/")
                    }
                    if (normalizedModel.isEmpty() ||
                        normalizedModel.any { it.isWhitespace() || it == '?' || it == '#' || it == '/' }
                    ) {
                        errors.add("Model Gemini Platform (Express Mode) không hợp lệ (không được chứa khoảng trắng, ?, #, /).")
                    }
                }
                if (apiKey.trim().isEmpty()) {
                    errors.add("Khóa Gemini Platform (Express Mode) không được để trống.")
                }
                if (trimmedBaseUrl.isNotEmpty()) {
                    errors.add("Gemini Platform (Express Mode) dùng địa chỉ máy chủ mặc định, không hỗ trợ nhập địa chỉ tùy chỉnh.")
                }
            }
        }
        val trimmedTimeout = timeoutMs.trim()
        if (trimmedTimeout.isNotEmpty()) {
            val ms = trimmedTimeout.toLongOrNull()
            if (ms == null || ms <= 0L) {
                errors.add("Timeout $label (ms) phải là số nguyên dương.")
            }
        }
    }
}
