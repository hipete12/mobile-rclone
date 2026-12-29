package com.mobilerclone.ui

import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.os.Build
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.max
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * Pure-Kotlin thread-safe LRU cache bounded by kilobytes so memory caching behaves
 * identically on Android and in fast JVM unit tests.
 */
internal class ByteBoundedLruCache<K : Any, V : Any>(
    maxKb: Int,
    private val sizeOfKb: (V) -> Int
) {
    private val limitKb = maxKb.coerceAtLeast(1)
    private val map = LinkedHashMap<K, V>(16, 0.75f, true)
    private var currentKb = 0

    @Synchronized
    fun get(key: K): V? = map[key]

    @Synchronized
    fun put(key: K, value: V) {
        val entryKb = sizeOfKb(value).coerceAtLeast(1)
        val prev = map.put(key, value)
        if (prev != null) {
            currentKb -= sizeOfKb(prev).coerceAtLeast(1)
        }
        currentKb += entryKb
        trimToSize()
    }

    @Synchronized
    fun evictAll() {
        map.clear()
        currentKb = 0
    }

    @Synchronized
    fun size(): Int = map.size

    private fun trimToSize() {
        val iter = map.entries.iterator()
        while (currentKb > limitKb && iter.hasNext()) {
            val eldest = iter.next()
            currentKb -= sizeOfKb(eldest.value).coerceAtLeast(1)
            iter.remove()
        }
    }
}

/**
 * Generic two-level (in-memory LRU + bounded disk cache) asynchronous thumbnail engine
 * that works across local storage, S3, WebDAV, Google Drive, and encrypted rclone crypt
 * remotes without exhausting device memory or saturating remote connections.
 */
