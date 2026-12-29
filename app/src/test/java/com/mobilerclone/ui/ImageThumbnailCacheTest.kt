package com.mobilerclone.ui

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.concurrent.atomic.AtomicInteger

class ImageThumbnailCacheTest {

    private data class FakeThumb(val payload: ByteArray, val sizeKb: Int = 16)

    private class CountingImageBackend(
        private val downloadDelayMs: Long = 0L,
        private val delegate: FakeRcloneBackend = FakeRcloneBackend()
    ) : RcloneBackend by delegate {
        val files get() = delegate.files
        val downloadCalls = AtomicInteger(0)
        val activeDownloads = AtomicInteger(0)
        val peakConcurrency = AtomicInteger(0)

        override suspend fun downloadLocal(remote: String, path: String, destLocalPath: String): Long {
            downloadCalls.incrementAndGet()
            val cur = activeDownloads.incrementAndGet()
            peakConcurrency.updateAndGet { maxOf(it, cur) }
            try {
                if (downloadDelayMs > 0) delay(downloadDelayMs)
                val data = delegate.files[remote]?.get(path.trim('/'))
                    ?: throw IllegalStateException("missing $remote:$path")
                val out = File(destLocalPath)
                out.parentFile?.mkdirs()
                out.writeBytes(data)
                return data.size.toLong()
            } finally {
                activeDownloads.decrementAndGet()
            }
        }
    }

    private fun buildCache(
        backend: RcloneBackend,
        cacheRoot: File,
        localStorageRoot: File? = null,
        maxConcurrency: Int = 4,
        maxDiskCacheBytes: Long = 64L * 1024 * 1024,
        maxRemoteDownloadBytes: Long = 35L * 1024 * 1024,
        memoryCacheKb: Int = 1024
    ): ThumbnailCacheCore<FakeThumb> = ThumbnailCacheCore(
        backend = backend,
        cacheRootDir = cacheRoot,
        localStorageRoot = localStorageRoot,
        maxConcurrency = maxConcurrency,
        maxDiskCacheBytes = maxDiskCacheBytes,
        maxRemoteDownloadBytes = maxRemoteDownloadBytes,
        memoryCacheKb = memoryCacheKb,
        ioDispatcher = Dispatchers.IO,
        decoder = { file, _ ->
            if (file.exists() && file.length() > 0L) FakeThumb(file.readBytes(), sizeKb = 32) else null
        },
        encoder = { thumb, outFile ->
            outFile.writeBytes(thumb.payload)
            true
        },
        sizeOfKb = { it.sizeKb }
    )

    @Test
    fun calculateInSampleSizeComputesPowerOfTwo() {
        assertEquals(1, ThumbnailCacheCore.calculateInSampleSize(300, 200, 400))
        assertEquals(1, ThumbnailCacheCore.calculateInSampleSize(799, 500, 400))
        assertEquals(2, ThumbnailCacheCore.calculateInSampleSize(800, 600, 400))
        assertEquals(4, ThumbnailCacheCore.calculateInSampleSize(2400, 1600, 400))
        assertEquals(8, ThumbnailCacheCore.calculateInSampleSize(4000, 3000, 400))
        assertEquals(1, ThumbnailCacheCore.calculateInSampleSize(0, 0, 400))
    }

    @Test
    fun byteBoundedLruEvictsLeastRecentlyUsedEntries() {
        val lru = ByteBoundedLruCache<String, Int>(maxKb = 100) { it }
        lru.put("a", 40)
        lru.put("b", 40)
        // Touch "a" so "b" becomes least recently used
        assertEquals(40, lru.get("a"))
        lru.put("c", 40) // total would be 120 > 100 -> evicts "b"
        assertEquals(40, lru.get("a"))
        assertNull(lru.get("b"))
        assertEquals(40, lru.get("c"))
    }

