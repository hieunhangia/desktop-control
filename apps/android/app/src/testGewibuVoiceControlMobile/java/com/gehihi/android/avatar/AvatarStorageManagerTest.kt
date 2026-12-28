package com.gehihi.android.avatar

import java.io.File
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AvatarStorageManagerTest {

    @Test
    fun sanitizeEntryName_stripsSeparatorsAndControlCharsAndRejectsDots() {
        assertEquals("fallback", AvatarStorageManager.sanitizeEntryName(null, "fallback"))
        assertEquals("fallback", AvatarStorageManager.sanitizeEntryName("   ", "fallback"))
        assertEquals("fallback", AvatarStorageManager.sanitizeEntryName(".", "fallback"))
        assertEquals("fallback", AvatarStorageManager.sanitizeEntryName("..", "fallback"))
        assertEquals("....evil.vrm", AvatarStorageManager.sanitizeEntryName("../../evil.vrm", "fallback"))
        assertEquals("model_1.vrm", AvatarStorageManager.sanitizeEntryName(" model\u0000_1.vrm \n", "fallback"))
        assertEquals("ab", AvatarStorageManager.sanitizeEntryName("a\\b", "fallback"))
    }

    @Test
    fun ensureSafeChild_allowsNormalChildAndBlocksTraversal() {
        val tempRoot = Files.createTempDirectory("avatar-safe-test").toFile()
        try {
            val child = AvatarStorageManager.ensureSafeChild(tempRoot, "miku.vrm")
            assertEquals(File(tempRoot, "miku.vrm").canonicalPath, child.canonicalPath)

            val traversalInputs = listOf("..", ".", "../escape.vrm", "sub/file.vrm", "sub\\file.vrm", "")
            for (bad in traversalInputs) {
                var threw = false
                try {
                    AvatarStorageManager.ensureSafeChild(tempRoot, bad)
                } catch (_: IllegalArgumentException) {
                    threw = true
                }
                assertTrue("Expected IllegalArgumentException for '$bad'", threw)
            }
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun hasAllowedModelExtension_isCaseInsensitive() {
        assertTrue(AvatarStorageManager.hasAllowedModelExtension("a.vrm"))
        assertTrue(AvatarStorageManager.hasAllowedModelExtension("A.VRM"))
        assertTrue(AvatarStorageManager.hasAllowedModelExtension("pack.zip"))
        assertTrue(AvatarStorageManager.hasAllowedModelExtension("PACK.ZIP "))
        assertFalse(AvatarStorageManager.hasAllowedModelExtension("a.pmx"))
        assertFalse(AvatarStorageManager.hasAllowedModelExtension("a.vrma"))
        assertFalse(AvatarStorageManager.hasAllowedModelExtension("model"))
    }

    @Test
    fun resolveTargetVrmaName_handlesIdleAndAction() {
        assertEquals("idle.vrma", AvatarStorageManager.resolveTargetVrmaName("wave.vrma", importAsIdle = true))
        assertEquals("wave.vrma", AvatarStorageManager.resolveTargetVrmaName("wave.vrma", importAsIdle = false))
        assertEquals("wave.vrma", AvatarStorageManager.resolveTargetVrmaName("wave", importAsIdle = false))
        assertEquals("action.vrma", AvatarStorageManager.resolveTargetVrmaName("..", importAsIdle = false))
    }

    @Test
    fun deleteModelInRoot_deletesModelsAndProtectsAnimationsDir() {
        val tempRoot = Files.createTempDirectory("avatar-delete-test").toFile()
        try {
            val vrm = File(tempRoot, "miku.vrm").apply { writeText("vrm") }
            val upperVrm = File(tempRoot, "Miku.VRM").apply { writeText("vrm-upper") }
            val zip = File(tempRoot, "rin.zip").apply { writeText("zip") }
            val upperZip = File(tempRoot, "Pack.ZIP").apply { writeText("zip-upper") }
            val pmxDir = File(tempRoot, "luka").apply {
                mkdirs()
                File(this, "model.pmx").writeText("pmx")
            }
            val animDir = File(tempRoot, "animations").apply {
                mkdirs()
                File(this, "idle.vrma").writeText("idle")
            }

            assertTrue(AvatarStorageManager.deleteModelInRoot(tempRoot, "miku.vrm").getOrThrow())
            assertFalse(vrm.exists())

            assertTrue(AvatarStorageManager.deleteModelInRoot(tempRoot, "Miku").getOrThrow())
            assertFalse(upperVrm.exists())

            assertTrue(AvatarStorageManager.deleteModelInRoot(tempRoot, "rin").getOrThrow())
            assertFalse(zip.exists())

            assertTrue(AvatarStorageManager.deleteModelInRoot(tempRoot, "Pack/variant").getOrThrow())
            assertFalse(upperZip.exists())

            assertTrue(AvatarStorageManager.deleteModelInRoot(tempRoot, "luka/model.pmx").getOrThrow())
            assertFalse(pmxDir.exists())

            assertFalse(AvatarStorageManager.deleteModelInRoot(tempRoot, "missing").getOrThrow())

            val animResult = AvatarStorageManager.deleteModelInRoot(tempRoot, "animations")
            assertTrue(animResult.isFailure)
            assertTrue(animDir.exists())
            assertTrue(File(animDir, "idle.vrma").exists())
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun listLocalModelCandidates_listsVrmZipAndPmxDirsExcludingAnimations() {
        val tempRoot = Files.createTempDirectory("avatar-list-test").toFile()
        try {
            File(tempRoot, "alpha.vrm").writeText("vrm")
            File(tempRoot, "beta.ZIP").writeText("zip")
            File(tempRoot, "notes.txt").writeText("ignore")
            File(tempRoot, "gamma").apply {
                mkdirs()
                File(this, "char.PMX").writeText("pmx")
            }
            File(tempRoot, "empty_dir").mkdirs()
            File(tempRoot, "animations").apply {
                mkdirs()
                File(this, "idle.vrma").writeText("idle")
                File(this, "fake.pmx").writeText("ignored")
            }

            assertEquals(
                listOf("alpha", "beta", "gamma"),
                AvatarStorageManager.listLocalModelCandidates(tempRoot)
            )
        } finally {
            tempRoot.deleteRecursively()
        }
    }
}
