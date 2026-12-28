package com.gehihi.android.avatar

import android.content.Context
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import java.io.File
import java.io.FileOutputStream
import java.util.Locale

object AvatarStorageManager {
    internal const val ANIMATIONS_DIR_NAME = "animations"
    internal const val ANIMATIONS_RENAMED_DIR_NAME = "animations_model"
    internal const val IDLE_VRMA_NAME = "idle.vrma"

    private const val MAX_PMX_TREE_DEPTH = 8
    private const val MAX_PMX_TREE_FILES = 500
    private const val BUFFER_SIZE = 8192

    fun avatarRootDir(context: Context): File =
        File(context.applicationContext.filesDir, "avatars")

    fun animationsDir(context: Context): File =
        File(avatarRootDir(context), ANIMATIONS_DIR_NAME)

    internal fun sanitizeEntryName(raw: String?, fallback: String): String {
        val cleaned = buildString {
            raw.orEmpty().forEach { ch ->
                if (ch != '/' && ch != '\\' && ch.code >= 0x20 && ch.code != 0x7F) {
                    append(ch)
                }
            }
        }.trim()
        if (cleaned.isEmpty() || cleaned == "." || cleaned == "..") {
            return fallback
        }
        return cleaned
    }

    internal fun ensureSafeChild(parent: File, childName: String): File {
        if (childName.isBlank() ||
            childName == "." ||
            childName == ".." ||
            childName.contains('/') ||
            childName.contains('\\')
        ) {
            throw IllegalArgumentException("Tên tệp hoặc thư mục không hợp lệ: $childName")
        }
        val parentCanonical = parent.canonicalFile.path
        val candidate = File(parent, childName)
        val candidateCanonical = candidate.canonicalFile.path
        if (!candidateCanonical.startsWith(parentCanonical + File.separator)) {
            throw IllegalArgumentException("Đường dẫn nằm ngoài thư mục cho phép: $childName")
        }
        return candidate
    }

    internal fun hasAllowedModelExtension(name: String): Boolean {
        val lower = name.trim().lowercase(Locale.ROOT)
        return lower.endsWith(".vrm") || lower.endsWith(".zip")
    }

    internal fun resolveTargetVrmaName(rawName: String?, importAsIdle: Boolean): String {
        if (importAsIdle) {
            return IDLE_VRMA_NAME
        }
        val sanitized = sanitizeEntryName(rawName, "action.vrma")
        return if (sanitized.lowercase(Locale.ROOT).endsWith(".vrma")) {
            sanitized
        } else {
            "$sanitized.vrma"
        }
    }

    internal fun topLevelNameForLabel(label: String): String =
        label.substringBefore('/').trim()

    fun importModelFile(context: Context, uri: Uri): Result<String> = runCatching {
        val displayName = queryDisplayName(context, uri)
            ?: throw IllegalArgumentException("Không đọc được tên tệp đã chọn.")
        val sanitized = sanitizeEntryName(displayName, "")
        if (sanitized.isEmpty() || !hasAllowedModelExtension(sanitized)) {
            throw IllegalArgumentException("Chỉ hỗ trợ tệp mô hình .vrm hoặc .zip.")
        }

        val rootDir = avatarRootDir(context)
        if (!rootDir.exists() && !rootDir.mkdirs()) {
            throw IllegalStateException("Không tạo được thư mục lưu trữ avatar.")
        }

        val target = ensureSafeChild(rootDir, sanitized)
        val tempFile = ensureSafeChild(rootDir, ".tmp_${System.nanoTime()}_$sanitized")
        try {
            copyUriToFile(context, uri, tempFile)
            replaceFile(tempFile, target)
        } catch (t: Throwable) {
            tempFile.delete()
            throw t
        }
        sanitized
    }

