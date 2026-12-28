package com.gehihi.android.ui

import android.view.View
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.updatePadding

/**
 * Applies system bar, display cutout, and IME insets to an edge-to-edge screen
 * whose top bar container extends its background behind the status bar and whose
 * scrollable content keeps clear of navigation bars and the soft keyboard.
 */
internal fun applyScaffoldInsets(
    root: View,
    toolbarContainer: View,
    scrollView: View
) {
    val toolbarLeft = toolbarContainer.paddingLeft
    val toolbarTop = toolbarContainer.paddingTop
    val toolbarRight = toolbarContainer.paddingRight

    val scrollLeft = scrollView.paddingLeft
    val scrollRight = scrollView.paddingRight
    val scrollBottom = scrollView.paddingBottom

    ViewCompat.setOnApplyWindowInsetsListener(root) { _, windowInsets ->
        val barInsets = windowInsets.getInsets(
            WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
        )
        val imeInsets = windowInsets.getInsets(WindowInsetsCompat.Type.ime())
        val bottomInset = maxOf(barInsets.bottom, imeInsets.bottom)

        toolbarContainer.updatePadding(
            left = toolbarLeft + barInsets.left,
            top = toolbarTop + barInsets.top,
            right = toolbarRight + barInsets.right
        )
        scrollView.updatePadding(
            left = scrollLeft + barInsets.left,
            right = scrollRight + barInsets.right,
            bottom = scrollBottom + bottomInset
        )
        windowInsets
    }
    ViewCompat.requestApplyInsets(root)
}
