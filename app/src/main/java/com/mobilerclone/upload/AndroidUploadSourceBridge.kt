package com.mobilerclone.upload

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import com.mobilerclone.rclone.RcloneConfigHelper
import java.io.File

class AndroidUploadSourceBridge(
    private val context: Context,
    private val localStorageRoot: File?
) : UploadSourceBridge {

    override fun takePersistablePermission(uriString: String) {
        runCatching {
            context.contentResolver.takePersistableUriPermission(
                Uri.parse(uriString),
                Intent.FLAG_GRANT_READ_URI_PERMISSION
            )
        }
    }

    override fun discoverSafTree(treeUriString: String): UploadSourceBridge.DiscoveredTree {
        val treeUri = Uri.parse(treeUriString)
        val rootDocId = DocumentsContract.getTreeDocumentId(treeUri)
        val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
        val rootName = queryDisplayNameAndSize(rootUri).first
            ?.takeIf { it.isNotBlank() }
            ?: rootDocId.substringAfterLast('/').substringAfterLast(':').ifBlank { "UploadedFolder" }

        val dirs = mutableListOf<String>()
        val files = mutableListOf<UploadSourceBridge.DiscoveredFile>()

        fun walk(parentDocId: String, relPrefix: String) {
            val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
            val projection = arrayOf(
                DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                DocumentsContract.Document.COLUMN_MIME_TYPE,
                DocumentsContract.Document.COLUMN_SIZE
            )
            context.contentResolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
                val idCol = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
                val nameCol = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
                val mimeCol = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_MIME_TYPE)
                val sizeCol = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_SIZE)
                while (cursor.moveToNext()) {
                    val docId = cursor.getString(idCol) ?: continue
                    val name = cursor.getString(nameCol) ?: continue
                    val mime = cursor.getString(mimeCol).orEmpty()
                    val size = if (sizeCol >= 0 && !cursor.isNull(sizeCol)) cursor.getLong(sizeCol).coerceAtLeast(0L) else 0L
                    val rel = RcloneConfigHelper.joinPath(relPrefix, name)
                    val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, docId)
                    if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                        dirs += rel
                        walk(docId, rel)
                    } else {
                        files += UploadSourceBridge.DiscoveredFile(
                            displayName = name,
                            relativePath = rel,
                            sizeBytes = size,
                            contentUri = docUri.toString()
                        )
                    }
                }
            }
        }

        walk(rootDocId, "")
        dirs.sort()
        files.sortBy { it.relativePath }
        return UploadSourceBridge.DiscoveredTree(
            rootName = rootName,
            dirs = dirs,
            files = files
        )
    }

    override fun discoverSafFiles(uriStrings: List<String>): List<UploadSourceBridge.DiscoveredFile> {
        val usedNames = HashSet<String>()
        return uriStrings.mapIndexed { idx, rawUri ->
            val uri = Uri.parse(rawUri)
            val (queriedName, queriedSize) = queryDisplayNameAndSize(uri)
            val baseName = queriedName?.takeIf { it.isNotBlank() } ?: "upload_file_${idx + 1}"
            val uniqueName = deduplicateName(baseName, usedNames)
            usedNames += uniqueName
            UploadSourceBridge.DiscoveredFile(
                displayName = uniqueName,
                relativePath = uniqueName,
                sizeBytes = queriedSize.coerceAtLeast(0L),
                contentUri = rawUri
            )
        }
    }

    override fun copyUriToFile(uriString: String, destFile: File): Long {
        val uri = Uri.parse(uriString)
        destFile.parentFile?.mkdirs()
        val tmp = File(destFile.parentFile, "${destFile.name}.part")
        var copied = 0L
        try {
            val input = context.contentResolver.openInputStream(uri)
                ?: throw IllegalStateException("Unable to read selected file from system picker")
            input.use { src ->
                tmp.outputStream().use { out ->
                    copied = src.copyTo(out)
                }
            }
            if (destFile.exists()) {
                destFile.delete()
            }
            if (!tmp.renameTo(destFile)) {
                tmp.copyTo(destFile, overwrite = true)
                tmp.delete()
            }
            return copied
        } catch (t: Throwable) {
            tmp.delete()
            throw t
        }
    }

    override fun localStorageFile(relPath: String): File? {
        val root = localStorageRoot ?: return null
        val cleaned = relPath.trim().trimStart('/')
        val candidate = if (cleaned.isEmpty()) root else File(root, cleaned)
        val rootCanonical = runCatching { root.canonicalFile }.getOrNull() ?: return null
        val candCanonical = runCatching { candidate.canonicalFile }.getOrNull() ?: return null
        val rootPath = rootCanonical.path
        val candPath = candCanonical.path
        val inside = candPath == rootPath || candPath.startsWith("$rootPath${File.separator}")
        return if (inside && candCanonical.exists() && candCanonical.isFile) candCanonical else null
    }

    private fun queryDisplayNameAndSize(uri: Uri): Pair<String?, Long> {
        return runCatching {
            context.contentResolver.query(
                uri,
                arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE),
                null,
                null,
                null
            )?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val nameIdx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                    val sizeIdx = cursor.getColumnIndex(OpenableColumns.SIZE)
                    val name = if (nameIdx >= 0 && !cursor.isNull(nameIdx)) cursor.getString(nameIdx) else null
                    val size = if (sizeIdx >= 0 && !cursor.isNull(sizeIdx)) cursor.getLong(sizeIdx) else 0L
                    name to size
                } else {
                    null to 0L
                }
            } ?: (null to 0L)
        }.getOrDefault(null to 0L)
    }

    private fun deduplicateName(name: String, used: Set<String>): String {
        if (name !in used) return name
        val dot = name.lastIndexOf('.')
        val stem = if (dot > 0) name.substring(0, dot) else name
        val ext = if (dot > 0) name.substring(dot) else ""
        var counter = 2
        while (true) {
            val candidate = "${stem}_$counter$ext"
            if (candidate !in used) return candidate
            counter++
        }
    }
}