    fun importPmxFolder(context: Context, treeUri: Uri): Result<String> = runCatching {
        val resolver = context.contentResolver
        val rootDocId = DocumentsContract.getTreeDocumentId(treeUri)
        val rootDocUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
        val rawFolderName = queryDocumentDisplayName(resolver, rootDocUri) ?: "pmx_model"
        val sanitizedFolder = sanitizeEntryName(rawFolderName, "pmx_model")
        val targetFolderName = if (sanitizedFolder.equals(ANIMATIONS_DIR_NAME, ignoreCase = true)) {
            ANIMATIONS_RENAMED_DIR_NAME
        } else {
            sanitizedFolder
        }

        val rootDir = avatarRootDir(context)
        if (!rootDir.exists() && !rootDir.mkdirs()) {
            throw IllegalStateException("Không tạo được thư mục lưu trữ avatar.")
        }

        val stagingDir = ensureSafeChild(rootDir, ".tmp_pmx_${System.nanoTime()}")
        if (!stagingDir.mkdirs()) {
            throw IllegalStateException("Không tạo được thư mục tạm để nhập PMX.")
        }

        try {
            val counter = FileCounter()
            copyDocumentTreeRecursive(
                context = context,
                treeUri = treeUri,
                parentDocId = rootDocId,
                destDir = stagingDir,
                depth = 0,
                counter = counter
            )

            val hasRootPmx = stagingDir.listFiles()?.any {
                it.isFile && it.name.lowercase(Locale.ROOT).endsWith(".pmx")
            } == true
            if (!hasRootPmx) {
                throw IllegalArgumentException("Thư mục PMX phải chứa ít nhất một tệp .pmx ở cấp ngoài cùng.")
            }

            val targetDir = ensureSafeChild(rootDir, targetFolderName)
            replaceDirectory(stagingDir, targetDir)
            targetFolderName
        } catch (t: Throwable) {
            stagingDir.deleteRecursively()
            throw t
        }
    }

    fun importVrmaFile(context: Context, uri: Uri, asIdle: Boolean): Result<String> = runCatching {
        val displayName = queryDisplayName(context, uri)
            ?: throw IllegalArgumentException("Không đọc được tên tệp hoạt ảnh.")
        val sanitizedRaw = sanitizeEntryName(displayName, "")
        if (!sanitizedRaw.lowercase(Locale.ROOT).endsWith(".vrma")) {
            throw IllegalArgumentException("Chỉ hỗ trợ tệp hoạt ảnh .vrma.")
        }

        val targetName = resolveTargetVrmaName(sanitizedRaw, asIdle)
        val animDir = animationsDir(context)
        if (!animDir.exists() && !animDir.mkdirs()) {
            throw IllegalStateException("Không tạo được thư mục animations.")
        }

        val target = ensureSafeChild(animDir, targetName)
        val tempFile = ensureSafeChild(animDir, ".tmp_${System.nanoTime()}_$targetName")
        try {
            copyUriToFile(context, uri, tempFile)
            replaceFile(tempFile, target)
        } catch (t: Throwable) {
            tempFile.delete()
            throw t
        }
        targetName
    }

    fun deleteModelByLabel(context: Context, label: String): Result<Boolean> =
        deleteModelInRoot(avatarRootDir(context), label)

    internal fun deleteModelInRoot(rootDir: File, label: String): Result<Boolean> = runCatching {
        val top = topLevelNameForLabel(label)
        if (top.isEmpty()) {
            return@runCatching false
        }
        if (top.equals(ANIMATIONS_DIR_NAME, ignoreCase = true)) {
            throw IllegalArgumentException("Không được phép xóa thư mục animations.")
        }
        if (!rootDir.isDirectory) {
            return@runCatching false
        }

        val candidates = rootDir.listFiles()?.filter {
            !it.name.equals(ANIMATIONS_DIR_NAME, ignoreCase = true)
        }.orEmpty()
        val matched = candidates.firstOrNull { it.name == top }
            ?: candidates.firstOrNull {
                it.name.equals(top, ignoreCase = true) ||
                    (it.isFile &&
                        hasAllowedModelExtension(it.name) &&
                        it.nameWithoutExtension.equals(top, ignoreCase = true))
            }
            ?: return@runCatching false

        val target = ensureSafeChild(rootDir, matched.name)
        if (target.isDirectory) {
            target.deleteRecursively()
        } else {
            target.delete()
        }
    }

    fun listAnimationFiles(context: Context): List<String> {
        val dir = animationsDir(context)
        if (!dir.isDirectory) return emptyList()
        return dir.listFiles()
            ?.filter { it.isFile && it.name.lowercase(Locale.ROOT).endsWith(".vrma") }
            ?.map { it.name }
            ?.sorted()
            .orEmpty()
    }

    fun listLocalModelCandidates(rootDir: File): List<String> {
        if (!rootDir.isDirectory) return emptyList()
        val results = mutableListOf<String>()
        rootDir.listFiles()?.forEach { child ->
            if (child.isFile) {
                val lower = child.name.lowercase(Locale.ROOT)
                if (lower.endsWith(".vrm") || lower.endsWith(".zip")) {
                    results.add(child.nameWithoutExtension)
                }
            } else if (child.isDirectory && !child.name.equals(ANIMATIONS_DIR_NAME, ignoreCase = true)) {
                val hasPmx = child.listFiles()?.any {
                    it.isFile && it.name.lowercase(Locale.ROOT).endsWith(".pmx")
                } == true
                if (hasPmx) {
                    results.add(child.name)
                }
            }
        }
        return results.sorted()
    }

