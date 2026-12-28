package com.gehihi.android.overlay

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.Color
import android.view.View
import android.widget.ImageButton
import androidx.core.graphics.toColorInt
import com.gehihi.android.R
import com.gehihi.android.service.AgentSessionUiState
import com.gehihi.android.service.SessionPhase

class FloatingPillOverlay(
    context: Context,
    private val onMicToggle: () -> Unit,
    private val onCancelTools: () -> Unit,
    onStop: () -> Unit
) : BaseFloatingPillOverlay<AgentSessionUiState>(
    context = context,
    initialState = AgentSessionUiState(),
    onStop = onStop
), AgentOverlay {

    override val layoutResId: Int = R.layout.view_floating_pill

    private var micButton: ImageButton? = null
    private var cancelButton: ImageButton? = null

    override fun onBindExtraViews(view: View) {
        val btnMic = view.findViewById<ImageButton>(R.id.btnPillMic)
        val btnCancel = view.findViewById<ImageButton>(R.id.btnPillCancel)
        btnMic.setOnClickListener { onMicToggle() }
        btnCancel.setOnClickListener { onCancelTools() }
        btnCancel.imageTintList = ColorStateList.valueOf("#FFB74D".toColorInt())
        micButton = btnMic
        cancelButton = btnCancel
    }

    override fun onBindState(state: AgentSessionUiState) {
        setStatusText(state.statusText)
        micButton?.setImageResource(
            if (state.micMuted) R.drawable.ic_pill_mic_off else R.drawable.ic_pill_mic
        )
        micButton?.imageTintList = ColorStateList.valueOf(
            if (state.micMuted) "#FF8A80".toColorInt() else Color.WHITE
        )
        micButton?.contentDescription = appContext.getString(
            if (state.micMuted) R.string.btn_unmute_mic else R.string.btn_mute_mic
        )
        cancelButton?.visibility =
            if (state.activityState == "tool_running") View.VISIBLE else View.GONE

        val dotColor = when {
            state.phase == SessionPhase.ERROR -> "#FF5252".toColorInt()
            state.phase == SessionPhase.STARTING -> "#FFC107".toColorInt()
            state.phase == SessionPhase.RUNNING && state.activityState == "reconnecting" ->
                "#FFC107".toColorInt()
            state.phase == SessionPhase.RUNNING && state.activityState == "tool_running" ->
                "#FF9800".toColorInt()
            state.phase == SessionPhase.RUNNING && state.activityState == "thinking" ->
                "#448AFF".toColorInt()
            state.phase == SessionPhase.RUNNING && state.playing ->
                "#18FFFF".toColorInt()
            state.phase == SessionPhase.RUNNING && state.micMuted ->
                "#9E9E9E".toColorInt()
            state.phase == SessionPhase.RUNNING ->
                "#4CAF50".toColorInt()
            else -> "#9E9E9E".toColorInt()
        }
        setStatusDotColor(dotColor)
    }

    override fun onCleanupExtraRefs() {
        micButton = null
        cancelButton = null
    }
}