    @Test
    fun remoteCryptImageCachesInMemoryAndDiskWithoutRedownloading() = runBlocking {
        val tempRoot = Files.createTempDirectory("thumb_cache_test").toFile()
        try {
            val backend = CountingImageBackend()
            backend.files["gdrive_crypt"] = linkedMapOf(
                "album/vacation.jpg" to byteArrayOf(1, 2, 3, 4, 5, 6, 7, 8)
            )
            val cache = buildCache(backend, tempRoot)
            val entry = FileEntry("vacation.jpg", "album/vacation.jpg", 8, "image/jpeg", modTimeMillis = 1000L)

            assertNull(cache.peekMemory("gdrive_crypt", entry, 400))

            // 1st load: downloads from crypt remote, decodes, stores in L1 + L2
            val first = cache.loadThumbnail("gdrive_crypt", entry, 400)
            assertNotNull(first)
            assertEquals(1, backend.downloadCalls.get())
            assertNotNull(cache.peekMemory("gdrive_crypt", entry, 400))

            // 2nd load: L1 memory cache hit (0 extra downloads)
            val second = cache.loadThumbnail("gdrive_crypt", entry, 400)
            assertNotNull(second)
            assertEquals(1, backend.downloadCalls.get())

            // 3rd load after clearing memory cache: L2 disk thumbnail cache hit (still 0 extra downloads)
            cache.clearMemoryCache()
            assertNull(cache.peekMemory("gdrive_crypt", entry, 400))
            val third = cache.loadThumbnail("gdrive_crypt", entry, 400)
            assertNotNull(third)
            assertEquals(1, backend.downloadCalls.get())
            assertNotNull(cache.peekMemory("gdrive_crypt", entry, 400))
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun localFastPathAndOpenCacheReuseSkipRemoteDownload() = runBlocking {
        val tempRoot = Files.createTempDirectory("thumb_fastpath_test").toFile()
        val localStorage = Files.createTempDirectory("local_storage_test").toFile()
        try {
            val backend = CountingImageBackend()
            val localPic = File(localStorage, "DCIM/cat.png").apply {
                parentFile?.mkdirs()
                writeBytes(byteArrayOf(9, 8, 7, 6))
            }
            val openCacheEntry = FileEntry("cached.webp", "pics/cached.webp", 5, "image/webp", modTimeMillis = 555L)
            val openCacheFile = File(File(tempRoot, "open_cache"), RcloneConfigHelper.cacheKeyFileName("s3-custom", openCacheEntry)).apply {
                parentFile?.mkdirs()
                writeBytes(byteArrayOf(1, 2, 3, 4, 5))
            }
            assertTrue(localPic.exists())
            assertTrue(openCacheFile.exists())

            val cache = buildCache(backend, tempRoot, localStorageRoot = localStorage)

            // Local fast path reads directly from localStorageRoot without backend.downloadLocal
            val localEntry = FileEntry("cat.png", "DCIM/cat.png", 4, "image/png", modTimeMillis = 200L)
            assertNotNull(cache.loadThumbnail("local", localEntry, 300))
            assertEquals(0, backend.downloadCalls.get())
            // ... and leaves no thumbnail on disk
            assertTrue(tempRoot.walk().none { it.name.endsWith(".thumb") })

            // Path traversal outside localStorageRoot is rejected
            assertNull(ThumbnailCacheCore.resolveSafeLocalFile(localStorage, "../../etc/passwd"))

            // open_cache reuse skips downloadLocal for remote images already opened earlier
            assertNotNull(cache.loadThumbnail("s3-custom", openCacheEntry, 300))
            assertEquals(0, backend.downloadCalls.get())
        } finally {
            tempRoot.deleteRecursively()
            localStorage.deleteRecursively()
        }
    }

    @Test
    fun skipsNonImagesOversizedFilesAndCapsConcurrency() = runBlocking {
        val tempRoot = Files.createTempDirectory("thumb_limits_test").toFile()
        try {
            val backend = CountingImageBackend(downloadDelayMs = 40L)
            val remoteFiles = linkedMapOf<String, ByteArray?>()
            val entries = (1..8).map { i ->
                val p = "gallery/img_$i.jpg"
                remoteFiles[p] = byteArrayOf(i.toByte(), 2, 3, 4)
                FileEntry("img_$i.jpg", p, 4, "image/jpeg", modTimeMillis = 100L + i)
            }
            backend.files["custom-s3"] = remoteFiles

            val cache = buildCache(
                backend = backend,
                cacheRoot = tempRoot,
                maxConcurrency = 2,
                maxRemoteDownloadBytes = 1024L
            )

            // Non-image, directory, and oversized image return null with 0 downloads
            assertNull(cache.loadThumbnail("custom-s3", FileEntry("doc.pdf", "doc.pdf", 100, "application/pdf"), 300))
            assertNull(cache.loadThumbnail("custom-s3", FileEntry("folder.jpg", "folder.jpg", 0, "inode/directory", isDir = true), 300))
            assertNull(cache.loadThumbnail("custom-s3", FileEntry("huge.tiff", "huge.tiff", 10_000L, "image/tiff"), 300))
            assertEquals(0, backend.downloadCalls.get())

            // Deduplicate concurrent calls for the same image
            val dupResults = (1..4).map {
                async { cache.loadThumbnail("custom-s3", entries.first(), 300) }
            }.awaitAll()
            assertTrue(dupResults.all { it != null })
            assertEquals(1, backend.downloadCalls.get())

            // Load remaining 7 images concurrently and confirm peak concurrency <= 2
            val batchResults = entries.drop(1).map { e ->
                async { cache.loadThumbnail("custom-s3", e, 300) }
            }.awaitAll()
            assertTrue(batchResults.all { it != null })
            assertEquals(8, backend.downloadCalls.get())
            assertTrue("Expected peak concurrency <= 2, got ${backend.peakConcurrency.get()}", backend.peakConcurrency.get() <= 2)
        } finally {
            tempRoot.deleteRecursively()
        }
    }

    @Test
    fun trimDiskCacheEvictsOldestThumbnails() {
        val tempRoot = Files.createTempDirectory("thumb_trim_test").toFile()
        try {
            val thumbDir = File(tempRoot, "thumb_cache").apply { mkdirs() }
            val oldFile = File(thumbDir, "a.thumb").apply {
                writeBytes(ByteArray(600))
                setLastModified(1000L)
            }
            val midFile = File(thumbDir, "b.thumb").apply {
                writeBytes(ByteArray(600))
                setLastModified(2000L)
            }
            val newFile = File(thumbDir, "c.thumb").apply {
                writeBytes(ByteArray(600))
                setLastModified(3000L)
            }

            val cache = buildCache(
                backend = FakeRcloneBackend(),
                cacheRoot = tempRoot,
                maxDiskCacheBytes = 1000L
            )
            cache.trimDiskCacheIfNeeded()

            assertTrue(!oldFile.exists())
            assertTrue(!midFile.exists())
            assertTrue(newFile.exists())
        } finally {
            tempRoot.deleteRecursively()
        }
    }
}
