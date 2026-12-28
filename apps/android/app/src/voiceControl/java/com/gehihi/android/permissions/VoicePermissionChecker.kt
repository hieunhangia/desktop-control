package com.gehihi.android.permissions

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import androidx.core.content.ContextCompat

object VoicePermissionChecker {
    fun checkAll(context: Context): PermissionStatus {
        val micGranted = ContextCompat.checkSelfPermission(
            context,
            Manifest.permission.RECORD_AUDIO
        ) == PackageManager.PERMISSION_GRANTED
        return PermissionChecker.checkCore(context, microphoneGranted = micGranted)
    }
}
