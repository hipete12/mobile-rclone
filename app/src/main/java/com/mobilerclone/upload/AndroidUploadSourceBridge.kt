package com.mobilerclone.upload

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.SystemClock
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
                DocumentsContract.Document.COLUMN_SIZE,
                DocumentsContract.Document.COLUMN_LAST_MODIFIED
            )
            context.contentResolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
                val idCol = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
                val nameCol = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
                val mimeCol = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_MIME_TYPE)
                val sizeCol = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_SIZE)
                val dateCol = cursor.getColumnIndex(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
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
                            contentUri = docUri.toString(),
                            lastModifiedMillis = if (dateCol >= 0) cursor.getLong(dateCol).coerceAtLeast(0L) else 0L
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
                contentUri = rawUri,
                lastModifiedMillis = queryLastModified(uri)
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

    override fun takePersistableWritePermission(uriString: String) {
        runCatching {
            context.contentResolver.takePersistableUriPermission(
                Uri.parse(uriString),
                Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_GRANT_WRITE_URI_PERMISSION
            )
        }
    }

    private val treeLock = Any()

    /** The files of the folders that are downloaded to, by name. Listing one again for every file takes ages. */
    private val treeFolders = HashMap<Uri, TreeFolder>()

    private class TreeFolder(val documentIds: MutableMap<String, String>, val listedAt: Long)

    override fun copyFileToSafTree(localFile: File, treeUriString: String, relativePath: String): Long {
        val treeUri = Uri.parse(treeUriString)
        val rootDocId = DocumentsContract.getTreeDocumentId(treeUri)
        val cleanRel = relativePath.trimStart('/')
        val parts = cleanRel.split('/').filter { it.isNotBlank() }
        if (parts.isEmpty()) {
            throw IllegalArgumentException("Empty destination relative path")
        }

        val fileName = parts.last()
        // One at a time, or two files that need the same new folder would both create it.
        val createdUri = synchronized(treeLock) {
            val create = {
                val folder = parts.dropLast(1).fold(rootDocId) { parent, name -> findOrCreateSafDir(treeUri, parent, name) }
                createInTree(treeUri, folder, guessMimeForName(fileName), fileName, replace = true)
            }
            val known = treeFolders.isNotEmpty()
            val created = runCatching(create)
            if (created.getOrNull() == null && known) {
                // A folder may have been removed since it was listed.
                treeFolders.clear()
                create()
            } else {
                created.getOrThrow()
            }
        } ?: throw IllegalStateException("Unable to create $fileName in selected folder")

        var copied = 0L
        val out = context.contentResolver.openOutputStream(createdUri, "wt")
            ?: context.contentResolver.openOutputStream(createdUri)
            ?: throw IllegalStateException("Unable to write $fileName in selected folder")
        out.use { dst ->
            localFile.inputStream().use { src ->
                copied = src.copyTo(dst)
            }
        }
        return copied
    }

    override fun readFromSafTree(treeUriString: String, relativePath: String): ByteArray? {
        val treeUri = Uri.parse(treeUriString)
        val id = synchronized(treeLock) {
            relativePath.split('/').filter { it.isNotBlank() }
                .fold<String, String?>(DocumentsContract.getTreeDocumentId(treeUri)) { folder, name ->
                    folder?.let { treeFolder(treeUri, it).documentIds[name] }
                }
        } ?: return null
        val uri = DocumentsContract.buildDocumentUriUsingTree(treeUri, id)
        val input = context.contentResolver.openInputStream(uri) ?: throw IllegalStateException("Unable to read $relativePath")
        return input.use { it.readBytes() }
    }

    private fun findOrCreateSafDir(treeUri: Uri, parentDocId: String, dirName: String): String {
        treeFolder(treeUri, parentDocId).documentIds[dirName]?.let { return it }
        val created = createInTree(treeUri, parentDocId, DocumentsContract.Document.MIME_TYPE_DIR, dirName)
            ?: throw IllegalStateException("Unable to create folder $dirName")
        return DocumentsContract.getDocumentId(created)
    }

    private fun createInTree(treeUri: Uri, parentDocId: String, type: String, name: String, replace: Boolean = false): Uri? {
        val names = treeFolder(treeUri, parentDocId).documentIds
        val resolver = context.contentResolver
        if (replace) {
            names.remove(name)?.let { existing ->
                runCatching {
                    DocumentsContract.deleteDocument(resolver, DocumentsContract.buildDocumentUriUsingTree(treeUri, existing))
                }
            }
        }
        val parentUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, parentDocId)
        return DocumentsContract.createDocument(resolver, parentUri, type, name)
            ?.also { names[name] = DocumentsContract.getDocumentId(it) }
    }

    private fun treeFolder(treeUri: Uri, parentDocId: String): TreeFolder {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val now = SystemClock.elapsedRealtime()
        treeFolders[childrenUri]?.takeIf { now - it.listedAt < TREE_FOLDER_KNOWN_MS }?.let { return it }
        treeFolders.values.removeAll { now - it.listedAt >= TREE_FOLDER_KNOWN_MS }
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME
        )
        val names = HashMap<String, String>()
        runCatching {
            context.contentResolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
                while (cursor.moveToNext()) {
                    names[cursor.getString(1) ?: continue] = cursor.getString(0) ?: continue
                }
            }
        }
        return TreeFolder(names, now).also { treeFolders[childrenUri] = it }
    }

    private fun guessMimeForName(name: String): String {
        val ext = name.substringAfterLast('.', "").lowercase()
        return when (ext) {
            "jpg", "jpeg" -> "image/jpeg"
            "png" -> "image/png"
            "webp" -> "image/webp"
            "gif" -> "image/gif"
            "mp4" -> "video/mp4"
            "mkv" -> "video/x-matroska"
            "mov" -> "video/quicktime"
            "mp3" -> "audio/mpeg"
            "pdf" -> "application/pdf"
            "txt", "md" -> "text/plain"
            "json" -> "application/json"
            else -> "application/octet-stream"
        }
    }

    override fun localStorageFile(relPath: String): File? {
        val root = localStorageRoot ?: return null
        val cleaned = relPath.trimStart('/')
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

    /** 0 when the provider does not know the date. */
    private fun queryLastModified(uri: Uri): Long = runCatching {
        val column = arrayOf(DocumentsContract.Document.COLUMN_LAST_MODIFIED)
        context.contentResolver.query(uri, column, null, null, null)?.use { cursor ->
            if (cursor.moveToFirst() && !cursor.isNull(0)) cursor.getLong(0).coerceAtLeast(0L) else 0L
        }
    }.getOrNull() ?: 0L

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

    private companion object {
        const val TREE_FOLDER_KNOWN_MS = 60_000L
    }
}
