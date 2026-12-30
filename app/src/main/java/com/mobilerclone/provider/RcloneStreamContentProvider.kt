package com.mobilerclone.provider

import android.content.ContentProvider
import android.content.ContentValues
import android.content.Context
import android.content.res.AssetFileDescriptor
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
import java.io.FileNotFoundException

/**
 * Seekable ContentProvider backed by StorageManager.openProxyFileDescriptor and
 * rclone's RangeOption handle reader. Uses a dedicated HandlerThread per open handle
 * so concurrent opens (e.g. EXIF + full decode) never deadlock each other.
 */
class RcloneStreamContentProvider : ContentProvider() {
    companion object {
        fun buildUri(context: Context, remote: String, relPath: String, fileName: String): Uri {
            return Uri.Builder()
                .scheme("content")
                .authority("${context.packageName}.streamprovider")
                .appendPath(remote)
                .appendPath(fileName)
                .appendQueryParameter("path", relPath)
                .build()
        }
    }

    override fun onCreate(): Boolean = true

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

    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor {
        val (pfd, _) = openProxyHandle(uri)
        return pfd
    }

    override fun openAssetFile(uri: Uri, mode: String): AssetFileDescriptor {
        val (pfd, size) = openProxyHandle(uri)
        return AssetFileDescriptor(pfd, 0, size)
    }

    private fun openProxyHandle(uri: Uri): Pair<ParcelFileDescriptor, Long> {
        val (remote, relPath) = parseUri(uri) ?: throw FileNotFoundException("Invalid URI: $uri")
        val ctx = context ?: throw FileNotFoundException("Provider context unavailable")
        val app = ctx.applicationContext as? MobileRcloneApp ?: throw FileNotFoundException("App unavailable")
        app.ensureEngineInitializedBlocking()

        return openRemoteFile(ctx, app.backend, remote, relPath)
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

/**
 * Opens a remote file for another app, and returns its size too. Every open file gets a thread of its
 * own, so that a slow one does not hold up the others.
 */
internal fun openRemoteFile(
    context: Context,
    backend: RcloneBackend,
    remote: String,
    relPath: String
): Pair<ParcelFileDescriptor, Long> {
    val storageManager = context.getSystemService(StorageManager::class.java)
        ?: throw FileNotFoundException("StorageManager unavailable")
    val handle = runCatching { runBlocking { backend.openHandle(remote, relPath) } }
        .getOrElse { err -> throw FileNotFoundException(err.message ?: "Failed to open $remote:$relPath") }
    val thread = HandlerThread("RcloneProxy-${handle.handleId}").apply { start() }
    val callback = RemoteProxyCallback(backend, handle.handleId, handle.size) { thread.quitSafely() }
    try {
        val file = storageManager.openProxyFileDescriptor(
            ParcelFileDescriptor.MODE_READ_ONLY,
            callback,
            Handler(thread.looper)
        )
        return file to handle.size
    } catch (err: Exception) {
        callback.onRelease()
        throw err
    }
}

internal class RemoteProxyCallback(
    private val backend: RcloneBackend,
    private val handleId: Long,
    private val fileSize: Long,
    private val onReleased: (() -> Unit)? = null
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
        onReleased?.invoke()
    }
}
