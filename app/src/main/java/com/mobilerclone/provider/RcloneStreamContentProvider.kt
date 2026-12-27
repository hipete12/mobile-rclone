package com.mobilerclone.provider

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Handler
import android.os.HandlerThread
import android.os.ParcelFileDescriptor
import android.os.ProxyFileDescriptorCallback
import android.os.storage.StorageManager
import android.provider.OpenableColumns
import android.system.ErrnoException
import android.system.OsConstants
import com.mobilerclone.MobileRcloneApp
import com.mobilerclone.rclone.RcloneBackend
import kotlinx.coroutines.runBlocking

/**
 * Seekable ContentProvider backed by StorageManager.openProxyFileDescriptor and
 * rclone's RangeOption handle reader. Allows external PDF, image, and document apps
 * that require content:// URIs to read remote (including crypt) files on demand
 * without downloading the entire file upfront.
 */
class RcloneStreamContentProvider : ContentProvider() {
    companion object {
        fun buildUri(context: Context, remote: String, relPath: String, fileName: String): Uri {
            return Uri.Builder()
                .scheme("content")
                .authority("${context.packageName}.streamprovider")
                .appendPath(remote)
                .appendQueryParameter("path", relPath)
                .appendQueryParameter("name", fileName)
                .build()
        }
    }

    private lateinit var ioThread: HandlerThread
    private lateinit var ioHandler: Handler

    override fun onCreate(): Boolean {
        ioThread = HandlerThread("RcloneProxyStreamIO").apply { start() }
        ioHandler = Handler(ioThread.looper)
        return true
    }

    override fun getType(uri: Uri): String {
        val (remote, relPath) = parseUri(uri) ?: return "application/octet-stream"
        val app = context?.applicationContext as? MobileRcloneApp ?: return "application/octet-stream"
        app.ensureEngineInitializedBlocking()
        return runCatching { runBlocking { app.backend.stat(remote, relPath).mimeType } }
            .getOrDefault("application/octet-stream")
    }

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?
    ): Cursor? {
        val (remote, relPath) = parseUri(uri) ?: return null
        val app = context?.applicationContext as? MobileRcloneApp ?: return null
        app.ensureEngineInitializedBlocking()
        val stat = runCatching { runBlocking { app.backend.stat(remote, relPath) } }.getOrNull() ?: return null

        val cols = projection ?: arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE)
        val cursor = MatrixCursor(cols, 1)
        val row = cursor.newRow()
        cols.forEach { col ->
            when (col) {
                OpenableColumns.DISPLAY_NAME -> row.add(stat.name)
                OpenableColumns.SIZE -> row.add(stat.size)
                else -> row.add(null)
            }
        }
        return cursor
    }

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor? {
        val (remote, relPath) = parseUri(uri) ?: return null
        val ctx = context ?: return null
        val app = ctx.applicationContext as? MobileRcloneApp ?: return null
        app.ensureEngineInitializedBlocking()

        val storageManager = ctx.getSystemService(StorageManager::class.java) ?: return null
        val handle = runBlocking { app.backend.openHandle(remote, relPath) }
        val callback = RemoteProxyCallback(app.backend, handle.handleId, handle.size)
        return storageManager.openProxyFileDescriptor(
            ParcelFileDescriptor.MODE_READ_ONLY,
            callback,
            ioHandler
        )
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null
    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int = 0
    override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?): Int = 0

    private fun parseUri(uri: Uri): Pair<String, String>? {
        val remote = uri.pathSegments.firstOrNull()?.takeIf { it.isNotBlank() } ?: return null
        val relPath = uri.getQueryParameter("path").orEmpty()
        return remote to relPath
    }
}

internal class RemoteProxyCallback(
    private val backend: RcloneBackend,
    private val handleId: Long,
    private val fileSize: Long
) : ProxyFileDescriptorCallback() {
    override fun onGetSize(): Long = fileSize

    override fun onRead(offset: Long, size: Int, data: ByteArray): Int {
        if (offset >= fileSize || size <= 0) return 0
        val chunk = backend.readHandleBytesSync(handleId, offset, size)
            ?: throw ErrnoException("onRead", OsConstants.EIO)
        val n = minOf(chunk.size, size, data.size)
        System.arraycopy(chunk, 0, data, 0, n)
        return n
    }

    override fun onRelease() {
        runCatching { runBlocking { backend.closeHandle(handleId) } }
    }
}
