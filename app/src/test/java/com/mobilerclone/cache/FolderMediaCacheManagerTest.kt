package com.mobilerclone.cache

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.RcloneException
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.rclone.StreamRegistration
import com.mobilerclone.rclone.ClipboardMode
import com.mobilerclone.ui.FakeRcloneBackend
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.ThumbnailCacheCore
import com.mobilerclone.upload.UploadBatch
import com.mobilerclone.upload.UploadBatchStatus
import com.mobilerclone.upload.UploadCopies
import com.mobilerclone.upload.UploadListener
import com.mobilerclone.upload.UploadQueueManager
import com.mobilerclone.upload.UploadSourceBridge
import java.io.File
import java.nio.file.Files
import java.util.Collections
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

private val ONLINE = listOf("cloud", "gdrive_crypt", "s3-custom", "public-http").map(::CacheLocation)

class FolderMediaCacheManagerTest {

    private class MockMediaBackend(
        private val delegate: FakeRcloneBackend = FakeRcloneBackend(),
        var readOnlyRemote: String? = null
    ) : RcloneBackend by delegate {
        val files get() = delegate.files
        val modTimes = linkedMapOf<String, Long>()
        val downloadCalls: MutableList<String> = Collections.synchronizedList(mutableListOf())
        val uploadCalls: MutableList<String> = Collections.synchronizedList(mutableListOf())
        /** What uploads to paths with this beginning are answered with. */
        var uploadErrors: Map<String, String> = emptyMap()
        val streamRegistered = mutableListOf<String>()
        val streamRevoked = mutableListOf<String>()

        fun putFile(remote: String, path: String, bytes: ByteArray, modTimeMillis: Long = 1_700_000_000_000L) {
            delegate.files.getOrPut(remote) { linkedMapOf() }[path.trim('/')] = bytes
            modTimes["$remote::${path.trim('/')}"] = modTimeMillis
        }

        fun putDir(remote: String, path: String) {
            delegate.files.getOrPut(remote) { linkedMapOf() }[path.trim('/')] = null
        }

        /** Reading a path that ends like this fails, as with a bad connection. */
        @Volatile
        var unreachable: String? = null

        private fun reach(path: String) {
            if (unreachable?.let(path::endsWith) == true) throw RcloneException("read tcp: connection reset by peer")
        }

        /** Conversions run at the same time, the maps of the fake are not made for that. */
        private val gate = Mutex()

        override suspend fun list(remote: String, path: String): List<FileEntry> = gate.withLock {
            reach(path)
            val map = delegate.files[remote] ?: throw RcloneException("remote $remote not found")
            val clean = path.trim('/')
            map.entries.mapNotNull { (p, data) ->
                val parent = RcloneConfigHelper.parentPath(p)
                if (parent != clean) return@mapNotNull null
                val name = p.substringAfterLast('/')
                val isDir = data == null
                FileEntry(
                    name = name,
                    path = p,
                    size = data?.size?.toLong() ?: 0L,
                    mimeType = when {
                        isDir -> "inode/directory"
                        name.endsWith(".mp4") -> "video/mp4"
                        name.endsWith(".jpg") || name.endsWith(".jpeg") -> "image/jpeg"
                        name.endsWith(".png") -> "image/png"
                        name.endsWith(".webp") -> "image/webp"
                        name.endsWith(".txt") -> "text/plain"
                        else -> "application/octet-stream"
                    },
                    modTimeMillis = modTimes["$remote::$p"] ?: 1_700_000_000_000L,
                    isDir = isDir
                )
            }
        }

        override suspend fun mkdir(remote: String, path: String) {
            if (remote == readOnlyRemote) throw RcloneException("403 Permission denied: read-only remote")
            gate.withLock { delegate.mkdir(remote, path) }
        }

        override suspend fun stat(remote: String, path: String) = gate.withLock { delegate.stat(remote, path) }

        override suspend fun readText(remote: String, path: String, maxBytes: Long) =
            gate.withLock { reach(path); delegate.readText(remote, path, maxBytes) }

        override suspend fun writeText(remote: String, path: String, content: String) =
            gate.withLock { delegate.writeText(remote, path, content) }

        override suspend fun delete(remote: String, path: String, isDir: Boolean) =
            gate.withLock { delegate.delete(remote, path, isDir) }

        override suspend fun startTransfer(
            operation: String, srcRemote: String, srcPath: String, dstRemote: String, dstPath: String, isDir: Boolean
        ) = gate.withLock { delegate.startTransfer(operation, srcRemote, srcPath, dstRemote, dstPath, isDir) }

        fun paths(remote: String): List<String> = runBlocking {
            gate.withLock { delegate.files[remote].orEmpty().keys.sorted() }
        }

        suspend fun moveFolder(remote: String, from: String, to: String) = gate.withLock {
            val map = delegate.files.getValue(remote)
            for ((path, data) in map.filterKeys { it == from || it.startsWith("$from/") }) {
                map.remove(path)
                map[to + path.removePrefix(from)] = data
            }
        }

        override suspend fun downloadLocal(remote: String, path: String, destLocalPath: String): Long {
            downloadCalls += "$remote:$path"
            val data = gate.withLock { delegate.files[remote]?.get(path.trim('/')) }
                ?: throw RcloneException("not found $remote:$path")
            val out = File(destLocalPath)
            out.parentFile?.mkdirs()
            out.writeBytes(data)
            return data.size.toLong()
        }

        override suspend fun uploadLocal(localPath: String, remote: String, path: String) {
            if (remote == readOnlyRemote) throw RcloneException("403 Permission denied: read-only remote")
            uploadErrors.entries.firstOrNull { path.startsWith(it.key) }?.let { throw RcloneException(it.value) }
            uploadCalls += "$remote:$path"
            val file = File(localPath)
            val bytes = file.readBytes()
            gate.withLock { putFile(remote, path, bytes, file.lastModified()) }
        }

        override suspend fun uploadLocalTrackedWithId(
            localPath: String,
            remote: String,
            path: String,
            transferId: String,
            hiddenFromList: Boolean
        ) = uploadLocal(localPath, remote, path)

        override suspend fun registerStream(remote: String, path: String): StreamRegistration {
            streamRegistered += "$remote:$path"
            return delegate.registerStream(remote, path)
        }

        override suspend fun revokeStream(token: String) {
            streamRevoked += token
            delegate.revokeStream(token)
        }
    }

    private class FakeCompressionEngine : MediaCompressionEngine {
        val imageCompressCount = AtomicInteger(0)
        val videoCompressCount = AtomicInteger(0)
        val posterExtractCount = AtomicInteger(0)
        val lastPosterUsedHttp = mutableListOf<Boolean>()

        override suspend fun compressImage(
            sourceFile: File,
            destFile: File,
            algorithm: ImageCompressionAlgorithm,
            qualityPercent: Int,
            maxDimensionPx: Int
        ): CompressedOutput {
            imageCompressCount.incrementAndGet()
            val srcSize = sourceFile.length().coerceAtLeast(100L)
            val compressedSize = (srcSize * qualityPercent / 200L).coerceAtLeast(32L).toInt()
            val payload = ByteArray(compressedSize) { (algorithm.ordinal + qualityPercent).toByte() }
            destFile.parentFile?.mkdirs()
            destFile.writeBytes(payload)
            return CompressedOutput(destFile, destFile.length(), algorithm.mimeType)
        }

        override suspend fun extractVideoPoster(
            sourceFileOrUrl: String,
            isHttpUrl: Boolean,
            destFile: File,
            imageAlgorithm: ImageCompressionAlgorithm,
            qualityPercent: Int,
            maxDimensionPx: Int
        ): CompressedOutput {
            posterExtractCount.incrementAndGet()
            lastPosterUsedHttp += isHttpUrl
            val payload = "POSTER:$qualityPercent:$isHttpUrl".toByteArray()
            destFile.parentFile?.mkdirs()
            destFile.writeBytes(payload)
            return CompressedOutput(destFile, destFile.length(), imageAlgorithm.mimeType)
        }

