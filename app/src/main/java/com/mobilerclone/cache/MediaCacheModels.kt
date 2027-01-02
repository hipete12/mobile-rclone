package com.mobilerclone.cache

import com.mobilerclone.rclone.FileEntry
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
enum class ImageCompressionAlgorithm(
    val displayName: String,
    val fileExtension: String,
    val mimeType: String,
    val isLossless: Boolean
) {
    WEBP_LOSSY("WebP (Lossy)", "webp", "image/webp", false),
    JPEG("JPEG", "jpg", "image/jpeg", false),
    WEBP_LOSSLESS("WebP (Lossless)", "webp", "image/webp", true),
    PNG("PNG (Lossless)", "png", "image/png", true)
}

@Serializable
enum class VideoCompressionAlgorithm(
    val displayName: String,
    val fileExtension: String,
    val mimeType: String,
    val transcodesFullVideo: Boolean
) {
    H264_AVC("H.264 / AVC (Hardware)", "mp4", "video/mp4", true),
    H265_HEVC("H.265 / HEVC (Smaller)", "mp4", "video/mp4", true),
    THUMBNAIL_ONLY("Poster Thumbnail Only (Fast)", "webp", "image/webp", false)
}

@Serializable
enum class MediaKind {
    IMAGE,
    VIDEO
}

/** A remote, or one folder of it, whose pictures and videos may be cached. */
@Serializable
data class CacheLocation(val remote: String, val path: String = "") {
    fun normalized() = CacheLocation(remote, cleanPath(path))

    fun contains(remote: String, path: String): Boolean {
        if (remote != this.remote) return false
        val root = cleanPath(this.path)
        val folder = cleanPath(path)
        return root.isEmpty() || folder == root || folder.startsWith("$root/")
    }

    /** Where this place is after [from] was moved or renamed to [to]. */
    fun afterMove(from: CacheLocation, to: CacheLocation): CacheLocation {
        val old = cleanPath(from.path)
        if (old.isEmpty() || !from.contains(remote, path)) return this
        return CacheLocation(to.remote, cleanPath(to.path) + cleanPath(path).removePrefix(old))
    }

    private fun cleanPath(path: String) = path.trim('/')
}

/**
 * User-configurable settings for per-folder `.img` compressed media caching.
 */
