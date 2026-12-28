package com.gehihi.android.permissions

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PermissionCheckerTest {
    private val pkg = "com.gehihi.android"
    private val cls = "com.gehihi.android.accessibility.AgentAccessibilityService"

    @Test
    fun isAccessibilityServiceEnabled_handlesNullAndBlank() {
        assertFalse(PermissionChecker.isAccessibilityServiceEnabled(null, pkg, cls))
        assertFalse(PermissionChecker.isAccessibilityServiceEnabled("", pkg, cls))
        assertFalse(PermissionChecker.isAccessibilityServiceEnabled("   ", pkg, cls))
    }

    @Test
    fun isAccessibilityServiceEnabled_matchesFullAndShortNames() {
        val full = "$pkg/$cls"
        val shorthand = "$pkg/.accessibility.AgentAccessibilityService"

        assertTrue(PermissionChecker.isAccessibilityServiceEnabled(full, pkg, cls))
        assertTrue(PermissionChecker.isAccessibilityServiceEnabled(shorthand, pkg, cls))
        assertTrue(
            PermissionChecker.isAccessibilityServiceEnabled(
                "com.other.app/.Svc:$full:com.another/com.another.Service",
                pkg,
                cls
            )
        )
        assertTrue(
            PermissionChecker.isAccessibilityServiceEnabled(
                "com.other.app/.Svc:$shorthand",
                pkg,
                cls
            )
        )
    }

    @Test
    fun isAccessibilityServiceEnabled_rejectsPartialPrefixCollision() {
        val fakeFull = "com.gehihi.android.fake/$cls"
        val fakeShort = "com.gehihi.android.fake/.accessibility.AgentAccessibilityService"

        assertFalse(PermissionChecker.isAccessibilityServiceEnabled(fakeFull, pkg, cls))
        assertFalse(PermissionChecker.isAccessibilityServiceEnabled(fakeShort, pkg, cls))
        assertFalse(
            PermissionChecker.isAccessibilityServiceEnabled(
                "$pkg/${cls}Extra",
                pkg,
                cls
            )
        )
    }

    @Test
    fun permissionStatus_allGrantedRequiresEveryFlag() {
        assertTrue(
            PermissionStatus(
                microphone = true,
                notifications = true,
                overlay = true,
                writeSettings = true,
                accessibility = true
            ).allGranted
        )
        assertFalse(
            PermissionStatus(
                microphone = true,
                notifications = false,
                overlay = true,
                writeSettings = true,
                accessibility = true
            ).allGranted
        )
    }

    @Test
    fun permissionStatus_allGrantedWithoutMicIgnoresMicrophone() {
        assertTrue(
            PermissionStatus(
                microphone = false,
                notifications = true,
                overlay = true,
                writeSettings = true,
                accessibility = true
            ).allGrantedWithoutMic
        )
        assertFalse(
            PermissionStatus(
                microphone = true,
                notifications = true,
                overlay = false,
                writeSettings = true,
                accessibility = true
            ).allGrantedWithoutMic
        )
    }
}