open class ThumbnailCacheCore<T : Any>(
    private val backend: RcloneBackend,
    cacheRootDir: File,
    private val localStorageRoot: File? = null,
    maxConcurrency: Int = 4,
    private val maxDiskCacheBytes: Long = 64L * 1024 * 1024,
    private val maxRemoteDownloadBytes: Long = 35L * 1024 * 1024,
    memoryCacheKb: Int = defaultMemoryCacheKb(),
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val decoder: (file: File, maxDimPx: Int) -> T?,
    private val encoder: (item: T, partFile: File) -> Boolean,
    sizeOfKb: (T) -> Int
) {
    private val thumbDir = File(cacheRootDir, "thumb_cache").apply { mkdirs() }
    private val openCacheDir = File(cacheRootDir, "open_cache")
    private val downloadSemaphore = Semaphore(maxConcurrency.coerceAtLeast(1))
    private val keyMutexes = ConcurrentHashMap<String, Mutex>()
    private val writesSinceTrim = AtomicInteger(0)
    private val memoryCache = ByteBoundedLruCache<String, T>(memoryCacheKb, sizeOfKb)

    /**
     * Synchronous L1 cache lookup so already-decoded tiles paint immediately without flicker.
     */
    fun peekMemory(
        remote: String,
        entry: FileEntry,
        targetPx: Int,
        cachedRemotePath: String? = null
    ): T? {
        val canPreview = RcloneConfigHelper.isImageEntry(entry) ||
            (RcloneConfigHelper.isVideoEntry(entry) && !cachedRemotePath.isNullOrBlank())
        if (!canPreview || targetPx <= 0) return null
        val key = computeKey(remote, entry, targetPx, cachedRemotePath)
        return memoryCache.get(key)
    }

    /**
     * Loads a downsampled thumbnail for [entry] on [remote], checking:
     * 1) In-memory LRU cache
     * 2) On-disk thumbnail cache
     * 3) `.img/` compressed image or video poster (when [cachedRemotePath] is provided)
     * 4) Direct local storage file (when remote == "local" and readable)
     * 5) Already-downloaded full image in open_cache
     * 6) Bounded concurrent download via [RcloneBackend.downloadLocal] (works on crypt/cloud remotes)
     */
    suspend fun loadThumbnail(
        remote: String,
        entry: FileEntry,
        targetPx: Int,
        cachedRemotePath: String? = null
    ): T? {
        val isImage = RcloneConfigHelper.isImageEntry(entry)
        val isVideoWithPoster = RcloneConfigHelper.isVideoEntry(entry) && !cachedRemotePath.isNullOrBlank()
        if ((!isImage && !isVideoWithPoster) || targetPx <= 0) return null
        val key = computeKey(remote, entry, targetPx, cachedRemotePath)

        memoryCache.get(key)?.let { return it }

        val keyMutex = keyMutexes.computeIfAbsent(key) { Mutex() }
        return try {
            keyMutex.withLock {
                memoryCache.get(key)?.let { return it }

                // L2 disk thumbnail cache. Files that are on this device already only use memory.
                val useDisk = remote != MediaCacheConfig.LOCAL_REMOTE
                val diskFile = File(thumbDir, "$key.thumb")
                if (useDisk && diskFile.exists() && diskFile.length() > 0) {
                    val cached = withContext(ioDispatcher) {
                        runCatching { decoder(diskFile, targetPx) }.getOrNull()
                    }
                    if (cached != null) {
                        diskFile.setLastModified(System.currentTimeMillis())
                        memoryCache.put(key, cached)
                        return cached
                    } else {
                        diskFile.delete()
                    }
                }

                // Acquire concurrency permit so scrolling a large folder doesn't flood remote I/O.
                downloadSemaphore.withPermit {
                    memoryCache.get(key)?.let { return it }

                    val decoded = withContext(ioDispatcher) {
                        resolveAndDecode(remote, entry, key, targetPx, cachedRemotePath, isImage)
                    } ?: return null

                    if (useDisk) {
                        withContext(ioDispatcher) {
                            writeDiskThumbnail(diskFile, decoded)
                        }
                    }
                    memoryCache.put(key, decoded)
                    decoded
                }
            }
        } finally {
            if (!keyMutex.isLocked) {
                keyMutexes.remove(key, keyMutex)
            }
        }
    }

    private fun computeKey(
        remote: String,
        entry: FileEntry,
        targetPx: Int,
        cachedRemotePath: String?
    ): String {
        val base = RcloneConfigHelper.thumbnailCacheKey(remote, entry, targetPx)
        return if (cachedRemotePath.isNullOrBlank()) base else "${base}_c"
    }

    private suspend fun resolveAndDecode(
        remote: String,
        entry: FileEntry,
        key: String,
        targetPx: Int,
        cachedRemotePath: String?,
        isImage: Boolean
    ): T? {
        // Fast path 0: compressed image or video poster already stored inside the folder's `.img/`
        if (!cachedRemotePath.isNullOrBlank()) {
            decodeFromRemoteOrLocalPath(remote, cachedRemotePath, key, targetPx)?.let { return it }
            if (!isImage) return null // Don't attempt bitmap decode of raw video file
        }

        if (!isImage) return null

        // Fast path 1: local storage direct decode without copying
        if (remote == "local" && localStorageRoot != null) {
            val localFile = resolveSafeLocalFile(localStorageRoot, entry.path)
            if (localFile != null && localFile.exists() && localFile.isFile && localFile.canRead()) {
                val decoded = runCatching { decoder(localFile, targetPx) }.getOrNull()
                if (decoded != null) return decoded
            }
        }

        // Fast path 2: reuse full image if it was already opened & cached
        val openCached = File(openCacheDir, RcloneConfigHelper.cacheKeyFileName(remote, entry))
        if (openCached.exists() && openCached.length() > 0 && (entry.size <= 0 || openCached.length() == entry.size)) {
            val decoded = runCatching { decoder(openCached, targetPx) }.getOrNull()
            if (decoded != null) return decoded
        }

        // Guard against auto-downloading giant raw images solely for grid thumbnails
        if (entry.size > maxRemoteDownloadBytes) {
            return null
        }

        // Remote download path (handles S3, WebDAV, Google Drive, crypt, etc.)
        return decodeFromRemoteOrLocalPath(remote, entry.path, key, targetPx)
    }

    private suspend fun decodeFromRemoteOrLocalPath(
        remote: String,
        remoteRelPath: String,
        key: String,
        targetPx: Int
    ): T? {
        if (remote == "local" && localStorageRoot != null) {
            val localFile = resolveSafeLocalFile(localStorageRoot, remoteRelPath)
            if (localFile != null && localFile.exists() && localFile.isFile && localFile.canRead()) {
                val decoded = runCatching { decoder(localFile, targetPx) }.getOrNull()
                if (decoded != null) return decoded
            }
        }
        thumbDir.mkdirs()
        val tmpFile = File(thumbDir, "dl_${key}_${UUID.randomUUID()}.tmp")
        return try {
            backend.downloadLocal(remote, remoteRelPath, tmpFile.absolutePath)
            if (!tmpFile.exists() || tmpFile.length() == 0L) {
                null
            } else {
                runCatching { decoder(tmpFile, targetPx) }.getOrNull()
            }
        } catch (_: Exception) {
            null
        } finally {
            tmpFile.delete()
        }
    }

    private fun writeDiskThumbnail(destFile: File, item: T) {
        runCatching {
            thumbDir.mkdirs()
            val partFile = File(thumbDir, "${destFile.name}.part")
            val ok = encoder(item, partFile)
            if (ok && partFile.exists() && partFile.length() > 0L) {
                if (!partFile.renameTo(destFile)) {
                    partFile.copyTo(destFile, overwrite = true)
                    partFile.delete()
                }
                if (writesSinceTrim.incrementAndGet() % 12 == 0) {
                    trimDiskCacheIfNeeded()
                }
            } else {
                partFile.delete()
            }
        }
    }

    internal fun trimDiskCacheIfNeeded() {
        val files = thumbDir.listFiles { f -> f.isFile && f.name.endsWith(".thumb") }
            ?.sortedBy { it.lastModified() }
            ?: return
        var total = files.sumOf { it.length() }
        for (f in files) {
            if (total <= maxDiskCacheBytes) break
            val len = f.length()
            if (f.delete()) total -= len
        }
    }

    fun clearMemoryCache() {
        memoryCache.evictAll()
    }

    fun clearAll() {
        memoryCache.evictAll()
        thumbDir.listFiles()?.forEach { it.delete() }
    }

    companion object {
        fun defaultMemoryCacheKb(): Int {
            val maxMemKb = (Runtime.getRuntime().maxMemory() / 1024L).toInt()
            return min(48 * 1024, max(4 * 1024, maxMemKb / 8))
        }

        internal fun resolveSafeLocalFile(root: File, relPath: String): File? {
            return runCatching {
                val clean = relPath.trim().trim('/')
                if (clean.isEmpty()) return null
                val rootCanon = root.canonicalFile
                val candidate = File(rootCanon, clean).canonicalFile
                val rootPath = rootCanon.path.trimEnd(File.separatorChar) + File.separatorChar
                if (candidate.path.startsWith(rootPath)) candidate else null
            }.getOrNull()
        }

        fun calculateInSampleSize(srcWidth: Int, srcHeight: Int, maxDimPx: Int): Int {
            if (srcWidth <= 0 || srcHeight <= 0 || maxDimPx <= 0) return 1
            var sampleSize = 1
            val longest = max(srcWidth, srcHeight)
            while (longest / (sampleSize * 2) >= maxDimPx) {
                sampleSize *= 2
            }
            return sampleSize
        }
    }
}

