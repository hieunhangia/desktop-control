package com.gehihi.android.avatar

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AvatarScalePresetTest {

    @Test
    fun next_cyclesThroughAllPresetsInOrder() {
        assertEquals(AvatarScalePreset.ONE_POINT_THREE_X, AvatarScalePreset.ONE_X.next())
        assertEquals(AvatarScalePreset.ONE_POINT_SIX_X, AvatarScalePreset.ONE_POINT_THREE_X.next())
        assertEquals(AvatarScalePreset.TWO_X, AvatarScalePreset.ONE_POINT_SIX_X.next())
        assertEquals(AvatarScalePreset.HALF, AvatarScalePreset.TWO_X.next())
        assertEquals(AvatarScalePreset.ONE_X, AvatarScalePreset.HALF.next())
    }

    @Test
    fun isCompact_isTrueOnlyForHalf() {
        assertFalse(AvatarScalePreset.ONE_X.isCompact)
        assertFalse(AvatarScalePreset.ONE_POINT_THREE_X.isCompact)
        assertFalse(AvatarScalePreset.ONE_POINT_SIX_X.isCompact)
        assertFalse(AvatarScalePreset.TWO_X.isCompact)
        assertTrue(AvatarScalePreset.HALF.isCompact)
    }

    @Test
    fun fromKey_handlesTrimCaseAndInvalidFallback() {
        assertEquals(AvatarScalePreset.ONE_X, AvatarScalePreset.fromKey("1x"))
        assertEquals(AvatarScalePreset.ONE_POINT_THREE_X, AvatarScalePreset.fromKey("  1.3X "))
        assertEquals(AvatarScalePreset.ONE_POINT_SIX_X, AvatarScalePreset.fromKey("1.6x"))
        assertEquals(AvatarScalePreset.TWO_X, AvatarScalePreset.fromKey("2X"))
        assertEquals(AvatarScalePreset.HALF, AvatarScalePreset.fromKey(" 0.5x "))
        assertEquals(AvatarScalePreset.ONE_X, AvatarScalePreset.fromKey(null))
        assertEquals(AvatarScalePreset.ONE_X, AvatarScalePreset.fromKey(""))
        assertEquals(AvatarScalePreset.ONE_X, AvatarScalePreset.fromKey("3x"))
    }

    @Test
    fun isValidKey_andAllKeys_matchDefinedEntries() {
        assertEquals(listOf("1x", "1.3x", "1.6x", "2x", "0.5x"), AvatarScalePreset.ALL_KEYS)
        assertEquals("1x", AvatarScalePreset.DEFAULT_KEY)
        assertTrue(AvatarScalePreset.isValidKey("1x"))
        assertTrue(AvatarScalePreset.isValidKey(" 1.6X "))
        assertTrue(AvatarScalePreset.isValidKey("0.5x"))
        assertFalse(AvatarScalePreset.isValidKey(null))
        assertFalse(AvatarScalePreset.isValidKey(""))
        assertFalse(AvatarScalePreset.isValidKey("invalid"))
    }
}
