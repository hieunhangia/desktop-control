package com.gehihi.android.ui

import com.google.android.material.textfield.MaterialAutoCompleteTextView

data class LabeledOption(val value: String, val label: String)

object LabeledOptions {
    fun labelFor(options: List<LabeledOption>, value: String): String {
        val target = value.trim()
        return options.firstOrNull { it.value.equals(target, ignoreCase = true) }?.label
            ?: options.first().label
    }

    fun valueForLabel(options: List<LabeledOption>, label: String, fallback: String): String {
        val trimmed = label.trim()
        if (trimmed.isEmpty()) return fallback
        options.firstOrNull { it.label == trimmed }?.let { return it.value }
        options.firstOrNull { it.value.equals(trimmed, ignoreCase = true) }?.let { return it.value }
        return fallback
    }
}

fun MaterialAutoCompleteTextView.bindLabeledOptions(options: List<LabeledOption>) {
    setSimpleItems(options.map { it.label }.toTypedArray())
}