@Serializable
data class MediaCacheConfig(
    val enabled: Boolean = false,
    val imageAlgorithm: ImageCompressionAlgorithm = ImageCompressionAlgorithm.WEBP_LOSSY,
    val imageQualityPercent: Int = DEFAULT_IMAGE_QUALITY,
    val imageMaxDimensionPx: Int = DEFAULT_IMAGE_MAX_DIM,
    val videoAlgorithm: VideoCompressionAlgorithm = VideoCompressionAlgorithm.H264_AVC,
    val videoQualityPercent: Int = DEFAULT_VIDEO_QUALITY,
    val videoMaxWidthPx: Int = DEFAULT_VIDEO_MAX_WIDTH,
    val maxVideoSourceSizeMb: Int = DEFAULT_MAX_VIDEO_SOURCE_MB,
    /** Pictures open as their small copy. The viewer changes this too. */
    val preferCachedWhenOpening: Boolean = false,
    /** The same for videos and the player. Null in settings of older versions, where the one for pictures counted for both. */
    val preferCachedVideos: Boolean? = null,
    val showHiddenCacheFolders: Boolean = false,
    val backgroundCrawlEnabled: Boolean = true,
    /** The folders and remotes that take part, with everything in them. Nothing else is cached. */
    val locations: List<CacheLocation> = emptyList(),
    /** How many pictures and videos are converted at the same time. */
    val parallelJobs: Int = DEFAULT_PARALLEL_JOBS
) {
    /** Whether caching is on for this folder. The built-in storage of this device never is. */
    fun caches(remote: String, path: String): Boolean = enabled && covers(remote, path)

    fun covers(remote: String, path: String): Boolean =
        remote != LOCAL_REMOTE && locations.any { it.contains(remote, path) }

    /** Takes folders or remotes in. Choosing one also turns the cache on. */
    fun withPlace(place: CacheLocation) = copy(enabled = true, locations = (locations + place).distinct())

    fun withoutPlace(place: CacheLocation) = copy(locations = locations - place)

    /** Whether pictures, or videos, open as their small copy where there is one. */
    fun prefersCopy(video: Boolean): Boolean =
        preferCachedVideos.takeIf { video } ?: preferCachedWhenOpening

    fun normalized(): MediaCacheConfig = copy(
        preferCachedVideos = prefersCopy(video = true),
        imageQualityPercent = imageQualityPercent.coerceIn(MIN_QUALITY_PERCENT, MAX_QUALITY_PERCENT),
        imageMaxDimensionPx = imageMaxDimensionPx.coerceIn(0, 4320),
        videoQualityPercent = videoQualityPercent.coerceIn(MIN_QUALITY_PERCENT, MAX_QUALITY_PERCENT),
        videoMaxWidthPx = videoMaxWidthPx.coerceIn(240, 2160),
        maxVideoSourceSizeMb = maxVideoSourceSizeMb.coerceIn(0, 2048),
        locations = locations.filter { it.remote != LOCAL_REMOTE }.map { it.normalized() }.distinct(),
        parallelJobs = parallelJobs.coerceIn(1, MAX_PARALLEL_JOBS)
    )

    val maxVideoSourceBytes: Long
        get() = if (maxVideoSourceSizeMb <= 0) Long.MAX_VALUE else maxVideoSourceSizeMb.toLong() * 1024L * 1024L

    fun imageSettingsFingerprint(): String =
        "img:${imageAlgorithm.name}:q=$imageQualityPercent:max=$imageMaxDimensionPx"

    fun videoSettingsFingerprint(): String =
        "vid:${videoAlgorithm.name}:q=$videoQualityPercent:w=$videoMaxWidthPx:maxMb=$maxVideoSourceSizeMb:imgQ=$imageQualityPercent"

    fun cachedImageFileName(sourceName: String): String =
        "${sanitizeCachePrefix(sourceName)}.${imageAlgorithm.fileExtension}"

    fun cachedVideoFileName(sourceName: String): String =
        "${sanitizeCachePrefix(sourceName)}.${videoAlgorithm.fileExtension}"

    fun cachedVideoPosterFileName(sourceName: String): String =
        "${sanitizeCachePrefix(sourceName)}.poster.${if (imageAlgorithm == ImageCompressionAlgorithm.JPEG) "jpg" else "webp"}"

    companion object {
        const val LOCAL_REMOTE = "local"
        const val MIN_QUALITY_PERCENT = 10
        const val MAX_QUALITY_PERCENT = 95
        const val DEFAULT_IMAGE_QUALITY = 60
        const val DEFAULT_IMAGE_MAX_DIM = 1440
        const val DEFAULT_VIDEO_QUALITY = 50
        const val DEFAULT_VIDEO_MAX_WIDTH = 720
        const val DEFAULT_MAX_VIDEO_SOURCE_MB = 100
        const val DEFAULT_PARALLEL_JOBS = 3
        /** Where the slider ends. More can be typed, up to the maximum. */
        const val SLIDER_PARALLEL_JOBS = 32
        const val MAX_PARALLEL_JOBS = 256

        /**
         * Produces a collision-free, filesystem-safe filename prefix preserving the full
         * original name (so `photo.jpg` and `photo.png` never overwrite each other in `.img`).
         */
        fun sanitizeCachePrefix(sourceName: String): String =
            sourceName.replace(Regex("[/\\\\:*?\"<>|\\x00-\\x1F]"), "_")
    }
}

/**
 * Stored inside `<folder>/.img/.manifest.json` so opening a folder detects added, modified,
 * replaced, renamed, deleted, or settings-drifted media in a single remote list + manifest read.
 */
@Serializable
data class MediaCacheManifest(
    @SerialName("schema_version")
    val schemaVersion: Int = CURRENT_SCHEMA_VERSION,
    @SerialName("updated_at_millis")
    val updatedAtMillis: Long = 0L,
    val entries: Map<String, CachedMediaEntry> = emptyMap()
) {
    companion object {
        const val CURRENT_SCHEMA_VERSION = 1
        // Tolerance for remote backends (S3, WebDAV, FAT32) that truncate modification times to 1-2s.
        const val MOD_TIME_TOLERANCE_MS = 2_000L
    }
}

