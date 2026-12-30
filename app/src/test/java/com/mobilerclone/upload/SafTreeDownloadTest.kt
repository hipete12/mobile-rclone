package com.mobilerclone.upload

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.database.MatrixCursor
import android.net.Uri
import android.os.Bundle
import android.os.ParcelFileDescriptor
import android.provider.DocumentsContract
import android.provider.DocumentsContract.Document
import androidx.test.core.app.ApplicationProvider
import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner

/** Downloads into a folder that was chosen with the picker of the system. */
@RunWith(RobolectricTestRunner::class)
class SafTreeDownloadTest {
    @get:Rule
    val temp = TemporaryFolder()
    private val chosen = DocumentsContract.buildTreeDocumentUri("folders", "root").toString()
    private lateinit var source: File
    private val bridge by lazy { AndroidUploadSourceBridge(ApplicationProvider.getApplicationContext(), null) }

    @Before
    fun setUp() {
        FolderProvider.root = temp.newFolder("chosen")
        FolderProvider.listings = 0
        Robolectric.buildContentProvider(FolderProvider::class.java).create("folders")
        source = temp.newFile("source").apply { writeText("new") }
    }

    private fun save(path: String) = bridge.copyFileToSafTree(source, chosen, path)

    private fun files() = FolderProvider.root.walk().filter { it.isFile }
        .map { "${it.relativeTo(FolderProvider.root)}=${it.readText()}" }.sorted().toList()

    @Test
    fun `a folder is listed once for all its files`() {
        repeat(50) { save("Trip/Day $it/a.jpg") }
        repeat(50) { save("Trip/$it.jpg") }
        assertEquals(100, files().size)
        // The chosen folder, "Trip", and every day.
        assertEquals(52, FolderProvider.listings)
    }

    @Test
    fun `an existing file is replaced`() {
        File(FolderProvider.root, "Trip").mkdir()
        File(FolderProvider.root, "Trip/a.jpg").writeText("something old")
        save("Trip/a.jpg")
        save("Trip/a.jpg")
        assertEquals(listOf("Trip/a.jpg=new"), files())
    }

    @Test
    fun `a folder that was removed meanwhile is made again`() {
        save("Trip/a.jpg")
        assertTrue(File(FolderProvider.root, "Trip").deleteRecursively())
        save("Trip/b.jpg")
        assertEquals(listOf("Trip/b.jpg=new"), files())
    }

    /** Robolectric can't ask a real [android.provider.DocumentsProvider] for its files. */
    class FolderProvider : ContentProvider() {
        companion object {
            lateinit var root: File
            var listings = 0
        }

        private fun file(uri: Uri) = DocumentsContract.getDocumentId(uri).let { if (it == "root") root else File(root, it) }

        override fun onCreate() = true
        override fun getType(uri: Uri): String? = null
        override fun insert(uri: Uri, values: ContentValues?): Uri? = null
        override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?) = 0
        override fun update(uri: Uri, values: ContentValues?, selection: String?, selectionArgs: Array<out String>?) = 0

        override fun query(
            uri: Uri, projection: Array<out String>?, selection: String?, selectionArgs: Array<out String>?, sortOrder: String?
        ): Cursor {
            check(uri.lastPathSegment == "children")
            listings++
            return MatrixCursor(projection).also { cursor ->
                for (file in file(uri).listFiles().orEmpty()) cursor.addRow(arrayOf(file.relativeTo(root).path, file.name))
            }
        }

        override fun call(method: String, arg: String?, extras: Bundle?): Bundle? {
            @Suppress("DEPRECATION")
            val uri = extras!!.getParcelable<Uri>("uri")!!
            val file = file(uri)
            when (method) {
                "android:deleteDocument" -> file.deleteRecursively()
                "android:createDocument" -> {
                    val created = File(file, extras.getString(Document.COLUMN_DISPLAY_NAME)!!)
                    val isFolder = extras.getString(Document.COLUMN_MIME_TYPE) == Document.MIME_TYPE_DIR
                    if (!file.isDirectory || !(if (isFolder) created.mkdir() else created.createNewFile())) return null
                    val id = created.relativeTo(root).path
                    return Bundle().apply { putParcelable("uri", DocumentsContract.buildDocumentUriUsingTree(uri, id)) }
                }
            }
            return Bundle()
        }

        override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor =
            ParcelFileDescriptor.open(file(uri), ParcelFileDescriptor.parseMode(mode))
    }
}