        override suspend fun compressVideo(
            sourceFile: File,
            destFile: File,
            algorithm: VideoCompressionAlgorithm,
            qualityPercent: Int,
            maxWidthPx: Int
        ): CompressedOutput {
            videoCompressCount.incrementAndGet()
            val srcSize = sourceFile.length().coerceAtLeast(200L)
            val compressedSize = (srcSize * qualityPercent / 200L).coerceAtLeast(64L).toInt()
            val payload = ByteArray(compressedSize) { (algorithm.ordinal + 10).toByte() }
            destFile.parentFile?.mkdirs()
            destFile.writeBytes(payload)
            return CompressedOutput(destFile, destFile.length(), algorithm.mimeType)
        }
    }

    @Test
    fun createsImgCacheCompressesMediaAndDetectsAddedModifiedDeletedAndSettingsChanges() = runBlocking {
        val workRoot = Files.createTempDirectory("folder_cache_test").toFile()
        try {
            val backend = MockMediaBackend()
            val compressor = FakeCompressionEngine()
            val manager = FolderMediaCacheManager(
                backend = backend,
                compressor = compressor,
                workRootDir = workRoot,
                ioDispatcher = Dispatchers.IO
            )

            // Seed crypt remote folder with colliding stems (photo.jpg & photo.png), a video, and a non-media doc
            backend.putDir("gdrive_crypt", "Vacation")
            backend.putFile("gdrive_crypt", "Vacation/photo.jpg", ByteArray(10_000) { 1 }, modTimeMillis = 5_000L)
            backend.putFile("gdrive_crypt", "Vacation/photo.png", ByteArray(8_000) { 2 }, modTimeMillis = 5_000L)
            backend.putFile("gdrive_crypt", "Vacation/clip.mp4", ByteArray(20_000) { 3 }, modTimeMillis = 5_000L)
            backend.putFile("gdrive_crypt", "Vacation/notes.txt", "ignore me".toByteArray(), modTimeMillis = 5_000L)

            val cfg = MediaCacheConfig(
                enabled = true, locations = ONLINE,
                imageAlgorithm = ImageCompressionAlgorithm.WEBP_LOSSY,
                imageQualityPercent = 60,
                videoAlgorithm = VideoCompressionAlgorithm.H264_AVC,
                videoQualityPercent = 50,
                maxVideoSourceSizeMb = 100
            )

            // 1. Initial sync creates .img/, compresses both images (no collision!) + video + poster + manifest
            val initialEntries = backend.list("gdrive_crypt", "Vacation")
            val status1 = manager.syncFolder("gdrive_crypt", "Vacation", initialEntries, cfg)
            assertEquals(3, status1.cachedItemCount)
            assertTrue(status1.savedBytes > 0L)
            assertEquals(2, compressor.imageCompressCount.get())
            assertEquals(1, compressor.videoCompressCount.get())
            assertEquals(1, compressor.posterExtractCount.get())

            val imgFiles1 = backend.list("gdrive_crypt", "Vacation/.img").map { it.name }.toSet()
            assertTrue(".manifest.json" in imgFiles1)
            assertTrue("photo.jpg.webp" in imgFiles1)
            assertTrue("photo.png.webp" in imgFiles1)
            assertTrue("clip.mp4.mp4" in imgFiles1)
            assertTrue("clip.mp4.poster.webp" in imgFiles1)

            // 2. Re-opening with <= 2s modTime jitter triggers ZERO re-compressions
            backend.modTimes["gdrive_crypt::Vacation/photo.jpg"] = 6_500L // +1.5s within 2s tolerance
            val status2 = manager.syncFolder("gdrive_crypt", "Vacation", backend.list("gdrive_crypt", "Vacation"), cfg)
            assertEquals(3, status2.cachedItemCount)
            assertEquals(2, compressor.imageCompressCount.get())
            assertEquals(1, compressor.videoCompressCount.get())

            // 3. Modify photo.jpg (size change), add new.jpg, delete photo.png -> incremental diff + orphan GC
            backend.putFile("gdrive_crypt", "Vacation/photo.jpg", ByteArray(12_000) { 9 }, modTimeMillis = 15_000L)
            backend.putFile("gdrive_crypt", "Vacation/new.jpg", ByteArray(6_000) { 4 }, modTimeMillis = 15_000L)
            backend.delete("gdrive_crypt", "Vacation/photo.png", isDir = false)

            val status3 = manager.syncFolder("gdrive_crypt", "Vacation", backend.list("gdrive_crypt", "Vacation"), cfg)
            assertEquals(3, status3.cachedItemCount)
            // Only photo.jpg (modified) + new.jpg (added) compressed -> total 2 + 2 = 4; clip.mp4 untouched!
            assertEquals(4, compressor.imageCompressCount.get())
            assertEquals(1, compressor.videoCompressCount.get())
            val imgFiles3 = backend.list("gdrive_crypt", "Vacation/.img").map { it.name }.toSet()
            assertFalse("Deleted photo.png orphan should be removed", "photo.png.webp" in imgFiles3)
            assertTrue("new.jpg.webp" in imgFiles3)

            // 4. Other settings keep the copies that are there
            val jpegCfg = cfg.copy(
                imageAlgorithm = ImageCompressionAlgorithm.JPEG,
                imageQualityPercent = 40
            )
            manager.syncFolder("gdrive_crypt", "Vacation", backend.list("gdrive_crypt", "Vacation"), jpegCfg)
            assertEquals(4, compressor.imageCompressCount.get())
            assertEquals(imgFiles3, backend.list("gdrive_crypt", "Vacation/.img").map { it.name }.toSet())

            // 5. Removing all remaining images & videos automatically cleans up the empty .img folder
            backend.delete("gdrive_crypt", "Vacation/photo.jpg", false)
            backend.delete("gdrive_crypt", "Vacation/new.jpg", false)
            backend.delete("gdrive_crypt", "Vacation/clip.mp4", false)
            val status5 = manager.syncFolder("gdrive_crypt", "Vacation", backend.list("gdrive_crypt", "Vacation"), jpegCfg)
            assertEquals(0, status5.cachedItemCount)
            assertFalse(backend.list("gdrive_crypt", "Vacation").any { it.name == ".img" })
        } finally {
            workRoot.deleteRecursively()
        }
    }

    @Test
    fun nonMediaFoldersAndInsideImgPathNeverCreateCacheFolder() = runBlocking {
        val workRoot = Files.createTempDirectory("folder_cache_guards").toFile()
        try {
            val backend = MockMediaBackend()
            val compressor = FakeCompressionEngine()
            val manager = FolderMediaCacheManager(backend, compressor, workRoot, ioDispatcher = Dispatchers.IO)

            backend.putDir("cloud", "Docs")
            backend.putFile("cloud", "Docs/readme.txt", "hello".toByteArray())
            backend.putDir("cloud", "Photos/.img")
            backend.putFile("cloud", "Photos/.img/nested.jpg", ByteArray(1024))

            val cfg = MediaCacheConfig(enabled = true, locations = ONLINE)
            manager.syncFolder("cloud", "Docs", backend.list("cloud", "Docs"), cfg)
            assertFalse(backend.list("cloud", "Docs").any { it.name == ".img" })

            // Opening .img itself must NEVER create .img/.img
            manager.syncFolder("cloud", "Photos/.img", backend.list("cloud", "Photos/.img"), cfg)
            assertFalse(backend.list("cloud", "Photos/.img").any { it.name == ".img" })
            assertEquals(0, compressor.imageCompressCount.get())
        } finally {
            workRoot.deleteRecursively()
        }
    }

