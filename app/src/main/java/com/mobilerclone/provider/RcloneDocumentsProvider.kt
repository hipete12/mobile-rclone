package com.mobilerclone.provider

import android.database.Cursor
import android.database.MatrixCursor
import android.os.CancellationSignal
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract.Document
import android.provider.DocumentsContract.Root
import android.provider.DocumentsProvider
import com.mobilerclone.MobileRcloneApp
import com.mobilerclone.R
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import kotlinx.coroutines.runBlocking
import java.io.FileNotFoundException

/**
 * Exposes all configured rclone remotes (including crypt remotes and custom S3/WebDAV
 * endpoints) natively inside Android's system file picker (SAF DocumentsProvider).
 */
class RcloneDocumentsProvider : DocumentsProvider() {
    companion object {
        val DEFAULT_ROOT_PROJECTION = arrayOf(
            Root.COLUMN_ROOT_ID,
            Root.COLUMN_FLAGS,
            Root.COLUMN_ICON,
            Root.COLUMN_TITLE,
            Root.COLUMN_SUMMARY,
            Root.COLUMN_DOCUMENT_ID
        )

        val DEFAULT_DOCUMENT_PROJECTION = arrayOf(
            Document.COLUMN_DOCUMENT_ID,
            Document.COLUMN_MIME_TYPE,
            Document.COLUMN_DISPLAY_NAME,
            Document.COLUMN_LAST_MODIFIED,
            Document.COLUMN_FLAGS,
            Document.COLUMN_SIZE
        )
    }

    override fun onCreate(): Boolean = true

    private fun app(): MobileRcloneApp {
        val app = context?.applicationContext as? MobileRcloneApp
            ?: throw FileNotFoundException("Application context unavailable")
        app.ensureEngineInitializedBlocking()
        return app
    }

    override fun queryRoots(projection: Array<out String>?): Cursor {
        val cols = projection ?: DEFAULT_ROOT_PROJECTION
        val cursor = MatrixCursor(cols)
        val app = runCatching { app() }.getOrNull() ?: return cursor
        val remotes = runCatching { runBlocking { app.backend.listRemotes() } }.getOrDefault(emptyList())

        remotes.forEach { remote ->
            val row = cursor.newRow()
            row.add(Root.COLUMN_ROOT_ID, remote.name)
            row.add(
                Root.COLUMN_FLAGS,
                Root.FLAG_SUPPORTS_CREATE or Root.FLAG_SUPPORTS_IS_CHILD
            )
            row.add(Root.COLUMN_ICON, R.mipmap.ic_launcher)
            row.add(Root.COLUMN_TITLE, remote.name)
            val summary = buildString {
                append(remote.type.uppercase())
                if (remote.isCrypt) append(" • Encrypted")
                if (remote.endpoint.isNotBlank()) append(" • ").append(remote.endpoint)
            }
            row.add(Root.COLUMN_SUMMARY, summary)
            row.add(Root.COLUMN_DOCUMENT_ID, RcloneConfigHelper.encodeDocumentId(remote.name, ""))
        }
        return cursor
    }

    override fun queryDocument(documentId: String, projection: Array<out String>?): Cursor {
        val cols = projection ?: DEFAULT_DOCUMENT_PROJECTION
        val cursor = MatrixCursor(cols)
        val app = app()
        val (remote, relPath) = decode(documentId)
        val entry = runBlocking { app.backend.stat(remote, relPath) }
        includeEntry(cursor, remote, entry)
        return cursor
    }

    override fun queryChildDocuments(
        parentDocumentId: String,
        projection: Array<out String>?,
        sortOrder: String?
    ): Cursor {
        val cols = projection ?: DEFAULT_DOCUMENT_PROJECTION
        val cursor = MatrixCursor(cols)
        val app = app()
        val (remote, relPath) = decode(parentDocumentId)
        val entries = runBlocking { app.backend.list(remote, relPath) }
        entries.forEach { entry ->
            includeEntry(cursor, remote, entry)
        }
        return cursor
    }