    private class FileCounter(var count: Int = 0)

    private fun copyDocumentTreeRecursive(
        context: Context,
        treeUri: Uri,
        parentDocId: String,
        destDir: File,
        depth: Int,
        counter: FileCounter
    ) {
        if (depth > MAX_PMX_TREE_DEPTH) {
            throw IllegalArgumentException("Cấu trúc thư mục PMX quá sâu (tối đa $MAX_PMX_TREE_DEPTH cấp).")
        }
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE
        )

        context.contentResolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
            val idIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
            val nameIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
            val mimeIdx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_MIME_TYPE)

            while (cursor.moveToNext()) {
                val childDocId = if (idIdx >= 0) cursor.getString(idIdx) else continue
                val rawName = if (nameIdx >= 0) cursor.getString(nameIdx) else continue
                val mimeType = if (mimeIdx >= 0) cursor.getString(mimeIdx) else ""
                val safeName = sanitizeEntryName(rawName, "")
                if (safeName.isEmpty()) continue

                val safeChild = ensureSafeChild(destDir, safeName)
                if (mimeType == DocumentsContract.Document.MIME_TYPE_DIR) {
                    if (!safeChild.exists() && !safeChild.mkdirs()) {
                        throw IllegalStateException("Không tạo được thư mục con: $safeName")
                    }
                    copyDocumentTreeRecursive(
                        context = context,
                        treeUri = treeUri,
                        parentDocId = childDocId,
                        destDir = safeChild,
                        depth = depth + 1,
                        counter = counter
                    )
                } else {
                    counter.count += 1
                    if (counter.count > MAX_PMX_TREE_FILES) {
                        throw IllegalArgumentException("Thư mục PMX vượt quá giới hạn $MAX_PMX_TREE_FILES tệp.")
                    }
                    val childUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, childDocId)
                    copyUriToFile(context, childUri, safeChild)
                }
            }
        } ?: throw IllegalStateException("Không đọc được nội dung thư mục đã chọn.")
    }

    private fun copyUriToFile(context: Context, uri: Uri, destination: File) {
        val input = context.contentResolver.openInputStream(uri)
            ?: throw IllegalStateException("Không mở được dữ liệu tệp đã chọn.")
        input.use { inStream ->
            FileOutputStream(destination).use { outStream ->
                val buffer = ByteArray(BUFFER_SIZE)
                while (true) {
                    val read = inStream.read(buffer)
                    if (read <= 0) break
                    outStream.write(buffer, 0, read)
                }
                outStream.flush()
            }
        }
    }

    private fun replaceFile(tempFile: File, targetFile: File) {
        if (targetFile.exists() && !targetFile.delete()) {
            throw IllegalStateException("Không thể ghi đè tệp hiện có: ${targetFile.name}")
        }
        if (!tempFile.renameTo(targetFile)) {
            tempFile.copyTo(targetFile, overwrite = true)
            tempFile.delete()
        }
    }

    private fun replaceDirectory(stagingDir: File, targetDir: File) {
        if (targetDir.exists() && !targetDir.deleteRecursively()) {
            throw IllegalStateException("Không thể thay thế thư mục hiện có: ${targetDir.name}")
        }
        if (!stagingDir.renameTo(targetDir)) {
            stagingDir.copyRecursively(targetDir, overwrite = true)
            stagingDir.deleteRecursively()
        }
    }

    private fun queryDisplayName(context: Context, uri: Uri): String? {
        return context.contentResolver.query(
            uri,
            arrayOf(OpenableColumns.DISPLAY_NAME),
            null,
            null,
            null
        )?.use { cursor ->
            if (cursor.moveToFirst()) {
                val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (idx >= 0) cursor.getString(idx) else null
            } else {
                null
            }
        } ?: uri.lastPathSegment?.substringAfterLast('/')
    }

    private fun queryDocumentDisplayName(
        resolver: android.content.ContentResolver,
        docUri: Uri
    ): String? = resolver.query(
        docUri,
        arrayOf(DocumentsContract.Document.COLUMN_DISPLAY_NAME),
        null,
        null,
        null
    )?.use { cursor ->
        if (cursor.moveToFirst()) {
            val idx = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
            if (idx >= 0) cursor.getString(idx) else null
        } else {
            null
        }
    }
}