    @Test
    fun oversizedVideoUsesHttpRangeStreamPosterWithoutFullDownloadAndGridLoadsPoster() = runBlocking {
        val workRoot = Files.createTempDirectory("folder_cache_video_stream").toFile()
        try {
            val backend = MockMediaBackend()
            val compressor = FakeCompressionEngine()
            val manager = FolderMediaCacheManager(backend, compressor, workRoot, ioDispatcher = Dispatchers.IO)

            // 50 KB simulated movie with maxVideoSourceSizeMb = 0? No, set cap = 1 MB and fake entry size = 500 MB!
            backend.putDir("s3-custom", "Movies")
            backend.putFile("s3-custom", "Movies/feature.mp4", ByteArray(1024))
            val hugeVideoEntry = FileEntry(
                name = "feature.mp4",
                path = "Movies/feature.mp4",
                size = 500L * 1024L * 1024L, // 500 MB > 100 MB cap
                mimeType = "video/mp4",
                modTimeMillis = 9_000L
            )

            val cfg = MediaCacheConfig(
                enabled = true, locations = ONLINE,
                videoAlgorithm = VideoCompressionAlgorithm.H265_HEVC,
                maxVideoSourceSizeMb = 100
            )

            val status = manager.syncFolder("s3-custom", "Movies", listOf(hugeVideoEntry), cfg)
            assertEquals(1, status.cachedItemCount)
            // Must NOT download full 500 MB video or transcode it; must use HTTP stream for poster only!
            assertEquals(0, compressor.videoCompressCount.get())
            assertEquals(1, compressor.posterExtractCount.get())
            assertEquals(listOf(true), compressor.lastPosterUsedHttp)
            assertTrue(backend.downloadCalls.isEmpty())
            assertEquals(listOf("s3-custom:Movies/feature.mp4"), backend.streamRegistered)
            assertEquals(1, backend.streamRevoked.size)

            // Verify Grid View ThumbnailCacheCore loads the cached video poster directly from .img/
            val posterRelPath = manager.getCachedThumbnailPath("s3-custom", "Movies", "feature.mp4")
            assertEquals("Movies/.img/feature.mp4.poster.webp", posterRelPath)

            val thumbCache = ThumbnailCacheCore(
                backend = backend,
                cacheRootDir = workRoot,
                ioDispatcher = Dispatchers.IO,
                decoder = { f, _ -> f.readText() },
                encoder = { s, f -> f.writeText(s); true },
                sizeOfKb = { 8 }
            )
            val thumb = thumbCache.loadThumbnail("s3-custom", hugeVideoEntry, 400, cachedRemotePath = posterRelPath)
            assertNotNull(thumb)
            assertTrue(thumb!!.startsWith("POSTER:"))
            assertEquals(listOf("s3-custom:Movies/.img/feature.mp4.poster.webp"), backend.downloadCalls)
        } finally {
            workRoot.deleteRecursively()
        }
    }

    /** Errors with "403" in them used to make the whole storage count as read-only. */
    @Test
    fun passingErrorsAndOneClosedFolderDoNotMakeAStorageReadOnly() = runBlocking {
        val workRoot = Files.createTempDirectory("folder_cache_refused").toFile()
        try {
            val backend = MockMediaBackend()
            val manager = FolderMediaCacheManager(backend, FakeCompressionEngine(), workRoot, ioDispatcher = Dispatchers.IO)
            for (path in listOf("busy/a.jpg", "slow/IMG_20240403.jpg", "shared/b.jpg", "mine/c.jpg")) {
                backend.putDir("cloud", path.substringBefore('/'))
                backend.putFile("cloud", path, ByteArray(2048))
            }
            backend.uploadErrors = mapOf(
                "busy/" to "googleapi: Error 403: User Rate Limit Exceeded., userRateLimitExceeded",
                "slow/" to "slow/.img/IMG_20240403.jpg.webp: i/o timeout",
                "shared/" to "googleapi: Error 403: The user does not have sufficient permissions for this file."
            )
            suspend fun sync(folder: String) =
                manager.syncFolder("cloud", folder, backend.list("cloud", folder), MediaCacheConfig(enabled = true, locations = ONLINE))
            for (folder in listOf("busy", "slow")) {
                val status = sync(folder)
                assertNull(folder, status.refusal)
                assertNotNull(folder, status.lastError)
            }
            assertEquals(WriteRefusal.NOT_ALLOWED, sync("shared").refusal)
            // Nothing is downloaded for it again, and the other folders go on.
            val before = backend.downloadCalls.size
            assertEquals(WriteRefusal.NOT_ALLOWED, sync("shared").refusal)
            assertEquals(before, backend.downloadCalls.size)
            val mine = sync("mine")
            assertNull(mine.refusal)
            assertEquals(1, mine.cachedItemCount)
            // The storage answers again.
            backend.uploadErrors = emptyMap()
            for (folder in listOf("busy", "slow")) assertEquals(folder, 1, sync(folder).cachedItemCount)
        } finally {
            workRoot.deleteRecursively()
        }
    }

    @Test
    fun readOnlyRemoteIsSkippedGracefullyAndClearFolderCacheRemovesImgDir() = runBlocking {
        val workRoot = Files.createTempDirectory("folder_cache_readonly").toFile()
        try {
            val backend = MockMediaBackend(readOnlyRemote = "public-http")
            val compressor = FakeCompressionEngine()
            val manager = FolderMediaCacheManager(backend, compressor, workRoot, ioDispatcher = Dispatchers.IO)

            backend.putFile("public-http", "pic.jpg", ByteArray(2048))
            val cfg = MediaCacheConfig(enabled = true, locations = ONLINE)
            val status1 = manager.syncFolder("public-http", "", backend.list("public-http", ""), cfg)
            assertEquals(WriteRefusal.NOT_ALLOWED, status1.refusal)
            assertEquals(0, compressor.imageCompressCount.get())

            // Second sync skips immediately without hammering remote
            val status2 = manager.syncFolder("public-http", "", backend.list("public-http", ""), cfg)
            assertEquals(WriteRefusal.NOT_ALLOWED, status2.refusal)

            // Clear folder cache on a writable remote removes .img cleanly
            backend.putDir("cloud", "Gallery")
            backend.putFile("cloud", "Gallery/a.jpg", ByteArray(4096))
            manager.syncFolder("cloud", "Gallery", backend.list("cloud", "Gallery"), cfg)
            assertNotNull(manager.getCachedEntry("cloud", "Gallery", "a.jpg"))

            assertTrue(manager.clearFolderCache("cloud", "Gallery"))
            assertNull(manager.getCachedEntry("cloud", "Gallery", "a.jpg"))
            assertFalse(backend.list("cloud", "Gallery").any { it.name == ".img" })
        } finally {
            workRoot.deleteRecursively()
        }
    }

    @Test
    fun filesOnThisDeviceAreNeverCachedAndTheirOldCopiesAreIgnored() = runBlocking {
        val workRoot = Files.createTempDirectory("folder_cache_local_test").toFile()
        try {
            val media = MockMediaBackend()
            val backend = object : RcloneBackend by media {
                override suspend fun listRemotes() = listOf(
                    RemoteInfo("local", "alias", isLocalStorage = true),
                    RemoteInfo("sneaky", "crypt", isLocalStorage = true),
                    RemoteInfo("cloud", "s3")
                )
            }
            val compressor = FakeCompressionEngine()
            val manager = FolderMediaCacheManager(backend, compressor, workRoot, ioDispatcher = Dispatchers.IO)
            val cfg = MediaCacheConfig(
                enabled = true, locations = listOf(CacheLocation("local"), CacheLocation("sneaky"), CacheLocation("cloud"))
            )
            for (config in listOf(cfg)) {
                for (remote in listOf("local", "sneaky")) {
                    media.putDir(remote, "Album")
                    media.putFile(remote, "Album/a.jpg", ByteArray(4096))
                    val entries = media.list(remote, "Album")
                    manager.syncFolder(remote, "Album", entries, config, forceRetryReadOnly = true)
                    assertNull(manager.cacheSingleImageIfNeeded(remote, "Album", entries.single(), config))
                    assertEquals(listOf("a.jpg"), media.list(remote, "Album").map { it.name })
                }
            }
            assertEquals(0, compressor.imageCompressCount.get())

            // Copies made by an older version are not used
            media.putDir("local", "Album/.img")
            media.putFile(
                "local", "Album/.img/.manifest.json",
                """{"entries":{"a.jpg":{"source_name":"a.jpg","source_size":4096,"source_mod_time_millis":0,"media_kind":"IMAGE"}}}"""
                    .toByteArray()
            )
            val old = manager.loadExistingManifestFast("local", "Album", media.list("local", "Album"))
            assertTrue(old.entries.isEmpty())

            media.putDir("cloud", "Album")
            media.putFile("cloud", "Album/a.jpg", ByteArray(4096))
            manager.syncFolder("cloud", "Album", media.list("cloud", "Album"), cfg)
            assertNotNull(manager.getCachedEntry("cloud", "Album", "a.jpg"))
        } finally {
            workRoot.deleteRecursively()
        }
    }