/**
 * Android [Bitmap] specialization of [ThumbnailCacheCore] using [ImageDecoder] on API 28+
 * (native EXIF rotation, HEIC/AVIF/WebP/PNG/JPEG support) with [BitmapFactory] fallback on API 26-27.
 */
class ImageThumbnailCache(
    private val backend: RcloneBackend,
    private val cacheRootDir: File,
    private val localStorageRoot: File? = null,
    maxConcurrency: Int = 4,
    maxDiskCacheBytes: Long = 64L * 1024 * 1024,
    maxRemoteDownloadBytes: Long = 35L * 1024 * 1024,
    memoryCacheKb: Int = defaultMemoryCacheKb(),
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO
) : ThumbnailCacheCore<Bitmap>(
    backend = backend,
    cacheRootDir = cacheRootDir,
    localStorageRoot = localStorageRoot,
    maxConcurrency = maxConcurrency,
    maxDiskCacheBytes = maxDiskCacheBytes,
    maxRemoteDownloadBytes = maxRemoteDownloadBytes,
    memoryCacheKb = memoryCacheKb,
    ioDispatcher = ioDispatcher,
    decoder = ::decodeSampledBitmap,
    encoder = ::encodeBitmapToFile,
    sizeOfKb = ::bitmapSizeKb
) {
    private val viewerOpenCacheDir = File(cacheRootDir, "open_cache")
    private val viewerCache = ByteBoundedLruCache<String, Bitmap>(
        min(48 * 1024, defaultMemoryCacheKb())
    ) { bitmapSizeKb(it) }

    fun peekViewerBitmap(
        remote: String,
        entry: FileEntry,
        cachedRemotePath: String?,
        maxDimPx: Int = 2560
    ): Bitmap? {
        val key = viewerKey(remote, entry, cachedRemotePath, maxDimPx)
        return viewerCache.get(key)
    }

    /**
     * Resolves or downloads an image (`.img` compressed version if [cachedRemotePath] is provided,
     * otherwise local storage, `open_cache`, or remote download) and decodes a high-res [Bitmap]
     * suitable for zooming cleanly inside the built-in image viewer.
     */
    suspend fun loadViewerBitmap(
        remote: String,
        entry: FileEntry,
        cachedRemotePath: String? = null,
        maxDimPx: Int = 2560
    ): Pair<Bitmap, File?>? = withContext(ioDispatcher) {
        val key = viewerKey(remote, entry, cachedRemotePath, maxDimPx)
        viewerCache.get(key)?.let { return@withContext it to null }

        if (!cachedRemotePath.isNullOrBlank()) {
            val cachedBmp = decodeFromRemotePathTransient(remote, cachedRemotePath, maxDimPx)
            if (cachedBmp != null) {
                viewerCache.put(key, cachedBmp)
                return@withContext cachedBmp to null
            }
        }

        val (sourceFile, isOwnedOpenCache) = resolveOriginalSourceFile(remote, entry) ?: return@withContext null
        val bmp = runCatching { decodeSampledBitmap(sourceFile, maxDimPx) }.getOrNull() ?: return@withContext null
        viewerCache.put(key, bmp)
        bmp to (if (isOwnedOpenCache || remote == "local") sourceFile else null)
    }

    /**
     * Resolves the original image file locally or caches it once into `open_cache/` so the
     * sequential thumbnail strip can both decode a thumbnail and populate `.img` without downloading twice.
     */
    suspend fun resolveOriginalSourceFile(
        remote: String,
        entry: FileEntry
    ): Pair<File, Boolean>? = withContext(ioDispatcher) {
        if (remote == "local" && localStorageRoot != null) {
            val localFile = resolveSafeLocalFile(localStorageRoot, entry.path)
            if (localFile != null && localFile.exists() && localFile.isFile && localFile.canRead()) {
                return@withContext localFile to false
            }
        }
        viewerOpenCacheDir.mkdirs()
        val destFile = File(viewerOpenCacheDir, RcloneConfigHelper.cacheKeyFileName(remote, entry))
        val already = destFile.exists() && destFile.length() > 0L && (entry.size <= 0L || destFile.length() == entry.size)
        if (already) {
            destFile.setLastModified(System.currentTimeMillis())
            return@withContext destFile to true
        }
        trimOpenCacheDir(viewerOpenCacheDir, maxBytes = 250L * 1024L * 1024L)
        val ok = runCatching {
            backend.downloadLocal(remote, entry.path, destFile.absolutePath)
            destFile.exists() && destFile.length() > 0L
        }.getOrDefault(false)
        if (ok) {
            destFile to true
        } else {
            destFile.delete()
            null
        }
    }

    private suspend fun decodeFromRemotePathTransient(
        remote: String,
        remoteRelPath: String,
        maxDimPx: Int
    ): Bitmap? {
        if (remote == "local" && localStorageRoot != null) {
            val localFile = resolveSafeLocalFile(localStorageRoot, remoteRelPath)
            if (localFile != null && localFile.exists() && localFile.isFile && localFile.canRead()) {
                return runCatching { decodeSampledBitmap(localFile, maxDimPx) }.getOrNull()
            }
        }
        val tmpDir = File(cacheRootDir, "thumb_cache").apply { mkdirs() }
        val tmpFile = File(tmpDir, "vw_${UUID.randomUUID()}.tmp")
        return try {
            backend.downloadLocal(remote, remoteRelPath, tmpFile.absolutePath)
            if (tmpFile.exists() && tmpFile.length() > 0L) {
                runCatching { decodeSampledBitmap(tmpFile, maxDimPx) }.getOrNull()
            } else {
                null
            }
        } catch (_: Exception) {
            null
        } finally {
            tmpFile.delete()
        }
    }

    private fun viewerKey(remote: String, entry: FileEntry, cachedRemotePath: String?, maxDimPx: Int): String {
        val suffix = if (cachedRemotePath.isNullOrBlank()) "orig" else "img:${cachedRemotePath.hashCode()}"
        return "${RcloneConfigHelper.thumbnailCacheKey(remote, entry, maxDimPx)}_$suffix"
    }

    private fun trimOpenCacheDir(dir: File, maxBytes: Long) {
        val files = dir.listFiles()?.sortedBy { it.lastModified() } ?: return
        var total = files.sumOf { it.length() }
        for (f in files) {
            if (total <= maxBytes) break
            val len = f.length()
            if (f.delete()) total -= len
        }
    }

    companion object {
        private fun bitmapSizeKb(bitmap: Bitmap): Int {
            val bytes = runCatching { bitmap.allocationByteCount }.getOrElse { bitmap.byteCount }
            return (bytes / 1024).coerceAtLeast(1)
        }

        private fun encodeBitmapToFile(bitmap: Bitmap, dest: File): Boolean {
            val format = if (bitmap.hasAlpha()) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
            val quality = if (format == Bitmap.CompressFormat.PNG) 100 else 82
            return dest.outputStream().use { out ->
                bitmap.compress(format, quality, out)
            }
        }

        fun decodeSampledBitmap(file: File, maxDimPx: Int): Bitmap? {
            if (!file.exists() || file.length() == 0L || maxDimPx <= 0) return null

            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                val decoded = runCatching {
                    val source = ImageDecoder.createSource(file)
                    ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                        decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                        decoder.memorySizePolicy = ImageDecoder.MEMORY_POLICY_LOW_RAM
                        val srcW = info.size.width
                        val srcH = info.size.height
                        val longest = max(srcW, srcH)
                        if (longest > maxDimPx && srcW > 0 && srcH > 0) {
                            val scale = maxDimPx.toFloat() / longest.toFloat()
                            val dstW = (srcW * scale).roundToInt().coerceAtLeast(1)
                            val dstH = (srcH * scale).roundToInt().coerceAtLeast(1)
                            decoder.setTargetSize(dstW, dstH)
                        }
                    }
                }.getOrNull()
                if (decoded != null) return decoded
            }

            // Fallback for API 26-27
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeFile(file.absolutePath, bounds)
            val sampleSize = calculateInSampleSize(bounds.outWidth, bounds.outHeight, maxDimPx)
            val opts = BitmapFactory.Options().apply {
                inSampleSize = sampleSize
                inPreferredConfig = Bitmap.Config.RGB_565
            }
            return BitmapFactory.decodeFile(file.absolutePath, opts)
        }
    }
}