@Serializable
data class CachedMediaEntry(
    @SerialName("source_name")
    val sourceName: String,
    @SerialName("source_size")
    val sourceSize: Long,
    @SerialName("source_mod_time_millis")
    val sourceModTimeMillis: Long,
    @SerialName("media_kind")
    val mediaKind: MediaKind,
    @SerialName("cached_file_name")
    val cachedFileName: String = "",
    @SerialName("cached_mime_type")
    val cachedMimeType: String = "",
    @SerialName("cached_size")
    val cachedSize: Long = 0L,
    @SerialName("poster_file_name")
    val posterFileName: String = "",
    @SerialName("poster_size")
    val posterSize: Long = 0L,
    @SerialName("settings_fingerprint")
    val settingsFingerprint: String = "",
    @SerialName("updated_at_millis")
    val updatedAtMillis: Long = 0L
) {
    /**
     * The copy was made from this file as it is now, with whatever settings.
     *
     * The same file can have another date when the storage is reached in another way, or none (0).
     * So another date only matters when it is later than the copy.
     */
    fun describes(entry: FileEntry): Boolean {
        if (sourceName != entry.name) return false
        if (sourceSize != entry.size) return false
        val modDelta = kotlin.math.abs(sourceModTimeMillis - entry.modTimeMillis)
        return modDelta <= MediaCacheManifest.MOD_TIME_TOLERANCE_MS || entry.modTimeMillis <= updatedAtMillis
    }

    /** Relative path inside `.img/` best suited for a Grid View thumbnail preview. */
    fun preferredThumbnailFileName(): String = when (mediaKind) {
        MediaKind.IMAGE -> cachedFileName
        MediaKind.VIDEO -> posterFileName
    }
}

/**
 * Computed diff between a folder's current media files, its existing `.img/.manifest.json` and
 * the actual files present in `.img/`.
 */
data class FolderCacheDiff(
    val toProcess: List<FileEntry>,
    val upToDate: Map<String, CachedMediaEntry>,
    /** How many of the [upToDate] records are new, for copies that no manifest mentioned. */
    val adopted: Int,
    val orphanCacheFiles: List<String>,
    val removedSourceNames: List<String>
) {
    val hasWork: Boolean
        get() = toProcess.isNotEmpty() || adopted > 0 || orphanCacheFiles.isNotEmpty() || removedSourceNames.isNotEmpty()
}

/**
 * Live UI status for `.img` folder cache synchronization on the currently open directory.
 */
data class FolderCacheStatus(
    val remote: String = "",
    val folderPath: String = "",
    val isSyncing: Boolean = false,
    val processedCount: Int = 0,
    val totalToProcess: Int = 0,
    val cachedItemCount: Int = 0,
    val totalOriginalBytes: Long = 0L,
    val totalCachedBytes: Long = 0L,
    /** Nothing can be written here at the moment. */
    val refusal: WriteRefusal? = null,
    val lastError: String? = null
) {
    val savedBytes: Long
        get() = (totalOriginalBytes - totalCachedBytes).coerceAtLeast(0L)
}

/** Why the media cache is waiting. The first one that applies is shown. */
enum class CachePause(val label: String) {
    FILE_OPERATION("Waiting until your files are moved"),
    SUSPENDED("Background jobs are suspended"),
    MOBILE_DATA("Waiting for Wi-Fi"),
    TRANSFER("Waiting for transfers"),
    PLAYBACK("Waiting while a video plays")
}

/** Progress of the media cache over all folders. */
data class BackgroundCacheStatus(
    val isRunning: Boolean = false,
    val paused: CachePause? = null,
    val processedFiles: Int = 0,
    val totalFiles: Int = 0,
    /** Folders are still being looked through, so the total may grow. */
    val isScanning: Boolean = false,
    /** The open folder is done, the work is for other ones. */
    val elsewhere: Boolean = false
) {
    val isVisible: Boolean get() = isRunning && totalFiles > 0

    /** Null as long as the number of files is not known. */
    val fraction: Float? get() = if (totalFiles > 0) processedFiles.toFloat() / totalFiles else null

    /** What is being done, for in front of the numbers. */
    val label: String get() = if (elsewhere) "Making previews in other folders" else "Making previews"

    val summary: String
        get() = if (totalFiles == 0) {
            "Looking for pictures and videos"
        } else {
            String.format(java.util.Locale.ROOT, "%,d of %,d %s", processedFiles, totalFiles, if (totalFiles == 1) "file" else "files")
        }
}