    @Test
    fun placesCoverWholeRemotesOrFolders() {
        assertFalse("has to be asked for", MediaCacheConfig(enabled = true).caches("cloud", ""))
        val everywhere = MediaCacheConfig(enabled = true, locations = ONLINE + CacheLocation("local"))
        assertTrue(everywhere.caches("cloud", "") && everywhere.caches("cloud", "a/b"))
        assertFalse(everywhere.caches("local", "") || everywhere.copy(enabled = false).caches("cloud", ""))

        val chosen = MediaCacheConfig(
            enabled = true,
            locations = listOf(
                CacheLocation("photos"), CacheLocation("cloud", "/Albums/2025/"),
                CacheLocation("cloud", "Albums/2025"), CacheLocation("local", "DCIM")
            )
        ).normalized()
        assertEquals(listOf(CacheLocation("photos"), CacheLocation("cloud", "Albums/2025")), chosen.locations)
        assertTrue(chosen.caches("photos", "x/y") && chosen.caches("cloud", "Albums/2025/May"))
        assertFalse(chosen.caches("cloud", "Albums") || chosen.caches("cloud", "Albums/2025-old"))
        assertFalse(chosen.caches("local", "DCIM") || chosen.caches("other", ""))

        // Older versions cached every online remote when nothing was chosen.
        val json = kotlinx.serialization.json.Json { ignoreUnknownKeys = true }
        fun old(places: String) = json.decodeFromString<MediaCacheConfig>("""{"enabled":true,"allRemotes":true,"locations":[$places]}""")
        assertFalse(old("").caches("cloud", "Albums"))
        old("""{"remote":"cloud","path":"Albums"}""").run {
            assertTrue(caches("cloud", "Albums/2025"))
            assertFalse(caches("cloud", ""))
        }

        val place = CacheLocation("cloud", "Albums/2025")
        fun moved(from: String, to: String) = place.afterMove(CacheLocation("cloud", from), CacheLocation("drive", to))
        assertEquals(CacheLocation("drive", "Old/2025"), moved("Albums", "Old"))
        assertEquals(CacheLocation("drive", "2026"), moved("Albums/2025/", "2026"))
        assertEquals(listOf(place, place, place), listOf(moved("Album", "x"), moved("Albums/2025/May", "x"), moved("", "x")))
    }

    @Test
    fun schedulerCachesOnlyTheChosenFolderBelowTheOpenOne() = runBlocking {
        val workRoot = Files.createTempDirectory("folder_cache_places_test").toFile()
        try {
            val backend = MockMediaBackend()
            for (dir in listOf("yes", "yes/sub", "no")) backend.putDir("cloud", dir)
            for (file in listOf("top.jpg", "yes/a.jpg", "yes/sub/b.jpg", "no/c.jpg")) {
                backend.putFile("cloud", file, ByteArray(4096))
            }
            val manager = FolderMediaCacheManager(backend, FakeCompressionEngine(), workRoot, ioDispatcher = Dispatchers.IO)
            val scheduler = manager.backgroundScheduler
            val cfg = MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("cloud", "yes")))
            suspend fun waitFor(folder: String, file: String) {
                val deadline = System.currentTimeMillis() + 5000L
                while (manager.getCachedEntry("cloud", folder, file) == null) {
                    assertTrue("$folder/$file was not cached", System.currentTimeMillis() < deadline)
                    delay(20)
                }
            }
            val root = backend.list("cloud", "")
            scheduler.updateConfig(cfg)
            scheduler.openFolder("cloud", "", root)
            waitFor("yes", "a.jpg")
            waitFor("yes/sub", "b.jpg")
            assertNull(manager.getCachedEntry("cloud", "", "top.jpg"))
            assertNull(manager.getCachedEntry("cloud", "no", "c.jpg"))

