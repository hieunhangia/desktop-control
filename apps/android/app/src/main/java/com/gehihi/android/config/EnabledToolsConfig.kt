package com.gehihi.android.config

import com.gehihi.android.uniffi.AndroidToolsEnableConfig

data class EnabledToolsConfig(
    val webSearch: Boolean = true,
    val typeText: Boolean = true,
    val clipboard: Boolean = true,
    val wait: Boolean = true,
    val clickScreen: Boolean = true,
    val scrollScreen: Boolean = true,
    val dragScreen: Boolean = true,
    val systemControl: Boolean = true,
    val deviceControl: Boolean = true
) {
    fun toBridgeConfig(): AndroidToolsEnableConfig = AndroidToolsEnableConfig(
        webSearch = webSearch,
        typeText = typeText,
        clipboard = clipboard,
        wait = wait,
        clickScreen = clickScreen,
        scrollScreen = scrollScreen,
        dragScreen = dragScreen,
        systemControl = systemControl,
        deviceControl = deviceControl
    )
}
