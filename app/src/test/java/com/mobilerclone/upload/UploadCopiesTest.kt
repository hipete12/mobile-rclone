package com.mobilerclone.upload

import com.mobilerclone.cache.CacheLocation
import com.mobilerclone.cache.CachedMediaEntry
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.cache.MediaCacheManifest
import com.mobilerclone.cache.MediaKind
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class UploadCopiesTest {
    private val config = MutableStateFlow(MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("cloud"))))
    private val isWorking = MutableStateFlow(true)
    private val copies = UploadCopies(config, isWorking, emptyFlow())

    private fun item(index: Int, path: String, status: UploadItemStatus = UploadItemStatus.COMPLETED) =
        UploadBatchItem(index, path.substringAfterLast('/'), path, path, sizeBytes = 100, status = status)

    private fun batch(vararg items: UploadBatchItem) = UploadBatch(
        "b", "Trip", UploadSourceKind.SAF_TREE, dstRemote = "cloud", dstDir = "", remoteRoot = "",
        items = items.toList(), followsCopies = true, status = UploadBatchStatus.UPLOADING
    )

    private fun manifest(vararg files: Pair<String, Long>) = MediaCacheManifest(
        entries = files.associate { (name, size) ->
            name to CachedMediaEntry(name, size, 0, MediaKind.IMAGE, cachedFileName = "$name.webp")
        }
    )

    @Test
    fun `only pictures that get a copy are counted`() {
        val batch = batch(
            item(0, "夏/1.jpg"), item(1, "夏/2.jpg", UploadItemStatus.UPLOADING), item(2, "夏/v.mp4"), item(3, "夏/n.txt"),
            item(4, "夏/same.jpg").copy(unchanged = true), item(5, "夏/broken.jpg", UploadItemStatus.FAILED),
            item(6, "夏/.img/1.webp"), item(7, "other/3.jpg", UploadItemStatus.PENDING)
        )
        assertEquals("0/3", countCopies(batch, copies).cachedCount)
        config.value = MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("cloud", "夏")))
        assertEquals("0/2", countCopies(batch, copies).cachedCount)
        config.value = MediaCacheConfig(enabled = false)
        assertNull(countCopies(batch, copies).cachedCount)
        // Uploads of older versions, and downloads.
        config.value = MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("cloud")))
        assertNull(countCopies(batch.copy(followsCopies = false), copies).cachedCount)
        assertNull(countCopies(batch.copy(direction = TransferBatchDirection.DOWNLOAD), copies).cachedCount)
    }

    @Test
    fun `copies count for the right file once it is there`() {
        val before = batch(
            item(0, "a/1.jpg"), item(1, "a/2.jpg"), item(2, "a/3.jpg", UploadItemStatus.UPLOADING), item(3, "b/1.jpg")
        )
        // 2.jpg is the copy of an older file of that name.
        val marked = markCached(before, "a", manifest("1.jpg" to 100L, "2.jpg" to 50L, "3.jpg" to 100L))
        assertEquals("1/4", countCopies(marked, copies).cachedCount)
        val sent = marked.copy(items = marked.items.map { it.copy(status = UploadItemStatus.COMPLETED) }, status = UploadBatchStatus.COMPLETED)
        assertEquals("2/4", countCopies(sent, copies).cachedCount)
        assertTrue(countCopies(sent, copies).isCaching)
        isWorking.value = false
        assertEquals(false, countCopies(sent, copies).isCaching)
    }
}