            scheduler.updateConfig(cfg.copy(locations = ONLINE))
            scheduler.openFolder("cloud", "", root)
            waitFor("", "top.jpg")
            waitFor("no", "c.jpg")
            scheduler.shutdown()
        } finally {
            workRoot.deleteRecursively()
        }
    }

    @Test
    fun videoBitrateAndResolutionScalingHelpers() {
        val h264Bitrate = AndroidMediaCompressor.computeTargetVideoBitrate(8_000_000, 50, isHevc = false)
        val hevcBitrate = AndroidMediaCompressor.computeTargetVideoBitrate(8_000_000, 50, isHevc = true)
        assertEquals(4_000_000, h264Bitrate)
        assertTrue(hevcBitrate < h264Bitrate)

        // Never upscales videos already smaller than maxShortSide
        assertNull(AndroidMediaCompressor.computeTargetHeight(1280, 720, 720))
        // Caps 1080p landscape (1920x1080 -> height 720) & portrait (1080x1920 -> 720x1280 -> height 1280)
        assertEquals(720, AndroidMediaCompressor.computeTargetHeight(1920, 1080, 720))
        assertEquals(1280, AndroidMediaCompressor.computeTargetHeight(1080, 1920, 720))
    }

    @Test
    fun prioritySchedulerPreemptsForOpenFolderResumesVisitedAndCrawlsSubfolders() = runBlocking {
        val workRoot = Files.createTempDirectory("priority_scheduler_test").toFile()
        try {
            val backend = MockMediaBackend()
            val sawFirstSlow = java.util.concurrent.atomic.AtomicBoolean(false)
            val firstStarted = kotlinx.coroutines.CompletableDeferred<Unit>()
            val slowCompressor = object : MediaCompressionEngine {
                override suspend fun compressImage(
                    sourceFile: File,
                    destFile: File,
                    algorithm: ImageCompressionAlgorithm,
                    qualityPercent: Int,
                    maxDimensionPx: Int
                ): CompressedOutput {
                    if (sourceFile.length() == 4000L) {
                        if (sawFirstSlow.compareAndSet(false, true)) {
                            firstStarted.complete(Unit)
                            delay(60)
                        } else {
                            delay(15)
                        }
                    }
                    destFile.parentFile?.mkdirs()
                    destFile.writeBytes(byteArrayOf(1, 2, 3))
                    return CompressedOutput(destFile, 3L, algorithm.mimeType)
                }

                override suspend fun compressVideo(
                    sourceFile: File,
                    destFile: File,
                    algorithm: VideoCompressionAlgorithm,
                    qualityPercent: Int,
                    maxWidthPx: Int
                ): CompressedOutput {
                    destFile.parentFile?.mkdirs()
                    destFile.writeBytes(byteArrayOf(4, 5))
                    return CompressedOutput(destFile, 2L, algorithm.mimeType)
                }

                override suspend fun extractVideoPoster(
                    sourceFileOrUrl: String,
                    isHttpUrl: Boolean,
                    destFile: File,
                    imageAlgorithm: ImageCompressionAlgorithm,
                    qualityPercent: Int,
                    maxDimensionPx: Int
                ): CompressedOutput? = null
            }

            backend.putDir("cloud", "album_slow")
            backend.putFile("cloud", "album_slow/slow_1.jpg", ByteArray(4000))
            backend.putFile("cloud", "album_slow/slow_2.jpg", ByteArray(4000))
            backend.putFile("cloud", "album_slow/slow_3.jpg", ByteArray(4000))
            backend.putDir("cloud", "album_slow/nested")
            backend.putFile("cloud", "album_slow/nested/deep.png", ByteArray(3000))
            backend.putDir("cloud", "album_slow/.git")
            backend.putFile("cloud", "album_slow/.git/ignored.png", ByteArray(2000))
            backend.putDir("cloud", "album_slow/node_modules")
            backend.putFile("cloud", "album_slow/node_modules/ignored.png", ByteArray(2000))

            backend.putDir("cloud", "album_priority")
            backend.putFile("cloud", "album_priority/fast_1.jpg", ByteArray(2000))
            backend.putFile("cloud", "album_priority/fast_2.jpg", ByteArray(2000))

            val manager = FolderMediaCacheManager(backend, slowCompressor, workRoot, ioDispatcher = Dispatchers.IO)
            val completionOrder = java.util.Collections.synchronizedList(mutableListOf<String>())
            val cfg = MediaCacheConfig(enabled = true, locations = ONLINE, backgroundCrawlEnabled = true, parallelJobs = 1)
            manager.backgroundScheduler.updateConfig(cfg)

            val collectJob = launch(Dispatchers.Default) {
                manager.backgroundScheduler.folderStatusUpdates.collect { (_, path, st) ->
                    val expected = when (path) {
                        "album_priority" -> 2
                        "album_slow" -> 3
                        "album_slow/nested" -> 1
                        else -> null
                    }
                    if (expected != null && !st.isSyncing && st.cachedItemCount == expected && path !in completionOrder) {
                        completionOrder += path
                    }
                }
            }

            try {
                manager.backgroundScheduler.openFolder("cloud", "album_slow", backend.list("cloud", "album_slow"))
                firstStarted.await()
                manager.backgroundScheduler.openFolder("cloud", "album_priority", backend.list("cloud", "album_priority"))

                val startMs = System.currentTimeMillis()
                while (completionOrder.size < 3 && System.currentTimeMillis() - startMs < 5_000L) {
                    delay(25)
                }

                assertEquals(
                    "Currently open folder must finish FIRST ahead of preempted folder: $completionOrder",
                    "album_priority",
                    completionOrder.firstOrNull()
                )
                assertTrue("Preempted visited folder must auto-resume: $completionOrder", "album_slow" in completionOrder)
                assertTrue("Nested subfolder must be crawled & cached: $completionOrder", "album_slow/nested" in completionOrder)
                assertFalse(backend.list("cloud", "album_slow/.git").any { it.name == ".img" })
                assertFalse(backend.list("cloud", "album_slow/node_modules").any { it.name == ".img" })
            } finally {
                collectJob.cancel()
                manager.backgroundScheduler.shutdown()
            }
        } finally {
            workRoot.deleteRecursively()
        }
    }

    @Test
    fun turningOnCachingPreservesExistingImgAndOnDemandSingleImageIsReused() = runBlocking {
        val workRoot = Files.createTempDirectory("img_incremental_test").toFile()
        try {
            val backend = MockMediaBackend()
            val compressCalls = AtomicInteger(0)
            val countingCompressor = object : MediaCompressionEngine {
                override suspend fun compressImage(
                    sourceFile: File,
                    destFile: File,
                    algorithm: ImageCompressionAlgorithm,
                    qualityPercent: Int,
                    maxDimensionPx: Int
                ): CompressedOutput {
                    compressCalls.incrementAndGet()
                    val payload = "img-${sourceFile.length()}".toByteArray()
                    destFile.parentFile?.mkdirs()
                    destFile.writeBytes(payload)
                    return CompressedOutput(destFile, payload.size.toLong(), algorithm.mimeType)
                }

                override suspend fun compressVideo(
                    sourceFile: File,
                    destFile: File,
                    algorithm: VideoCompressionAlgorithm,
                    qualityPercent: Int,
                    maxWidthPx: Int
                ) = CompressedOutput(destFile, 1L, "video/mp4")

                override suspend fun extractVideoPoster(
                    sourceFileOrUrl: String,
                    isHttpUrl: Boolean,
                    destFile: File,
                    imageAlgorithm: ImageCompressionAlgorithm,
                    qualityPercent: Int,
                    maxDimensionPx: Int
                ): CompressedOutput? = null
            }

            backend.putDir("cloud", "gallery")
            backend.putFile("cloud", "gallery/a.jpg", ByteArray(1000), modTimeMillis = 1_700_000_000_000L)
            backend.putFile("cloud", "gallery/b.jpg", ByteArray(1200), modTimeMillis = 1_700_000_000_000L)

            val cfg = MediaCacheConfig(enabled = true, locations = ONLINE)
            val manager = FolderMediaCacheManager(backend, countingCompressor, workRoot, ioDispatcher = Dispatchers.IO)

            // 1. On-demand single image cache (e.g. from image viewer strip) caches only `a.jpg`.
            val aEntry = backend.list("cloud", "gallery").first { it.name == "a.jpg" }
            val cachedA = manager.cacheSingleImageIfNeeded("cloud", "gallery", aEntry, cfg)
            assertNotNull(cachedA)
            assertEquals(1, compressCalls.get())

            // 2. Now run full folder sync with a STALE entries snapshot lacking `.img` (same as toggling caching ON without reload):
            // `a.jpg` MUST be reused (0 extra encode for `a.jpg`), only `b.jpg` gets compressed!
            val staleSnapshot = backend.list("cloud", "gallery").filter { it.name != ".img" }
            manager.syncFolder("cloud", "gallery", staleSnapshot, cfg)
            assertEquals(2, compressCalls.get())

            // 3. Re-enabling / syncing again on a fresh FolderMediaCacheManager with stale snapshot MUST do ZERO compressions!
            val freshManager = FolderMediaCacheManager(backend, countingCompressor, workRoot, ioDispatcher = Dispatchers.IO)
            val finalStatus = freshManager.syncFolder("cloud", "gallery", staleSnapshot, cfg)
            assertEquals(2, finalStatus.cachedItemCount)
            assertEquals(0, finalStatus.processedCount)
            assertEquals(2, compressCalls.get())
        } finally {
            workRoot.deleteRecursively()
        }
    }

    /** Lets two clients work at the same speed. */
    private class Meeting {
        private var first: CompletableDeferred<Unit>? = null

        suspend fun await() {
            val mine = synchronized(this) {
                first?.also { it.complete(Unit); first = null } ?: CompletableDeferred<Unit>().also { first = it }
            }
            withTimeoutOrNull(500) { mine.await() }
            synchronized(this) { if (first === mine) first = null }
        }
    }

    /** Takes a while for every picture and counts how many run at once. */
    private class SlowEngine(private val millis: Long, private val meeting: Meeting? = null) : MediaCompressionEngine {
        val running = AtomicInteger(0)
        val most = AtomicInteger(0)
        val calls = AtomicInteger(0)

        override suspend fun compressImage(
            sourceFile: File,
            destFile: File,
            algorithm: ImageCompressionAlgorithm,
            qualityPercent: Int,
            maxDimensionPx: Int
        ): CompressedOutput {
            calls.incrementAndGet()
            val now = running.incrementAndGet()
            most.updateAndGet { maxOf(it, now) }
            delay(millis)
            meeting?.await()
            running.decrementAndGet()
            destFile.writeText("copy")
            return CompressedOutput(destFile, 4, algorithm.mimeType)
        }

        override suspend fun compressVideo(
            sourceFile: File,
            destFile: File,
            algorithm: VideoCompressionAlgorithm,
            qualityPercent: Int,
            maxWidthPx: Int
        ): CompressedOutput = throw IllegalStateException("no videos here")

        override suspend fun extractVideoPoster(
            sourceFileOrUrl: String,
            isHttpUrl: Boolean,
            destFile: File,
            imageAlgorithm: ImageCompressionAlgorithm,
            qualityPercent: Int,
            maxDimensionPx: Int
        ): CompressedOutput? = null
    }

    /** A scheduler over a fake remote with [files], pictures all of them. */
    private class CacheRig(
        files: List<String>,
        millis: Long,
        config: MediaCacheConfig,
        val backend: MockMediaBackend = MockMediaBackend()
    ) {
        val engine = SlowEngine(millis)
        val workRoot = Files.createTempDirectory("cache_rig").toFile()
        val storage = File(workRoot, "storage")
        val manager = FolderMediaCacheManager(backend, engine, workRoot, storage, Dispatchers.IO)
        val scheduler = manager.backgroundScheduler

        init {
            for (file in files) {
                val folders = file.split('/').dropLast(1).runningReduce { path, name -> "$path/$name" }
                for (folder in folders) backend.putDir("cloud", folder)
                backend.putFile("cloud", file, ByteArray(4000), modTimeMillis = 5_000L)
            }
            scheduler.updateConfig(config)
        }

        val paths get() = backend.paths("cloud")

        /** Opens the app again: a new manager without memory, on the same storage and phone. */
        suspend fun conversionsAfterRestart(folder: String, retry: Boolean = false): Int {
            val before = engine.calls.get()
            val entries = backend.unreachable.let { failing ->
                backend.unreachable = null
                backend.list("cloud", folder).also { backend.unreachable = failing }
            }
            FolderMediaCacheManager(backend, engine, workRoot, ioDispatcher = Dispatchers.IO)
                .syncFolder("cloud", folder, entries, MediaCacheConfig(enabled = true, locations = ONLINE), retry)
            return engine.calls.get() - before
        }

        fun copies(folder: String) = paths.count { it.startsWith("$folder/.img/") && it.endsWith(".webp") }

        /** Uploads a file from this device, the way the app does it. */
        suspend fun upload(name: String, path: String, size: Int = 900, temporary: Boolean = false): File {
            val file = File(workRoot, name).apply { writeBytes(ByteArray(size)) }
            backend.uploadLocal(file.absolutePath, "cloud", path)
            scheduler.addUploaded("cloud", path, file, temporary, isNew = true)
            return file
        }

        val keptFiles get() = File(workRoot, "media_cache_work").list().orEmpty().toList()

        fun setDates(millis: Long) {
            for (path in paths.filter { ".img" !in it }) backend.modTimes["cloud::$path"] = millis
        }

        suspend fun open(folder: String) = scheduler.openFolder("cloud", folder, backend.list("cloud", folder))

        suspend fun waitFor(what: String, done: () -> Boolean) {
            val deadline = System.currentTimeMillis() + 5000L
            while (!done()) {
                assertTrue("Waited too long: $what, ${scheduler.backgroundStatus.value}, $paths", System.currentTimeMillis() < deadline)
                delay(10)
            }
        }

        suspend fun waitUntilIdle() = waitFor("idle") {
            scheduler.backgroundStatus.value.let { !it.isRunning && it.totalFiles > 0 }
        }

        fun close() {
            scheduler.shutdown()
            workRoot.deleteRecursively()
        }
    }

    private fun withRig(
        files: List<String>,
        millis: Long,
        config: MediaCacheConfig = MediaCacheConfig(enabled = true, locations = ONLINE),
        test: suspend CacheRig.() -> Unit
    ) = runBlocking {
        val rig = CacheRig(files, millis, config)
        try {
            rig.test()
        } finally {
            rig.close()
        }
    }

    private fun numbered(folder: String, count: Int) = List(count) { "$folder/$it.jpg" }

    @Test
    fun movingAFolderPausesCachingAndNeverBringsTheFolderBack() =
        withRig(numbered("trip", 6) + numbered("trip/day 1", 4) + numbered("other", 3), 80) {
            open("trip")
            waitFor("first copy") { paths.any { it.startsWith("trip/.img/") } }
            waitFor("work in flight") { engine.running.get() > 0 }

            scheduler.duringFileOperation(listOf("cloud" to "trip", "cloud" to "old/trip")) {
                val before = paths
                // Even a slow move sees no writes, and the viewer can't write either.
                // A copy that was just written may not be known to the manager yet, so the storage decides.
                val entry = backend.list("cloud", "trip")
                    .first { file -> !file.isDir && before.none { it.startsWith("trip/.img/${file.name}") } }
                assertNull(manager.cacheSingleImageIfNeeded("cloud", "trip", entry, MediaCacheConfig(enabled = true, locations = ONLINE)))
                open("other")
                delay(250)
                assertEquals(before, paths)
                assertEquals(CachePause.FILE_OPERATION, scheduler.backgroundStatus.value.paused)
                backend.moveFolder("cloud", "trip", "old/trip")
            }
            waitUntilIdle()
            delay(250)
            assertTrue("$paths", paths.none { it == "trip" || it.startsWith("trip/") })
            assertTrue("other/.img/.manifest.json" in paths)

            // At its new place the folder is completed.
            open("old/trip")
            waitFor("copies at the new place") {
                paths.count { it.startsWith("old/trip/") && it.endsWith(".webp") } == 10
            }
        }

    @Test
    fun aFolderMovedByAnotherAppIsNotRecreated() = withRig(numbered("trip", 3), 120) {
        open("trip")
        waitFor("work in flight") { engine.running.get() > 0 }
        backend.moveFolder("cloud", "trip", "elsewhere")
        waitUntilIdle()
        assertTrue("$paths", paths.none { it.startsWith("trip") })
    }

    @Test
    fun copiesMadeWithOtherSettingsStayUntilARefreshOfAllSubfolders() =
        withRig(numbered("a", 2) + numbered("a/b", 2) + numbered("a/b/c", 1), 1) {
            open("a")
            waitUntilIdle()
            assertEquals(5, engine.calls.get())
            val first = paths

            // Another client with other settings finds the copies, even without the manifest.
            val jpeg = MediaCacheConfig(
                enabled = true, locations = ONLINE, imageAlgorithm = ImageCompressionAlgorithm.JPEG, imageQualityPercent = 30
            )
            backend.delete("cloud", "a/.img/.manifest.json", isDir = false)
            val otherRoot = Files.createTempDirectory("other_client").toFile()
            val other = FolderMediaCacheManager(backend, engine, otherRoot, ioDispatcher = Dispatchers.IO)
            for (folder in listOf("a", "a/b", "a/b/c")) {
                val status = other.syncFolder("cloud", folder, backend.list("cloud", folder), jpeg)
                assertTrue("$folder: $status", status.cachedItemCount > 0 && status.totalToProcess == 0)
            }
            otherRoot.deleteRecursively()
            assertEquals(5, engine.calls.get())
            assertEquals("nothing is deleted or added", first, paths)

            // Refreshing makes everything again, in all levels, and removes the old format.
            // Copies from the same millisecond would count as new.
            delay(5)
            scheduler.updateConfig(jpeg)
            scheduler.refreshFolder("cloud", "a")
            waitFor("refresh") { paths.count { it.endsWith(".jpg.jpg") } == 5 }
            waitUntilIdle()
            assertEquals(10, engine.calls.get())
            assertTrue("$paths", paths.none { it.endsWith(".webp") })

            // Opening the folder again leaves the new copies alone.
            open("a")
            delay(200)
            assertEquals(10, engine.calls.get())
        }

    @Test
    fun convertsSeveralFilesAtOnceAndCountsAllFoldersTogether() {
        withRig(numbered("a", 9) + numbered("a/b", 5) + numbered("a/c", 4), 25) {
            open("a")
            waitFor("start") { engine.calls.get() > 0 }
            assertEquals("Making previews", scheduler.backgroundStatus.value.label)
            waitFor("other folders") { scheduler.backgroundStatus.value.elsewhere }
            assertTrue(scheduler.backgroundStatus.value.processedFiles >= 9)
            waitUntilIdle()
            assertEquals("the default", 3, engine.most.get())
            val status = scheduler.backgroundStatus.value
            assertEquals(18 to 18, status.processedFiles to status.totalFiles)
            assertEquals("18 of 18 files", status.summary)
        }
        withRig(numbered("a", 5), 20, MediaCacheConfig(enabled = true, locations = ONLINE, parallelJobs = 1)) {
            open("a")
            waitUntilIdle()
            assertEquals(1, engine.most.get())
        }
    }

    @Test
    fun transfersAndVideosPauseTheWorkAndItContinuesAfterwards() = withRig(numbered("a", 12), 20) {
        scheduler.setPaused(CachePause.TRANSFER, true)
        open("a")
        delay(100)
        assertEquals(0, engine.calls.get())
        scheduler.setPaused(CachePause.TRANSFER, false)
        waitFor("start") { engine.calls.get() > 0 }

        scheduler.setPaused(CachePause.PLAYBACK, true)
        waitFor("files in work to end") { engine.running.get() == 0 }
        delay(100)
        assertTrue(engine.calls.get() < 12)
        assertEquals(CachePause.PLAYBACK, scheduler.backgroundStatus.value.paused)
        scheduler.setPaused(CachePause.PLAYBACK, false)
        waitUntilIdle()
        assertEquals("nothing is converted twice", 12, engine.calls.get())
        assertEquals(12, scheduler.backgroundStatus.value.totalFiles)
    }

    @Test
    fun copiesStayWhenAnotherConnectionReportsOtherDates() = withRig(numbered("a", 4), 1) {
        open("a")
        waitUntilIdle()
        // The upload date, a date in another time zone, and none at all.
        for (date in listOf(1_650_000_000_000L, 7_205_000L, 0L)) {
            setDates(date)
            assertEquals("date $date", 0, conversionsAfterRestart("a"))
        }
        // Files that were changed after their copy was made get a new one.
        setDates(System.currentTimeMillis() + 60_000)
        assertEquals(4, conversionsAfterRestart("a"))
    }

    @Test
    fun aFailedLookupDoesNotCountAsAnEmptyCache() = withRig(numbered("a", 4), 1) {
        open("a")
        waitUntilIdle()
        val before = paths
        for (unreachable in listOf("a/.img", ".manifest.json")) {
            // The date rules out that the copies are found again without the manifest.
            setDates(1_710_000_000_000L)
            backend.unreachable = unreachable
            assertEquals(unreachable, 0, conversionsAfterRestart("a"))
            backend.unreachable = null
            assertEquals(before, paths)
        }
        assertEquals(0, conversionsAfterRestart("a"))
    }

    @Test
    fun filesThatCannotBeConvertedAreNotTriedAtEveryStart() = withRig(listOf("a/clip.mp4"), 1) {
        // The engine of the rig can't read videos. It gets a second try, in case it was only a hiccup.
        for (expected in listOf(1, 2, 2, 2)) {
            conversionsAfterRestart("a")
            assertEquals(expected, backend.downloadCalls.size)
        }
        // Asking for it tries again.
        conversionsAfterRestart("a", retry = true)
        assertEquals(3, backend.downloadCalls.size)
    }

    @Test
    fun twoClientsShareTheWorkInAFolder() = runBlocking {
        for ((folderIsOpen, bothLook) in listOf(true to true, false to true, true to false)) {
            val what = "open $folderIsOpen, both look $bothLook"
            val count = 60
            val config = MediaCacheConfig(enabled = true, locations = ONLINE, parallelJobs = 2)
            val a = CacheRig(numbered("top/trip", count), 40, config)
            val b = CacheRig(emptyList(), 40, config, a.backend)
            try {
                a.manager.lookEveryMillis = 100
                if (bothLook) b.manager.lookEveryMillis = 100
                for (rig in listOf(a, b)) rig.open(if (folderIsOpen) "top/trip" else "top")
                a.waitUntilIdle()
                b.waitUntilIdle()

                // Alone each of them would make all of them.
                val made = listOf(a, b).map { it.engine.calls.get() }
                val limit = if (bothLook) count * 3 / 2 else count * 7 / 4
                assertTrue("$what: $made", made.sum() <= limit && made.all { it >= count / 5 })
                assertEquals(what, count, a.copies("top/trip"))
                for (rig in listOf(a, b)) {
                    assertEquals(what, count, rig.manager.peekFolderStats("cloud", "top/trip").cachedItemCount)
                }
                assertEquals(what, 0, a.conversionsAfterRestart("top/trip"))
            } finally {
                a.close()
                b.close()
            }
        }
    }

    @Test
    fun twoClientsAtTheSameSpeedNoticeEachOther() = withRig(numbered("trip", 60), 1) {
        val config = MediaCacheConfig(enabled = true, locations = ONLINE, parallelJobs = 1)
        val entries = backend.list("cloud", "trip")
        val meeting = Meeting()
        val engines = List(2) { SlowEngine(15, meeting) }
        val shown = engines.mapIndexed { i, engine ->
            val client = FolderMediaCacheManager(backend, engine, File(workRoot, "client$i"), ioDispatcher = Dispatchers.IO)
            client.lookEveryMillis = 20
            client.setParallelJobs(1)
            CoroutineScope(Dispatchers.IO).async { client.syncFolder("cloud", "trip", entries, config).cachedItemCount }
        }.awaitAll()
        val made = engines.map { it.calls.get() }
        assertTrue("$made", made.sum() <= 100)
        assertEquals(listOf(60, 60), shown)
    }

    @Test
    fun twoClientsThatStartTogetherHardlyMakeCopiesTwice() = runBlocking {
        val config = MediaCacheConfig(enabled = true, locations = ONLINE, parallelJobs = 1)
        // Every picture takes equally long, and it is over before they look because of the time.
        val made = List(8) { n ->
            CoroutineScope(Dispatchers.IO).async {
                val rig = CacheRig(numbered("trip", 120), 1, config)
                try {
                    val entries = rig.backend.list("cloud", "trip")
                    val meeting = Meeting()
                    val engines = List(2) { SlowEngine(3, meeting) }
                    val shown = engines.mapIndexed { i, engine ->
                        val root = File(rig.workRoot, "pair$n-$i")
                        val client = FolderMediaCacheManager(rig.backend, engine, root, ioDispatcher = Dispatchers.IO)
                        client.setParallelJobs(1)
                        async { client.syncFolder("cloud", "trip", entries, config).cachedItemCount }
                    }.awaitAll()
                    assertEquals(listOf(120, 120), shown)
                    engines.sumOf { it.calls.get() }
                } finally {
                    rig.close()
                }
            }
        }.awaitAll()
        // 120 is the least. It was much more when they only took the files in a mixed order.
        assertTrue("$made", made.average() <= 138)
    }

    @Test
    fun copiesOfUploadsComeFromTheFileOnThisDevice() = withRig(emptyList(), 1) {
        manager.lookEveryMillis = 30
        backend.putDir("cloud", "trip")
        // Transfers don't hold these copies back, videos do.
        scheduler.setPaused(CachePause.TRANSFER, true)
        scheduler.setPaused(CachePause.PLAYBACK, true)
        val originals = List(3) { upload("$it.jpg", "trip/$it.jpg") }
        val staged = List(3) { upload("staged$it", "trip/staged$it.jpg", temporary = true) }
        val video = upload("clip.mp4", "trip/clip.mp4", temporary = true)
        val text = upload("notes.txt", "trip/notes.txt", temporary = true)
        delay(200)
        assertEquals(0, copies("trip"))
        assertEquals("pictures are kept, the caller deletes the rest", 3, keptFiles.size)
        assertTrue(staged.none { it.exists() } && video.exists() && text.exists())

        scheduler.setPaused(CachePause.PLAYBACK, false)
        waitFor("copies") { copies("trip") == 6 }
        waitFor("temporary files to go") { keptFiles.isEmpty() }
        assertTrue("files of the user stay", originals.all { it.length() == 900L })
        assertEquals(emptyList<String>(), backend.downloadCalls)

        // Files that changed on either side are not the same picture any more.
        scheduler.setPaused(CachePause.PLAYBACK, true)
        upload("here.jpg", "trip/here.jpg").writeBytes(ByteArray(950))
        upload("there.jpg", "trip/there.jpg", temporary = true)
        backend.putFile("cloud", "trip/there.jpg", ByteArray(900), System.currentTimeMillis() + 3_600_000)
        upload("gone.jpg", "trip/gone.jpg").delete()
        scheduler.setPaused(CachePause.PLAYBACK, false)
        waitFor("temporary files to go") { keptFiles.isEmpty() }
        delay(100)
        assertEquals(6 to 0, copies("trip") to backend.downloadCalls.size)
        // They get their copies the normal way.
        backend.delete("cloud", "trip/clip.mp4", isDir = false)
        scheduler.setPaused(CachePause.TRANSFER, false)
        open("trip")
        waitFor("the others") { copies("trip") == 9 }
        assertEquals(3, backend.downloadCalls.size)
        waitUntilIdle()
        assertEquals(0, conversionsAfterRestart("trip"))
    }

    @Test
    fun uploadsElsewhereGetNoCopies() {
        val chosen = MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("cloud", "yes")))
        withRig(emptyList(), 1, chosen) {
            manager.lookEveryMillis = 20
            for (folder in listOf("yes", "no")) backend.putDir("cloud", folder)
            assertTrue("left to the caller", upload("a.jpg", "no/a.jpg", temporary = true).exists())
            val file = upload("b.jpg", "yes/b.jpg")
            backend.uploadLocal(file.absolutePath, "local", "yes/c.jpg")
            scheduler.addUploaded("local", "yes/c.jpg", file, temporary = false, isNew = true)
            waitFor("the chosen folder") { copies("yes") == 1 }

            // Switched off: what was kept is deleted, and nothing is made any more.
            manager.lookEveryMillis = 60_000
            upload("d.jpg", "yes/d.jpg", temporary = true)
            assertEquals(1, keptFiles.size)
            scheduler.updateConfig(MediaCacheConfig())
            waitFor("temporary files to go") { keptFiles.isEmpty() }
            manager.lookEveryMillis = 20
            assertTrue(upload("e.jpg", "yes/e.jpg", temporary = true).exists())
            delay(100)
            assertEquals(1, copies("yes"))
            assertTrue(backend.paths("local").none { ".img" in it })
        }
    }

    @Test
    fun theUploadQueueHandsOverPickedFilesBeforeTheyAreDeleted() = withRig(emptyList(), 5) {
        manager.lookEveryMillis = 50
        val names = List(20) { "$it.jpg" } + listOf("sub/deep.jpg", "notes.txt")
        val files = names.map { UploadSourceBridge.DiscoveredFile(it, it, 700, "content://$it", lastModifiedMillis = 1_600_000_000_000L) }
        val bridge = object : UploadSourceBridge {
            override fun discoverSafTree(treeUriString: String) =
                UploadSourceBridge.DiscoveredTree("Trip", listOf("sub"), files)
            override fun discoverSafFiles(uriStrings: List<String>) = files
            override fun copyUriToFile(uriString: String, destFile: File): Long {
                destFile.parentFile?.mkdirs()
                destFile.writeBytes(ByteArray(700))
                return 700
            }
            override fun localStorageFile(relPath: String): File? = null
        }
        val queue = UploadQueueManager(
            backend, bridge, File(workRoot, "queue"), minStagingHeadroomBytes = 0L,
            listener = object : UploadListener {
                override fun onUploaded(remote: String, path: String, file: File, temporary: Boolean, isNew: Boolean) =
                    scheduler.addUploaded(remote, path, file, temporary, isNew)
                override fun onUploadsFinished(remote: String) = scheduler.finishUploads(remote)
            },
            copies = scheduler.run { UploadCopies(currentConfig, isCachingUploads, manifestUpdates) }
        )
        val seen = Collections.synchronizedList(mutableListOf<UploadBatch>())
        val watching = CoroutineScope(Dispatchers.Default).launch { queue.batches.collect { seen += it } }
        try {
            backend.putDir("cloud", "Trip")
            queue.onEngineReady()
            queue.enqueueSafFolder("content://tree", "cloud", "")
            waitFor("copies") { copies("Trip") == 20 && copies("Trip/sub") == 1 }
            waitFor("temporary files to go") { keptFiles.isEmpty() }
            waitFor("the end of the upload") { queue.batches.value.none { it.isActive } }
            assertEquals(22, queue.batches.value.single().completedFiles)
            // The note gets no copy, and the count goes on after the last file was sent.
            waitFor("the count") { queue.batches.value.single().run { cachedCount == "21/21" && !isCaching } }
            val counts = synchronized(seen) { seen.toList() }.filter { it.items.isNotEmpty() }
            assertEquals(setOf(21), counts.map { it.picturesToCache }.toSet())
            assertTrue(counts.all { it.picturesCached <= it.completedFiles })
            assertEquals(counts.map { it.picturesCached }.sorted(), counts.map { it.picturesCached })
            assertTrue("a count before the end", counts.any { it.picturesCached < 21 })
            waitFor("it to be saved") {
                File(workRoot, "queue/upload_batches").listFiles().orEmpty().any { "\"picturesCached\":21" in it.readText() }
            }
            // With the copies waiting for a video, the upload is over long before them.
            scheduler.setPaused(CachePause.PLAYBACK, true)
            backend.putDir("cloud", "later")
            queue.enqueueSafFolder("content://tree", "cloud", "later")
            waitFor("the second upload") { queue.batches.value.any { it.cachedCount == "0/21" && it.isCaching } }
            assertEquals(UploadBatchStatus.COMPLETED, queue.batches.value.first { it.isCaching }.status)
            scheduler.setPaused(CachePause.PLAYBACK, false)
            waitFor("its copies") { queue.batches.value.all { it.cachedCount == "21/21" && !it.isCaching } }
            // Nothing is counted when nothing is cached.
            scheduler.updateConfig(MediaCacheConfig())
            waitFor("no count") { queue.batches.value.all { it.cachedCount == null } }
            assertEquals(emptyList<String>(), backend.downloadCalls)
            assertEquals("one for every picture", 42, engine.calls.get())
            val left = File(workRoot, "queue/upload_staging").walk().filter { it.isFile }.toList()
            assertEquals(emptyList<File>(), left)
        } finally {
            watching.cancel()
            queue.shutdown()
        }
    }

    @Test
    fun pastingFromThisDeviceUsesTheFilesThatAreHere() = withRig(emptyList(), 1) {
        for (path in listOf("Trip/1.jpg", "Trip/day 1/2.jpg", "single.jpg")) {
            val file = File(storage, path).apply { parentFile!!.mkdirs(); writeBytes(ByteArray(800)) }
            file.setLastModified(1_700_000_000_000L)
            for (folder in path.split('/').dropLast(1).runningReduce { all, name -> "$all/$name" }) {
                backend.putDir("local", folder)
            }
            backend.putFile("local", path, ByteArray(800))
        }
        backend.putDir("cloud", "in")
        val controller = MainController(
            backend, dispatcher = Dispatchers.Default, mediaCacheManager = manager,
            initialMediaCacheConfig = MediaCacheConfig(enabled = true, locations = ONLINE, backgroundCrawlEnabled = false)
        )
        try {
            controller.start()
            waitFor("start") { !controller.state.value.isInitializing }
            waitFor("local files") { controller.state.value.entries.any { it.name == "single.jpg" } }
            controller.selectAllVisible()
            controller.copySelectionToClipboard(ClipboardMode.COPY)
            controller.openRemote("cloud")
            waitFor("remote") { controller.state.value.entries.any { it.name == "in" } }
            controller.openFile(controller.state.value.entries.first { it.name == "in" })
            waitFor("folder") { controller.state.value.currentPath == "in" }
            controller.pasteClipboardHere()
            waitFor("copies") { copies("in") == 1 && copies("in/Trip") == 1 && copies("in/Trip/day 1") == 1 }
            assertEquals(emptyList<String>(), backend.downloadCalls)
            assertTrue(storage.walk().none { it.name == ".img" })
            assertTrue(backend.paths("local").none { ".img" in it })
        } finally {
            controller.dispose()
        }
    }

    @Test(timeout = 30_000)
    fun tooLittleMemoryForAPictureIsNotTheEndOfTheApp() = runBlocking {
        val crashes = Collections.synchronizedList(mutableListOf<Throwable>())
        val before = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { _, e -> crashes += e }
        val work = Files.createTempDirectory("memory").toFile()
        val fake = FakeCompressionEngine()
        val isFull = java.util.concurrent.atomic.AtomicBoolean(true)
        val engine = object : MediaCompressionEngine by fake {
            override suspend fun compressImage(
                sourceFile: File, destFile: File, algorithm: ImageCompressionAlgorithm, qualityPercent: Int, maxDimensionPx: Int
            ): CompressedOutput {
                if (isFull.get()) throw OutOfMemoryError("Failed to allocate a 201326604 byte allocation")
                return fake.compressImage(sourceFile, destFile, algorithm, qualityPercent, maxDimensionPx)
            }
        }
        val backend = MockMediaBackend()
        backend.putDir("cloud", "big")
        repeat(3) { backend.putFile("cloud", "big/$it.jpg", ByteArray(500)) }
        val manager = FolderMediaCacheManager(backend, engine, work)
        val scheduler = manager.backgroundScheduler
        try {
            scheduler.updateConfig(MediaCacheConfig(enabled = true, locations = ONLINE))
            suspend fun open() {
                scheduler.openFolder("cloud", "big", backend.list("cloud", "big"))
                delay(50)
                while (scheduler.backgroundStatus.value.isRunning) delay(10)
            }
            open()
            assertEquals(0, fake.imageCompressCount.get())
            // Nothing is wrong with the pictures, so they get their copies the next time.
            isFull.set(false)
            open()
            assertEquals(3, fake.imageCompressCount.get())
            assertEquals(emptyList<Throwable>(), crashes)
        } finally {
            scheduler.shutdown()
            Thread.setDefaultUncaughtExceptionHandler(before)
            work.deleteRecursively()
        }
    }
}
