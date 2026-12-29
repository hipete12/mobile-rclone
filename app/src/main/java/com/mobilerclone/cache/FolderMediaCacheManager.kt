package com.mobilerclone.cache

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.ThumbnailCacheCore
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean

/**
 * Manages per-folder `.img` compressed media caches on any rclone remote (local, S3, WebDAV,
 * Google Drive, and transparently encrypted `crypt` remotes).
 *
 * Key responsibilities & handled edge cases:
 * - Never caches files that are stored on this device, whatever their remote is called.
 * - Never recurses into `.img` directories (`isInsideMediaCachePath` guard).
 * - Never creates `.img` in folders containing no images or videos.
 * - Detects added, modified (size or modTime drift > 2s), renamed, deleted, and
 *   settings-drifted files via `.img/.manifest.json` cross-checked against actual `.img/` contents.
 * - Cleans up orphaned cached files and deletes empty `.img/` directories when all media is removed.
 * - Saves manifest incrementally (and on cancellation) so interrupted syncs resume cleanly.
 * - Uses localhost HTTP Byte-Range streaming for poster extraction on oversized remote videos so
 *   multi-GB movies never get downloaded just for a thumbnail.
 * - Handles read-only remotes gracefully without crashing or looping retries.
 */
class FolderMediaCacheManager(
    private val backend: RcloneBackend,
    private val compressor: MediaCompressionEngine,
    private val workRootDir: File,
    private val localStorageRoot: File? = null,
    private val ioDispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val nowMillis: () -> Long = { System.currentTimeMillis() }
) {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
        prettyPrint = false
    }

    private val workDir = File(workRootDir, "media_cache_work").apply { mkdirs() }
    private val openCacheDir = File(workRootDir, "open_cache")
    private val folderMutexes = ConcurrentHashMap<String, Mutex>()
    private val manifestMutexes = ConcurrentHashMap<String, Mutex>()
    private val manifestsByFolder = ConcurrentHashMap<String, MediaCacheManifest>()
    private val readOnlyRemotes = ConcurrentHashMap.newKeySet<String>()

    val backgroundScheduler: PriorityMediaCacheScheduler by lazy {
        PriorityMediaCacheScheduler(
            manager = this,
            backend = backend,
            dispatcher = ioDispatcher
        )
    }

    /** Whether [remote] keeps its files on this device. True when that cannot be told. */
    suspend fun isLocalStorage(remote: String): Boolean {
        if (remote == MediaCacheConfig.LOCAL_REMOTE) return true
        return try {
            backend.listRemotes().any { it.name == remote && it.isLocalStorage }
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            true
        }
    }

    private suspend fun mayCache(remote: String, folderPath: String, config: MediaCacheConfig): Boolean =
        config.caches(remote, folderPath) &&
            !RcloneConfigHelper.isInsideMediaCachePath(folderPath) &&
            !isLocalStorage(remote)

    fun isRemoteReadOnly(remote: String): Boolean = remote in readOnlyRemotes

    private fun folderKey(remote: String, folderPath: String): String =
        "$remote::${folderPath.trim().trim('/')}"

    /**
     * Returns the in-memory manifest entry for [fileName] in [remote]:[folderPath], if known.
     */
    fun getCachedEntry(remote: String, folderPath: String, fileName: String): CachedMediaEntry? =
        manifestsByFolder[folderKey(remote, folderPath)]?.entries?.get(fileName)

    /**
     * Returns the full remote relative path to the best Grid View thumbnail inside `.img/`
     * (compressed image for photos, compressed poster frame for videos), or null if not cached.
     */
    fun getCachedThumbnailPath(remote: String, folderPath: String, fileName: String): String? {
        val entry = getCachedEntry(remote, folderPath, fileName) ?: return null
        val thumbName = entry.preferredThumbnailFileName()
        if (thumbName.isBlank()) return null
        return RcloneConfigHelper.joinPath(RcloneConfigHelper.mediaCacheDirPath(folderPath), thumbName)
    }

    /**
     * Returns the full remote relative path and MIME type for the compressed media file inside `.img/`
     * suitable for fast preview playback/viewing, or null if not cached (e.g., thumbnail-only video).
     */
    fun getCachedMediaFile(remote: String, folderPath: String, fileName: String): Pair<String, String>? {
        val entry = getCachedEntry(remote, folderPath, fileName) ?: return null
        if (entry.cachedFileName.isBlank()) return null
        val relPath = RcloneConfigHelper.joinPath(RcloneConfigHelper.mediaCacheDirPath(folderPath), entry.cachedFileName)
        val mime = entry.cachedMimeType.ifBlank {
            if (entry.mediaKind == MediaKind.IMAGE) "image/webp" else "video/mp4"
        }
        return relPath to mime
    }

    /**
     * Returns cached stats for the folder if a manifest has been loaded.
     */
    fun peekFolderStats(remote: String, folderPath: String): FolderCacheStatus {
        val manifest = manifestsByFolder[folderKey(remote, folderPath)]
        return buildStatusFromManifest(remote, folderPath, manifest, isSyncing = false)
    }

    /**
     * Lightweight read of `.img/.manifest.json` so cached thumbnails are immediately available
     * even before a write sync runs or when [folderEntries] predated `.img` creation.
     */
    suspend fun loadManifestIfPresent(
        remote: String,
        folderPath: String,
        folderEntries: List<FileEntry>
    ): MediaCacheManifest? = withContext(ioDispatcher) {
        if (RcloneConfigHelper.isInsideMediaCachePath(folderPath)) return@withContext null
        val hasCacheDir = folderEntries.any { RcloneConfigHelper.isHiddenMediaCacheFolder(it) }
        val hasMedia = folderEntries.any { RcloneConfigHelper.isCacheableMediaEntry(it) }
        val key = folderKey(remote, folderPath)
        if (!hasCacheDir && !hasMedia) {
            manifestsByFolder.remove(key)
            return@withContext null
        }
        val manifestPath = RcloneConfigHelper.joinPath(
            RcloneConfigHelper.mediaCacheDirPath(folderPath),
            RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME
        )
        val parsed = runCatching {
            val raw = backend.readText(remote, manifestPath, maxBytes = 4L * 1024 * 1024)
            json.decodeFromString<MediaCacheManifest>(raw)
        }.getOrNull()

        if (parsed != null) {
            manifestsByFolder[key] = parsed
        } else if (!hasCacheDir) {
            manifestsByFolder.remove(key)
        }
        parsed
    }

    /**
     * Loads any existing `<folderPath>/.img/.manifest.json` immediately on folder entry
     * (without triggering compression or requiring caching to be enabled) so frame-1
     * thumbnails in Grid/List/Image Viewer can reuse `.img` previews immediately without flicker.
     */
    suspend fun loadExistingManifestFast(
        remote: String,
        folderPath: String,
        folderEntries: List<FileEntry>
    ): MediaCacheManifest = withContext(ioDispatcher) {
        val clean = folderPath.trim().trim('/')
        if (RcloneConfigHelper.isInsideMediaCachePath(clean)) return@withContext MediaCacheManifest()
        val key = folderKey(remote, clean)
        manifestsByFolder[key]?.let { return@withContext it }
        if (folderEntries.none { RcloneConfigHelper.isHiddenMediaCacheFolder(it) }) {
            return@withContext MediaCacheManifest()
        }
        // Copies that an older version left on this device are ignored.
        if (isLocalStorage(remote)) return@withContext MediaCacheManifest()
        val mutex = manifestMutexes.computeIfAbsent(key) { Mutex() }
        mutex.withLock {
            manifestsByFolder[key]?.let { return@withLock it }
            loadManifestIfPresent(remote, clean, folderEntries) ?: MediaCacheManifest()
        }
    }

    /**
     * Synchronizes `<folderPath>/.img` on [remote] against [folderEntries] using [config].
     * Safe to invoke automatically whenever a folder is opened; serializes per folder and
     * respects coroutine cancellation.
     */
    suspend fun syncFolder(
        remote: String,
        folderPath: String,
        folderEntries: List<FileEntry>,
        config: MediaCacheConfig,
        forceRetryReadOnly: Boolean = false,
        preemptFlag: AtomicBoolean? = null,
        onManifestUpdated: (MediaCacheManifest) -> Unit = {},
        onProgress: (FolderCacheStatus) -> Unit = {}
    ): FolderCacheStatus {
        val normalizedConfig = config.normalized()
        val cleanPath = folderPath.trim().trim('/')
        if (!mayCache(remote, cleanPath, normalizedConfig)) {
            return FolderCacheStatus(remote = remote, folderPath = cleanPath)
        }

        if (forceRetryReadOnly) {
            readOnlyRemotes.remove(remote)
        }
        if (remote in readOnlyRemotes) {
            loadManifestIfPresent(remote, cleanPath, folderEntries)
            val status = buildStatusFromManifest(
                remote = remote,
                folderPath = cleanPath,
                manifest = manifestsByFolder[folderKey(remote, cleanPath)],
                isSyncing = false,
                readOnlySkipped = true
            )
            onProgress(status)
            return status
        }

        val key = folderKey(remote, cleanPath)
        val mutex = folderMutexes.computeIfAbsent(key) { Mutex() }

        return mutex.withLock {
            withContext(ioDispatcher) {
                syncFolderLocked(
                    remote = remote,
                    folderPath = cleanPath,
                    folderEntries = folderEntries,
                    config = normalizedConfig,
                    preemptFlag = preemptFlag,
                    onManifestUpdated = onManifestUpdated,
                    onProgress = onProgress
                )
            }
        }
    }

    /**
     * Deletes `<folderPath>/.img` and clears in-memory manifest metadata for this folder.
     */
    suspend fun clearFolderCache(remote: String, folderPath: String): Boolean = withContext(ioDispatcher) {
        val cleanPath = folderPath.trim().trim('/')
        if (RcloneConfigHelper.isInsideMediaCachePath(cleanPath)) return@withContext false
        val key = folderKey(remote, cleanPath)
        val mutex = folderMutexes.computeIfAbsent(key) { Mutex() }
        mutex.withLock {
            val cacheDirPath = RcloneConfigHelper.mediaCacheDirPath(cleanPath)
            val deleted = runCatching {
                backend.delete(remote, cacheDirPath, isDir = true)
                true
            }.getOrDefault(false)
            manifestsByFolder.remove(key)
            deleted
        }
    }

    private suspend fun syncFolderLocked(
        remote: String,
        folderPath: String,
        folderEntries: List<FileEntry>,
        config: MediaCacheConfig,
        preemptFlag: AtomicBoolean?,
        onManifestUpdated: (MediaCacheManifest) -> Unit,
        onProgress: (FolderCacheStatus) -> Unit
    ): FolderCacheStatus {
        val key = folderKey(remote, folderPath)
        val cacheDirPath = RcloneConfigHelper.mediaCacheDirPath(folderPath)
        val manifestPath = RcloneConfigHelper.joinPath(cacheDirPath, RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME)
        val hasCacheDir = folderEntries.any { RcloneConfigHelper.isHiddenMediaCacheFolder(it) }
        val mediaEntries = folderEntries.filter { RcloneConfigHelper.isCacheableMediaEntry(it) }

        // No images or videos in this folder.
        if (mediaEntries.isEmpty()) {
            if (hasCacheDir) {
                // Clean up stale .img directory when all images/videos were removed from the folder.
                runCatching { backend.delete(remote, cacheDirPath, isDir = true) }
                manifestsByFolder.remove(key)
                onManifestUpdated(MediaCacheManifest())
            }
            val emptyStatus = FolderCacheStatus(remote = remote, folderPath = folderPath)
            onProgress(emptyStatus)
            return emptyStatus
        }

        // Always probe remote `.img` directly (even if caller's folderEntries snapshot predated `.img` creation
        // or caching was toggled off/on without refreshing) so existing cached files are never re-encoded.
        val listResult = runCatching { backend.list(remote, cacheDirPath) }
        val existingCacheEntries: List<FileEntry> = listResult.getOrDefault(emptyList())
        val dirAlreadyExists = hasCacheDir || existingCacheEntries.isNotEmpty()
        val existingCacheFiles = existingCacheEntries.filterNot { it.isDir }.map { it.name }.toSet()

        val existingManifest: MediaCacheManifest = if (RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME in existingCacheFiles) {
            runCatching {
                val raw = backend.readText(remote, manifestPath, maxBytes = 4L * 1024 * 1024)
                json.decodeFromString<MediaCacheManifest>(raw)
            }.getOrDefault(MediaCacheManifest())
        } else {
            MediaCacheManifest()
        }

        // Publish existing manifest right away so up-to-date thumbnails paint immediately!
        if (existingManifest.entries.isNotEmpty()) {
            manifestsByFolder[key] = existingManifest
            onManifestUpdated(existingManifest)
        }

        val diff = computeFolderDiff(
            folderEntries = folderEntries,
            existingManifest = existingManifest,
            existingCacheFiles = existingCacheFiles,
            config = config
        )

        if (!diff.hasWork) {
            val doneStatus = buildStatusFromManifest(remote, folderPath, existingManifest, isSyncing = false)
            onProgress(doneStatus)
            return doneStatus
        }

        // Ensure .img directory exists on remote; detect read-only remotes cleanly.
        if (!dirAlreadyExists) {
            val mkdirResult = runCatching { backend.mkdir(remote, cacheDirPath) }
            if (mkdirResult.isFailure) {
                val errMsg = mkdirResult.exceptionOrNull()?.message.orEmpty()
                if (isLikelyReadOnlyError(errMsg)) {
                    readOnlyRemotes.add(remote)
                }
                val failedStatus = buildStatusFromManifest(
                    remote = remote,
                    folderPath = folderPath,
                    manifest = existingManifest,
                    isSyncing = false,
                    readOnlySkipped = isLikelyReadOnlyError(errMsg),
                    lastError = errMsg.ifBlank { "Unable to create .img cache folder" }
                )
                onProgress(failedStatus)
                return failedStatus
            }
        }

        val workingEntries = LinkedHashMap(diff.upToDate)
        var dirtyManifest = diff.removedSourceNames.isNotEmpty() || diff.orphanCacheFiles.isNotEmpty()
        var processed = 0
        var lastError: String? = null

        onProgress(
            buildStatusFromManifest(
                remote = remote,
                folderPath = folderPath,
                manifest = MediaCacheManifest(entries = workingEntries),
                isSyncing = true,
                processedCount = 0,
                totalToProcess = diff.toProcess.size
            )
        )

        // Delete orphaned cache files from deleted/renamed/algorithm-changed sources.
        for (orphanName in diff.orphanCacheFiles) {
            currentCoroutineContext().ensureActive()
            val orphanPath = RcloneConfigHelper.joinPath(cacheDirPath, orphanName)
            runCatching { backend.delete(remote, orphanPath, isDir = false) }
        }

        val manifestMutex = manifestMutexes.computeIfAbsent(key) { Mutex() }

        try {
            for (entry in diff.toProcess) {
                currentCoroutineContext().ensureActive()
                if (preemptFlag?.get() == true) break

                // If another path (e.g. Image Viewer sequential strip) already cached this file while
                // this folder sync was running, reuse it instead of re-downloading/re-compressing.
                val expectedFp = if (RcloneConfigHelper.isImageEntry(entry)) {
                    config.imageSettingsFingerprint()
                } else {
                    config.videoSettingsFingerprint()
                }
                val concurrentRecord = manifestsByFolder[key]?.entries?.get(entry.name)
                if (concurrentRecord != null && concurrentRecord.matchesSource(entry, expectedFp)) {
                    workingEntries[entry.name] = concurrentRecord
                    processed++
                    continue
                }

                onProgress(
                    buildStatusFromManifest(
                        remote = remote,
                        folderPath = folderPath,
                        manifest = MediaCacheManifest(entries = workingEntries),
                        isSyncing = true,
                        processedCount = processed,
                        totalToProcess = diff.toProcess.size,
                        currentFileName = entry.name
                    )
                )

                val cachedResult = runCatching {
                    processSingleMediaEntry(
                        remote = remote,
                        cacheDirPath = cacheDirPath,
                        entry = entry,
                        config = config
                    )
                }

                cachedResult.onSuccess { record ->
                    if (record != null) {
                        val snapshot = manifestMutex.withLock {
                            workingEntries[entry.name] = record
                            val merged = LinkedHashMap(manifestsByFolder[key]?.entries ?: emptyMap())
                            merged.putAll(workingEntries)
                            MediaCacheManifest(
                                schemaVersion = MediaCacheManifest.CURRENT_SCHEMA_VERSION,
                                updatedAtMillis = nowMillis(),
                                entries = merged
                            ).also { manifestsByFolder[key] = it }
                        }
                        dirtyManifest = true
                        onManifestUpdated(snapshot)
                    }
                }.onFailure { err ->
                    if (err is CancellationException) throw err
                    lastError = "${entry.name}: ${err.message ?: "compression failed"}"
                    if (isLikelyReadOnlyError(err.message.orEmpty())) {
                        readOnlyRemotes.add(remote)
                    }
                }

                processed++

                // Save manifest incrementally every 3 files so partial work survives preemption/interruption.
                if (dirtyManifest && processed % 3 == 0) {
                    manifestMutex.withLock {
                        val merged = LinkedHashMap(manifestsByFolder[key]?.entries ?: emptyMap())
                        merged.putAll(workingEntries)
                        persistManifest(remote, manifestPath, merged)
                    }
                    dirtyManifest = false
                }

                if (remote in readOnlyRemotes || preemptFlag?.get() == true) break
            }
        } finally {
            // Always persist any completed entries even if preempted or cancelled mid-folder.
            if (dirtyManifest) {
                withContext(NonCancellable) {
                    manifestMutex.withLock {
                        val merged = LinkedHashMap(manifestsByFolder[key]?.entries ?: emptyMap())
                        for (rm in diff.removedSourceNames) merged.remove(rm)
                        merged.putAll(workingEntries)
                        val finalManifest = MediaCacheManifest(
                            schemaVersion = MediaCacheManifest.CURRENT_SCHEMA_VERSION,
                            updatedAtMillis = nowMillis(),
                            entries = merged
                        )
                        manifestsByFolder[key] = finalManifest
                        runCatching {
                            backend.writeText(remote, manifestPath, json.encodeToString(finalManifest))
                        }
                    }
                }
            }
        }

        val finalManifest = manifestMutex.withLock {
            val merged = LinkedHashMap(manifestsByFolder[key]?.entries ?: emptyMap())
            for (rm in diff.removedSourceNames) merged.remove(rm)
            merged.putAll(workingEntries)
            MediaCacheManifest(
                schemaVersion = MediaCacheManifest.CURRENT_SCHEMA_VERSION,
                updatedAtMillis = nowMillis(),
                entries = merged
            ).also { manifestsByFolder[key] = it }
        }
        onManifestUpdated(finalManifest)

        val finalStatus = buildStatusFromManifest(
            remote = remote,
            folderPath = folderPath,
            manifest = finalManifest,
            isSyncing = false,
            processedCount = processed,
            totalToProcess = diff.toProcess.size,
            readOnlySkipped = remote in readOnlyRemotes,
            lastError = lastError
        )
        onProgress(finalStatus)
        return finalStatus
    }

    /**
     * Caches a single image into `<folderPath>/.img` on demand (used by the built-in image viewer's
     * sequential thumbnail loader when `.img` caching is turned on). Reuses existing valid `.img`
     * entries without re-encoding and skips read-only remotes safely.
     */
    suspend fun cacheSingleImageIfNeeded(
        remote: String,
        folderPath: String,
        entry: FileEntry,
        config: MediaCacheConfig,
        sourceLocalFile: File? = null,
        onManifestUpdated: (MediaCacheManifest) -> Unit = {}
    ): CachedMediaEntry? = withContext(ioDispatcher) {
        val cfg = config.normalized()
        val cleanPath = folderPath.trim().trim('/')
        if (entry.isDir ||
            !RcloneConfigHelper.isImageEntry(entry) ||
            remote in readOnlyRemotes ||
            !mayCache(remote, cleanPath, cfg)
        ) {
            return@withContext null
        }

        val key = folderKey(remote, cleanPath)
        val expectedFp = cfg.imageSettingsFingerprint()
        val cacheDirPath = RcloneConfigHelper.mediaCacheDirPath(cleanPath)
        val manifestPath = RcloneConfigHelper.joinPath(cacheDirPath, RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME)
        val manifestMutex = manifestMutexes.computeIfAbsent(key) { Mutex() }

        // Check in-memory or remote `.img/.manifest.json` before touching files.
        var cachedRecord = manifestsByFolder[key]?.entries?.get(entry.name)
        if (cachedRecord == null) {
            val remoteList = runCatching { backend.list(remote, cacheDirPath) }.getOrNull()
            if (remoteList != null && remoteList.any { !it.isDir && it.name == RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME }) {
                val parsed = runCatching {
                    val raw = backend.readText(remote, manifestPath, maxBytes = 4L * 1024 * 1024)
                    json.decodeFromString<MediaCacheManifest>(raw)
                }.getOrNull()
                if (parsed != null) {
                    manifestMutex.withLock {
                        val merged = LinkedHashMap(parsed.entries)
                        manifestsByFolder[key]?.entries?.let { merged.putAll(it) }
                        manifestsByFolder[key] = parsed.copy(entries = merged)
                    }
                    cachedRecord = manifestsByFolder[key]?.entries?.get(entry.name)
                }
            }
        }
        if (cachedRecord != null && cachedRecord.matchesSource(entry, expectedFp)) {
            return@withContext cachedRecord
        }

        // Ensure `.img/` directory exists.
        val mkdirRes = runCatching { backend.mkdir(remote, cacheDirPath) }
        if (mkdirRes.isFailure) {
            val msg = mkdirRes.exceptionOrNull()?.message.orEmpty()
            if (isLikelyReadOnlyError(msg)) {
                readOnlyRemotes.add(remote)
            }
            return@withContext null
        }

        val recordResult = runCatching {
            processImageEntry(
                remote = remote,
                cacheDirPath = cacheDirPath,
                entry = entry,
                config = cfg,
                providedSourceFile = sourceLocalFile
            )
        }
        val record = recordResult.getOrElse { err ->
            if (err is CancellationException) throw err
            if (isLikelyReadOnlyError(err.message.orEmpty())) {
                readOnlyRemotes.add(remote)
            }
            return@withContext null
        }

        val updatedManifest = manifestMutex.withLock {
            val merged = LinkedHashMap(manifestsByFolder[key]?.entries ?: emptyMap())
            merged[entry.name] = record
            MediaCacheManifest(
                schemaVersion = MediaCacheManifest.CURRENT_SCHEMA_VERSION,
                updatedAtMillis = nowMillis(),
                entries = merged
            ).also { m ->
                manifestsByFolder[key] = m
                runCatching { backend.writeText(remote, manifestPath, json.encodeToString(m)) }
            }
        }
        onManifestUpdated(updatedManifest)
        record
    }

    private suspend fun persistManifest(
        remote: String,
        manifestPath: String,
        entries: Map<String, CachedMediaEntry>
    ) {
        val manifest = MediaCacheManifest(
            schemaVersion = MediaCacheManifest.CURRENT_SCHEMA_VERSION,
            updatedAtMillis = nowMillis(),
            entries = entries.toMap()
        )
        backend.writeText(remote, manifestPath, json.encodeToString(manifest))
    }

    private suspend fun processSingleMediaEntry(
        remote: String,
        cacheDirPath: String,
        entry: FileEntry,
        config: MediaCacheConfig
    ): CachedMediaEntry? {
        return if (RcloneConfigHelper.isImageEntry(entry)) {
            processImageEntry(remote, cacheDirPath, entry, config)
        } else if (RcloneConfigHelper.isVideoEntry(entry)) {
            processVideoEntry(remote, cacheDirPath, entry, config)
        } else {
            null
        }
    }

    private suspend fun processImageEntry(
        remote: String,
        cacheDirPath: String,
        entry: FileEntry,
        config: MediaCacheConfig,
        providedSourceFile: File? = null
    ): CachedMediaEntry {
        val outFileName = config.cachedImageFileName(entry.name)
        val tmpOut = File(workDir, "img_out_${UUID.randomUUID()}.${config.imageAlgorithm.fileExtension}")
        var downloadedTmp: File? = null

        try {
            val sourceFile = providedSourceFile?.takeIf { it.exists() && it.isFile && it.length() > 0L }
                ?: resolveOrDownloadSourceFile(remote, entry) { downloadedTmp = it }
            val compressed = compressor.compressImage(
                sourceFile = sourceFile,
                destFile = tmpOut,
                algorithm = config.imageAlgorithm,
                qualityPercent = config.imageQualityPercent,
                maxDimensionPx = config.imageMaxDimensionPx
            )
            val remoteDest = RcloneConfigHelper.joinPath(cacheDirPath, outFileName)
            backend.uploadLocal(compressed.outputFile.absolutePath, remote, remoteDest)

            return CachedMediaEntry(
                sourceName = entry.name,
                sourceSize = entry.size,
                sourceModTimeMillis = entry.modTimeMillis,
                mediaKind = MediaKind.IMAGE,
                cachedFileName = outFileName,
                cachedMimeType = compressed.mimeType,
                cachedSize = compressed.sizeBytes,
                settingsFingerprint = config.imageSettingsFingerprint(),
                updatedAtMillis = nowMillis()
            )
        } finally {
            tmpOut.delete()
            downloadedTmp?.delete()
        }
    }

    private suspend fun processVideoEntry(
        remote: String,
        cacheDirPath: String,
        entry: FileEntry,
        config: MediaCacheConfig
    ): CachedMediaEntry? {
        val shouldTranscodeFull = config.videoAlgorithm.transcodesFullVideo &&
            entry.size <= config.maxVideoSourceBytes

        val posterFileName = config.cachedVideoPosterFileName(entry.name)
        val posterExt = posterFileName.substringAfterLast('.', "webp")
        val tmpPoster = File(workDir, "vid_poster_${UUID.randomUUID()}.$posterExt")
        val tmpVideoOut = File(workDir, "vid_out_${UUID.randomUUID()}.${config.videoAlgorithm.fileExtension}")
        var downloadedTmp: File? = null

        try {
            var uploadedPosterName = ""
            var uploadedPosterSize = 0L
            var uploadedVideoName = ""
            var uploadedVideoMime = ""
            var uploadedVideoSize = 0L

            if (shouldTranscodeFull) {
                val sourceFile = resolveOrDownloadSourceFile(remote, entry) { downloadedTmp = it }

                // 1) Extract fast compressed poster frame from local file
                val poster = compressor.extractVideoPoster(
                    sourceFileOrUrl = sourceFile.absolutePath,
                    isHttpUrl = false,
                    destFile = tmpPoster,
                    imageAlgorithm = config.imageAlgorithm,
                    qualityPercent = config.imageQualityPercent,
                    maxDimensionPx = config.imageMaxDimensionPx
                )
                if (poster != null && poster.sizeBytes > 0L) {
                    backend.uploadLocal(
                        poster.outputFile.absolutePath,
                        remote,
                        RcloneConfigHelper.joinPath(cacheDirPath, posterFileName)
                    )
                    uploadedPosterName = posterFileName
                    uploadedPosterSize = poster.sizeBytes
                }

                // 2) Hardware-transcode compressed video
                val videoFileName = config.cachedVideoFileName(entry.name)
                val compressedVideo = compressor.compressVideo(
                    sourceFile = sourceFile,
                    destFile = tmpVideoOut,
                    algorithm = config.videoAlgorithm,
                    qualityPercent = config.videoQualityPercent,
                    maxWidthPx = config.videoMaxWidthPx
                )
                backend.uploadLocal(
                    compressedVideo.outputFile.absolutePath,
                    remote,
                    RcloneConfigHelper.joinPath(cacheDirPath, videoFileName)
                )
                uploadedVideoName = videoFileName
                uploadedVideoMime = compressedVideo.mimeType
                uploadedVideoSize = compressedVideo.sizeBytes
            } else {
                // Fast Thumbnail-Only mode (or oversized movie > maxVideoSourceSizeMb):
                // extract poster via direct local file OR localhost HTTP Byte-Range stream without downloading full video!
                val localFast = resolveExistingLocalOrOpenCacheFile(remote, entry)
                val poster = if (localFast != null) {
                    compressor.extractVideoPoster(
                        sourceFileOrUrl = localFast.absolutePath,
                        isHttpUrl = false,
                        destFile = tmpPoster,
                        imageAlgorithm = config.imageAlgorithm,
                        qualityPercent = config.imageQualityPercent,
                        maxDimensionPx = config.imageMaxDimensionPx
                    )
                } else {
                    val reg = backend.registerStream(remote, entry.path)
                    try {
                        compressor.extractVideoPoster(
                            sourceFileOrUrl = reg.url,
                            isHttpUrl = true,
                            destFile = tmpPoster,
                            imageAlgorithm = config.imageAlgorithm,
                            qualityPercent = config.imageQualityPercent,
                            maxDimensionPx = config.imageMaxDimensionPx
                        )
                    } finally {
                        runCatching { backend.revokeStream(reg.token) }
                    }
                }
                if (poster != null && poster.sizeBytes > 0L) {
                    backend.uploadLocal(
                        poster.outputFile.absolutePath,
                        remote,
                        RcloneConfigHelper.joinPath(cacheDirPath, posterFileName)
                    )
                    uploadedPosterName = posterFileName
                    uploadedPosterSize = poster.sizeBytes
                }
            }

            if (uploadedPosterName.isEmpty() && uploadedVideoName.isEmpty()) {
                return null
            }

            return CachedMediaEntry(
                sourceName = entry.name,
                sourceSize = entry.size,
                sourceModTimeMillis = entry.modTimeMillis,
                mediaKind = MediaKind.VIDEO,
                cachedFileName = uploadedVideoName,
                cachedMimeType = uploadedVideoMime,
                cachedSize = uploadedVideoSize,
                posterFileName = uploadedPosterName,
                posterSize = uploadedPosterSize,
                settingsFingerprint = config.videoSettingsFingerprint(),
                updatedAtMillis = nowMillis()
            )
        } finally {
            tmpPoster.delete()
            tmpVideoOut.delete()
            downloadedTmp?.delete()
        }
    }

    private fun resolveExistingLocalOrOpenCacheFile(remote: String, entry: FileEntry): File? {
        if (remote == "local" && localStorageRoot != null) {
            val localFile = ThumbnailCacheCore.resolveSafeLocalFile(localStorageRoot, entry.path)
            if (localFile != null && localFile.exists() && localFile.isFile && localFile.canRead()) {
                return localFile
            }
        }
        val openCached = File(openCacheDir, RcloneConfigHelper.cacheKeyFileName(remote, entry))
        if (openCached.exists() && openCached.length() > 0 && (entry.size <= 0 || openCached.length() == entry.size)) {
            return openCached
        }
        return null
    }

    private suspend fun resolveOrDownloadSourceFile(
        remote: String,
        entry: FileEntry,
        onTempCreated: (File) -> Unit
    ): File {
        resolveExistingLocalOrOpenCacheFile(remote, entry)?.let { return it }
        workDir.mkdirs()
        val ext = entry.name.substringAfterLast('.', "").take(8).replace(Regex("[^A-Za-z0-9]"), "")
        val suffix = if (ext.isNotEmpty()) ".$ext" else ".bin"
        val tmp = File(workDir, "src_${UUID.randomUUID()}$suffix")
        onTempCreated(tmp)
        backend.downloadLocal(remote, entry.path, tmp.absolutePath)
        if (!tmp.exists() || (entry.size > 0 && tmp.length() == 0L)) {
            throw IllegalStateException("Downloaded source file is empty")
        }
        return tmp
    }

    private fun buildStatusFromManifest(
        remote: String,
        folderPath: String,
        manifest: MediaCacheManifest?,
        isSyncing: Boolean,
        processedCount: Int = 0,
        totalToProcess: Int = 0,
        currentFileName: String = "",
        readOnlySkipped: Boolean = false,
        lastError: String? = null
    ): FolderCacheStatus {
        val entries = manifest?.entries?.values.orEmpty()
        return FolderCacheStatus(
            remote = remote,
            folderPath = folderPath,
            isSyncing = isSyncing,
            processedCount = processedCount,
            totalToProcess = totalToProcess,
            cachedItemCount = entries.size,
            totalOriginalBytes = entries.sumOf { it.sourceSize },
            totalCachedBytes = entries.sumOf { it.cachedSize + it.posterSize },
            currentFileName = currentFileName,
            readOnlySkipped = readOnlySkipped,
            lastError = lastError
        )
    }

    companion object {
        /**
         * Pure diff engine computing exactly which media files need compression/re-compression
         * and which cached files inside `.img/` are orphaned and should be garbage-collected.
         */
        fun computeFolderDiff(
            folderEntries: List<FileEntry>,
            existingManifest: MediaCacheManifest,
            existingCacheFiles: Set<String>,
            config: MediaCacheConfig
        ): FolderCacheDiff {
            val normalized = config.normalized()
            val mediaEntries = folderEntries
                .filter { RcloneConfigHelper.isCacheableMediaEntry(it) }
                .sortedWith(
                    compareBy<FileEntry> { !RcloneConfigHelper.isImageEntry(it) }
                        .thenBy(String.CASE_INSENSITIVE_ORDER) { it.name }
                )
            val mediaByName = mediaEntries.associateBy { it.name }

            val toProcess = mutableListOf<FileEntry>()
            val upToDate = linkedMapOf<String, CachedMediaEntry>()
            val expectedReferencedFiles = mutableSetOf<String>()

            for (entry in mediaEntries) {
                val isImage = RcloneConfigHelper.isImageEntry(entry)
                val expectedFp = if (isImage) {
                    normalized.imageSettingsFingerprint()
                } else {
                    normalized.videoSettingsFingerprint()
                }
                val record = existingManifest.entries[entry.name]
                val isRecordValid = record != null && record.matchesSource(entry, expectedFp) &&
                    hasRequiredCacheArtifacts(entry, record, existingCacheFiles, normalized)

                if (isRecordValid && record != null) {
                    upToDate[entry.name] = record
                    if (record.cachedFileName.isNotBlank()) expectedReferencedFiles += record.cachedFileName
                    if (record.posterFileName.isNotBlank()) expectedReferencedFiles += record.posterFileName
                } else {
                    toProcess += entry
                    if (isImage) {
                        expectedReferencedFiles += normalized.cachedImageFileName(entry.name)
                    } else {
                        expectedReferencedFiles += normalized.cachedVideoPosterFileName(entry.name)
                        if (normalized.videoAlgorithm.transcodesFullVideo && entry.size <= normalized.maxVideoSourceBytes) {
                            expectedReferencedFiles += normalized.cachedVideoFileName(entry.name)
                        }
                    }
                }
            }

            val removedSources = existingManifest.entries.keys.filter { it !in mediaByName }
            val orphanFiles = existingCacheFiles.filter { name ->
                name != RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME && name !in expectedReferencedFiles
            }.sorted()

            return FolderCacheDiff(
                toProcess = toProcess,
                upToDate = upToDate,
                orphanCacheFiles = orphanFiles,
                removedSourceNames = removedSources
            )
        }

        private fun hasRequiredCacheArtifacts(
            entry: FileEntry,
            record: CachedMediaEntry,
            existingCacheFiles: Set<String>,
            config: MediaCacheConfig
        ): Boolean {
            return if (record.mediaKind == MediaKind.IMAGE) {
                record.cachedFileName.isNotBlank() && record.cachedFileName in existingCacheFiles
            } else {
                val expectsFullVideo = config.videoAlgorithm.transcodesFullVideo &&
                    entry.size <= config.maxVideoSourceBytes
                val videoOk = if (expectsFullVideo) {
                    record.cachedFileName.isNotBlank() && record.cachedFileName in existingCacheFiles
                } else {
                    true
                }
                val posterOk = if (record.posterFileName.isNotBlank()) {
                    record.posterFileName in existingCacheFiles
                } else {
                    // For thumbnail-only videos, a poster must exist.
                    expectsFullVideo
                }
                videoOk && posterOk
            }
        }

        internal fun isLikelyReadOnlyError(message: String): Boolean {
            val lower = message.lowercase()
            return lower.contains("read-only") ||
                lower.contains("readonly") ||
                lower.contains("read only") ||
                lower.contains("permission denied") ||
                lower.contains("access denied") ||
                lower.contains("method not allowed") ||
                lower.contains("not supported") ||
                lower.contains("403") ||
                lower.contains("405")
        }
    }
}