    override fun isChildDocument(parentDocumentId: String, documentId: String): Boolean {
        val (pRemote, pPath) = runCatching { decode(parentDocumentId) }.getOrNull() ?: return false
        val (cRemote, cPath) = runCatching { decode(documentId) }.getOrNull() ?: return false
        if (pRemote != cRemote) return false
        if (pPath.isEmpty()) return true
        return cPath == pPath || cPath.startsWith("$pPath/")
    }

    override fun openDocument(
        documentId: String,
        mode: String,
        signal: CancellationSignal?
    ): ParcelFileDescriptor {
        val ctx = context ?: throw FileNotFoundException("No context")
        val app = app()
        val (remote, relPath) = decode(documentId)
        return openRemoteFile(ctx, app.backend, remote, relPath).first
    }

    override fun createDocument(parentDocumentId: String, mimeType: String, displayName: String): String {
        val app = app()
        val (remote, parentPath) = decode(parentDocumentId)
        // An existing file stays as it is, and the new one gets another name.
        val taken = runBlocking { app.backend.list(remote, parentPath) }.mapTo(HashSet()) { it.name }
        val name = RcloneConfigHelper.freeName(childName(displayName), taken)
        val newPath = RcloneConfigHelper.joinPath(parentPath, name)
        runBlocking {
            if (mimeType == Document.MIME_TYPE_DIR) {
                app.backend.mkdir(remote, newPath)
            } else {
                app.backend.writeText(remote, newPath, "")
            }
        }
        return RcloneConfigHelper.encodeDocumentId(remote, newPath)
    }

    override fun renameDocument(documentId: String, displayName: String): String {
        val app = app()
        val (remote, relPath) = decode(documentId)
        val stat = runBlocking { app.backend.stat(remote, relPath) }
        val parent = RcloneConfigHelper.parentPath(relPath)
        val newPath = RcloneConfigHelper.joinPath(parent, childName(displayName))
        if (newPath == relPath) return documentId
        val taken = runBlocking { app.backend.list(remote, parent) }.any { it.path == newPath }
        if (taken) throw FileNotFoundException("$displayName already exists")
        runBlocking { app.backend.rename(remote, relPath, newPath, stat.isDir) }
        return RcloneConfigHelper.encodeDocumentId(remote, newPath)
    }

    override fun deleteDocument(documentId: String) {
        val app = app()
        val (remote, relPath) = decode(documentId)
        val stat = runBlocking { app.backend.stat(remote, relPath) }
        runBlocking { app.backend.delete(remote, relPath, stat.isDir) }
    }

    private fun decode(documentId: String): Pair<String, String> = try {
        RcloneConfigHelper.decodeDocumentId(documentId)
    } catch (err: IllegalArgumentException) {
        throw FileNotFoundException(err.message)
    }

    /** The name comes from another app and must stay a name, not a path. */
    private fun childName(name: String): String =
        name.replace('/', '_').let { if (it.isBlank() || it == "." || it == "..") "_" else it }

    private fun includeEntry(cursor: MatrixCursor, remote: String, entry: FileEntry) {
        val row = cursor.newRow()
        val docId = RcloneConfigHelper.encodeDocumentId(remote, entry.path)
        val mime = if (entry.isDir) Document.MIME_TYPE_DIR else entry.mimeType
        var flags = Document.FLAG_SUPPORTS_DELETE or Document.FLAG_SUPPORTS_RENAME
        if (entry.isDir) {
            flags = flags or Document.FLAG_DIR_SUPPORTS_CREATE
        }
        row.add(Document.COLUMN_DOCUMENT_ID, docId)
        row.add(Document.COLUMN_MIME_TYPE, mime)
        row.add(Document.COLUMN_DISPLAY_NAME, entry.name)
        row.add(Document.COLUMN_LAST_MODIFIED, entry.modTimeMillis.takeIf { it > 0 })
        row.add(Document.COLUMN_FLAGS, flags)
        row.add(Document.COLUMN_SIZE, entry.size)
    }
}
