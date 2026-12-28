package com.gehihi.android

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class StaticContractGuardsTest {

    private fun resolveAppDir(): File {
        val cwd = File(".").canonicalFile
        if (File(cwd, "src/main/java").isDirectory) {
            return cwd
        }
        val nested = File(cwd, "apps/android/app")
        if (File(nested, "src/main/java").isDirectory) {
            return nested
        }
        throw AssertionError("Unable to locate apps/android/app from working directory: $cwd")
    }

    private fun resolveRepoRoot(appDir: File): File {
        var dir: File? = appDir
        while (dir != null) {
            if (File(dir, "platforms/android-bridge-gewibu-voice-control-mobile/src/lib.rs").isFile &&
                File(dir, "platforms/android-bridge-gehihi-voice-control-mobile/src/lib.rs").isFile &&
                File(dir, "platforms/android-bridge-prompt-control-mobile/src/lib.rs").isFile
            ) {
                return dir
            }
            dir = dir.parentFile
        }
        throw AssertionError(
            "Unable to locate repo root containing all 3 android-bridge crate src/lib.rs files (appDir=$appDir)"
        )
    }

    @Test
    fun allMainKotlinRegexLiterals_areAndroidIcuCompatible() {
        val appDir = resolveAppDir()
        val sourceDirs = listOf(
            "src/main/java",
            "src/voiceControl/java",
            "src/gewibuVoiceControlMobile/java",
            "src/gehihiVoiceControlMobile/java",
            "src/promptControlMobile/java"
        )
            .map { File(appDir, it) }
            .filter { it.isDirectory }
        assertTrue("Expected Kotlin source dirs under $appDir", sourceDirs.isNotEmpty())

        val ktFiles = sourceDirs.flatMap { dir ->
            dir.walkTopDown()
                .filter { it.isFile && it.extension == "kt" }
                .toList()
        }.sortedBy { it.path }
        assertTrue("Expected Kotlin source files under $sourceDirs", ktFiles.isNotEmpty())

        val callStartRegex = Regex("""\b(?:Regex|Pattern\.compile)\s*\(""")
        val quantifierRegex = Regex("""^\{\d+(?:,\d*)?\}""")
        val errors = mutableListOf<String>()

        for (file in ktFiles) {
            val source = file.readText()
            val relPath = file.relativeTo(appDir).path

            for (match in callStartRegex.findAll(source)) {
                val extracted = extractFirstStringLiteral(source, match.range.last + 1) ?: continue
                val pattern = extracted.value
                val line = source.substring(0, match.range.first).count { it == '\n' } + 1

                val problem = findIcuSyntaxProblem(pattern, quantifierRegex)
                if (problem != null) {
                    errors.add("$relPath:$line: $problem in pattern: $pattern")
                }
            }
        }

        assertTrue(
            "Found Android ICU-incompatible regex literal(s):\n${errors.joinToString("\n")}",
            errors.isEmpty()
        )
    }

    @Test
    fun nativeBridgeExternalFunctions_matchRustJniExportsForBothVariants() {
        val appDir = resolveAppDir()
        val repoRoot = resolveRepoRoot(appDir)

        val nativeBridgeFile = File(appDir, "src/main/java/com/gehihi/android/bridge/NativeBridge.kt")
        assertTrue("Missing NativeBridge.kt: $nativeBridgeFile", nativeBridgeFile.isFile)

        val ktRegex = Regex("""\bexternal\s+fun\s+(native[A-Za-z0-9_]+)\s*\(""")
        val rsRegex = Regex("""\bfn\s+Java_com_gehihi_android_bridge_NativeBridge_(native[A-Za-z0-9_]+)\s*\(""")

        val kotlinFns = ktRegex.findAll(nativeBridgeFile.readText())
            .map { it.groupValues[1] }
            .toSortedSet()
        assertTrue("Expected at least one external JNI function in NativeBridge.kt", kotlinFns.isNotEmpty())

        for (crate in listOf(
            "android-bridge-gewibu-voice-control-mobile",
            "android-bridge-gehihi-voice-control-mobile",
            "android-bridge-prompt-control-mobile"
        )) {
            val libFile = File(repoRoot, "platforms/$crate/src/lib.rs")
            assertTrue("Missing $crate lib.rs: $libFile", libFile.isFile)
            val rustFns = rsRegex.findAll(libFile.readText())
                .map { it.groupValues[1] }
                .toSortedSet()
            assertEquals(
                "NativeBridge.kt <-> $crate/src/lib.rs mismatch. " +
                    "Missing in Rust: ${kotlinFns - rustFns}, orphan in Rust: ${rustFns - kotlinFns}",
                kotlinFns,
                rustFns
            )
        }
    }

    @Test
    fun avatarNativeBridgeExternalFunctions_matchGewibuRustJniExports() {
        val appDir = resolveAppDir()
        val repoRoot = resolveRepoRoot(appDir)

        val avatarBridgeFile = File(
            appDir,
            "src/gewibuVoiceControlMobile/java/com/gehihi/android/avatar/AvatarNativeBridge.kt"
        )
        assertTrue("Missing AvatarNativeBridge.kt: $avatarBridgeFile", avatarBridgeFile.isFile)

        val rendererFile = File(
            repoRoot,
            "platforms/android-bridge-gewibu-voice-control-mobile/src/avatar_renderer.rs"
        )
        assertTrue("Missing avatar_renderer.rs: $rendererFile", rendererFile.isFile)

        val ktRegex = Regex("""\bexternal\s+fun\s+(native[A-Za-z0-9_]+)\s*\(""")
        val rsRegex = Regex("""\bfn\s+Java_com_gehihi_android_avatar_AvatarNativeBridge_(native[A-Za-z0-9_]+)\s*\(""")

        val kotlinFns = ktRegex.findAll(avatarBridgeFile.readText())
            .map { it.groupValues[1] }
            .toSortedSet()
        assertTrue("Expected at least one external JNI function in AvatarNativeBridge.kt", kotlinFns.isNotEmpty())

        val rustFns = rsRegex.findAll(rendererFile.readText())
            .map { it.groupValues[1] }
            .toSortedSet()
        assertEquals(
            "AvatarNativeBridge.kt <-> avatar_renderer.rs mismatch. " +
                "Missing in Rust: ${kotlinFns - rustFns}, orphan in Rust: ${rustFns - kotlinFns}",
            kotlinFns,
            rustFns
        )

        for (crate in listOf(
            "android-bridge-gehihi-voice-control-mobile",
            "android-bridge-prompt-control-mobile"
        )) {
            val crateDir = File(repoRoot, "platforms/$crate")
            assertTrue("Missing $crate crate dir: $crateDir", crateDir.isDirectory)
            val hits = crateDir.walkTopDown()
                .filter { it.isFile && it.extension == "rs" }
                .filter { it.readText().contains("AvatarNativeBridge") }
                .map { it.relativeTo(repoRoot).path }
                .toList()
            assertTrue(
                "Expected zero AvatarNativeBridge JNI exports in $crate, found: $hits",
                hits.isEmpty()
            )
        }
    }

    @Test
    fun gewibuProguardRules_keepAvatarNativeBridge() {
        val appDir = resolveAppDir()
        val proguardFile = File(appDir, "src/gewibuVoiceControlMobile/proguard-rules-gewibu.pro")
        assertTrue("Missing proguard-rules-gewibu.pro: $proguardFile", proguardFile.isFile)
        val proguard = proguardFile.readText()
        assertTrue(
            "proguard-rules-gewibu.pro must keep com.gehihi.android.avatar.AvatarNativeBridge",
            proguard.contains("-keep class com.gehihi.android.avatar.AvatarNativeBridge")
        )
    }

    @Test
    fun proguardRulesAndManifest_areVariantNeutral() {
        val appDir = resolveAppDir()
        val proguard = File(appDir, "proguard-rules.pro").readText()
        assertTrue(proguard.contains("-keep class com.gehihi.android.bridge.NativeBridge"))
        assertTrue(proguard.contains("-keep class com.gehihi.android.uniffi.**"))
        assertTrue(
            "proguard-rules.pro must stay variant-neutral",
            !proguard.contains("gewibuvoicecontrolmobile") &&
                !proguard.contains("gehihivoicecontrolmobile") &&
                !proguard.contains("promptcontrolmobile")
        )

        val manifest = File(appDir, "src/main/AndroidManifest.xml").readText()
        assertTrue(manifest.contains("""android:theme="@style/Theme.Gehihi""""))
        assertTrue(
            "AndroidManifest.xml must stay variant-neutral and voice-free",
            !manifest.contains("GewibuVoiceControlMobile") &&
                !manifest.contains("GehihiVoiceControlMobile") &&
                !manifest.contains("PromptControlMobile") &&
                !manifest.contains("RECORD_AUDIO") &&
                !manifest.contains("FOREGROUND_SERVICE_MICROPHONE")
        )
    }

    private data class ExtractedLiteral(val value: String)

    private fun extractFirstStringLiteral(source: String, startIndex: Int): ExtractedLiteral? {
        var i = startIndex
        while (i < source.length && source[i].isWhitespace()) i++
        if (i >= source.length || source[i] != '"') return null

        if (source.startsWith("\"\"\"", i)) {
            val contentStart = i + 3
            val end = source.indexOf("\"\"\"", contentStart)
            if (end < 0) return null
            var realEnd = end
            while (realEnd + 3 < source.length && source[realEnd + 3] == '"') {
                realEnd++
            }
            return ExtractedLiteral(source.substring(contentStart, realEnd))
        }

        i++
        val out = StringBuilder()
        while (i < source.length) {
            val ch = source[i]
            if (ch == '"') {
                return ExtractedLiteral(out.toString())
            }
            if (ch == '\\' && i + 1 < source.length) {
                val next = source[i + 1]
                when (next) {
                    '\\' -> out.append('\\')
                    '"' -> out.append('"')
                    '\'' -> out.append('\'')
                    'n' -> out.append('\n')
                    'r' -> out.append('\r')
                    't' -> out.append('\t')
                    'b' -> out.append('\b')
                    '$' -> out.append('$')
                    'u' -> {
                        if (i + 5 < source.length) {
                            val hex = source.substring(i + 2, i + 6)
                            val code = hex.toIntOrNull(16)
                            if (code != null) {
                                out.append(code.toChar())
                                i += 6
                                continue
                            }
                        }
                        out.append(next)
                    }
                    else -> out.append(next)
                }
                i += 2
            } else {
                out.append(ch)
                i++
            }
        }
        return null
    }

    private fun findIcuSyntaxProblem(pattern: String, quantifierRegex: Regex): String? {
        var i = 0
        var inCharClass = false
        var charClassJustOpened = false

        while (i < pattern.length) {
            val ch = pattern[i]
            if (ch == '\\') {
                if (i + 1 >= pattern.length) {
                    return "trailing unescaped backslash at index $i"
                }
                i += 2
                charClassJustOpened = false
                continue
            }

            if (inCharClass) {
                if (ch == ']' && !charClassJustOpened) {
                    inCharClass = false
                }
                charClassJustOpened = false
                i++
                continue
            }

            when (ch) {
                '[' -> {
                    inCharClass = true
                    charClassJustOpened = true
                    i++
                    if (i < pattern.length && pattern[i] == '^') {
                        i++
                    }
                }
                ']' -> return "unescaped ']' outside character class at index $i"
                '{' -> {
                    val qMatch = quantifierRegex.find(pattern.substring(i))
                    if (qMatch != null) {
                        i += qMatch.value.length
                    } else {
                        return "unescaped '{' outside valid quantifier at index $i"
                    }
                }
                '}' -> return "unescaped '}' outside valid quantifier at index $i"
                else -> i++
            }
        }

        return if (inCharClass) {
            "unclosed '[' character class"
        } else {
            null
        }
    }
}
