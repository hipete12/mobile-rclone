package com.mobilerclone.cache

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.JobLimiter
import com.mobilerclone.ui.ThumbnailCacheCore
import java.io.File
import java.security.MessageDigest
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlin.math.abs
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

/** The file or its folder was moved or deleted meanwhile. */
private class SourceGoneException : Exception("the file is gone")

/** The file can't be converted. Trying again would not help. */
private class BrokenSourceException(message: String) : Exception(message)

/** What [FolderMediaCacheManager.planFolder] found. */
sealed class Planned {
    /** Nothing to convert. */
    data class Done(val status: FolderCacheStatus) : Planned()
    data class Work(val plan: FolderPlan) : Planned()
}

/** The work to do in one folder. */
class FolderPlan internal constructor(
    val remote: String,
    val path: String,
    internal val diff: FolderCacheDiff,
    internal val refreshBefore: Long?,
    internal val firstMedia: FileEntry,
    internal val existingFiles: Set<String>,
    /** Records known when the plan was made. */
    internal val known: Map<String, CachedMediaEntry>,
    internal val madeAt: Long = System.nanoTime(),
    /** Doesn't begin at the top. */
    internal val anywhere: Boolean = false
) {
    val files: Int get() = diff.toProcess.size

    /**
     * For folders that nobody looks at. It doesn't begin at the top then, so that another client that
     * works on the same folder rarely takes the same files.
     */
    internal fun beginAnywhere(files: List<FileEntry> = diff.toProcess) = FolderPlan(
        remote, path, diff.copy(toProcess = files), refreshBefore, firstMedia, existingFiles, known, madeAt,
        anywhere = true
    )

    /** Whether a file got its copy after the plan was made, here or from another client. */
    internal fun isNews(entry: FileEntry, record: CachedMediaEntry) =
        record.describes(entry) && record != known[entry.name] &&
            (refreshBefore == null || record.updatedAtMillis >= refreshBefore)
}

data class RunOutcome(
    val status: FolderCacheStatus,
    /** Files that were not looked at because the work was stopped. */
    val left: Int,
    /** A file operation took the folder away. */
    val moved: Boolean
)

/** Paths that are being moved, renamed or deleted. */
class FileOperation internal constructor(private val paths: List<Pair<String, String>>) {
    fun affects(remote: String, path: String): Boolean =
        paths.any { (r, p) -> r == remote && CacheLocation(r, p).contains(remote, path) }
}

/** Work that is going on in one folder. Guarded by the manager, except for reading [revoked]. */
private class ActiveRun(val remote: String, val path: String) {
    /** Set for good once the folder is being moved or deleted. */
    @Volatile
    var revoked = false
        private set
    private var writes = 0
    private var idle: CompletableDeferred<Unit>? = null

    fun beginWrite(): Boolean {
        if (!revoked) writes++
        return !revoked
    }

    fun endWrite() {
        writes--
        if (writes == 0) idle?.complete(Unit)
    }

    /** Returns what to wait for while something is still being written. */
    fun revoke(): CompletableDeferred<Unit>? {
        revoked = true
        if (writes > 0 && idle == null) idle = CompletableDeferred()
        return idle
    }
}

/**
 * Files that could not be converted. They are not tried again until the user asks for it. Once they
 * failed after two starts of the app, it also waits a week over further starts.
 *
 * [file] stays on this device: another one may well be able to convert them. It contains hashes,
 * because names on an encrypted remote are private.
 */
private class FailedFiles(private val file: File) {
    @Serializable
    private class Failure(val starts: Int, val atMillis: Long)

    private val now = HashSet<String>()
    private val earlier = HashMap<String, Failure>()

    init {
        val time = System.currentTimeMillis()
        runCatching { Json.decodeFromString<Map<String, Failure>>(file.readText()) }.getOrNull()
            ?.filterValues { time - it.atMillis in 0 until WAIT_MILLIS }
            ?.let(earlier::putAll)
    }

    @Synchronized
    fun contains(remote: String, folder: String, entry: FileEntry): Boolean {
        val key = key(remote, folder, entry)
        return key in now || (earlier[key]?.starts ?: 0) >= 2
    }

    @Synchronized
    fun add(remote: String, folder: String, entry: FileEntry) {
        val key = key(remote, folder, entry)
        if (!now.add(key)) return
        earlier[key] = Failure((earlier[key]?.starts ?: 0) + 1, System.currentTimeMillis())
        save()
    }

    @Synchronized
    fun forgetFolder(remote: String, folder: String) {
        val prefix = folderHash(remote, folder) + "/"
        now.removeIf { it.startsWith(prefix) }
        if (earlier.keys.removeIf { it.startsWith(prefix) }) save()
    }

    private fun save() {
        runCatching { file.writeText(Json.encodeToString<Map<String, Failure>>(earlier)) }
    }

    private fun folderHash(remote: String, folder: String) = hash("$remote::$folder").take(16)

    private fun key(remote: String, folder: String, entry: FileEntry) =
        folderHash(remote, folder) + "/" + hash("${entry.name}|${entry.size}|${entry.modTimeMillis}").take(24)

    private fun hash(text: String) = MessageDigest.getInstance("SHA-256").digest(text.toByteArray())
        .joinToString("") { "%02x".format(it) }

    private companion object {
        const val WAIT_MILLIS = 7 * 24 * 60 * 60 * 1000L
    }
}

/** The file on this device that was uploaded. A [temporary] one is deleted once it is not needed. */
private class LocalCopy(val file: File, val temporary: Boolean) {
    val uploadedAt = System.currentTimeMillis()
    val size = file.length()
}

/** A folder while its files are being converted. */
private class OpenFolder(val run: ActiveRun) {
    val cacheDir = RcloneConfigHelper.mediaCacheDirPath(run.path)
    val creating = Mutex()
    var created = false

    /** Names of the copies that this client uploaded. */
    val stored: MutableSet<String> = ConcurrentHashMap.newKeySet()

    /** Another client makes copies in this folder too. */
    @Volatile
    var shared = false

    /** Fingerprints of new copies, until they are saved together with the manifest. */
    val newPrints = ConcurrentHashMap<String, PrintRecord>()
}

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

    private val workDir = File(workRootDir, "media_cache_work").apply {
        mkdirs()
        // Left over when the app was ended in the middle of a conversion.
        val yesterday = System.currentTimeMillis() - 24 * 60 * 60 * 1000L
        listFiles { file -> file.lastModified() < yesterday }?.forEach { it.delete() }
    }
    private val openCacheDir = File(workRootDir, "open_cache")
    private val folderMutexes = ConcurrentHashMap<String, Mutex>()
    private val manifestMutexes = ConcurrentHashMap<String, Mutex>()
    private val manifestsByFolder = ConcurrentHashMap<String, MediaCacheManifest>()
    private val readOnlyRemotes = ConcurrentHashMap.newKeySet<String>()

    private val failed = FailedFiles(File(workRootDir, "media_cache_failed.json"))
    private val jobs = JobLimiter(MediaCacheConfig.DEFAULT_PARALLEL_JOBS)

    /** Files that were uploaded from this device, by their folder and name. */
    private val localCopies = ConcurrentHashMap<Pair<String, String>, LocalCopy>()

    /** How often to look for copies that other clients made. Tests make it shorter. */
    @Volatile
    internal var lookEveryMillis = LOOK_EVERY_MILLIS

    private val access = Any()
    private val runs = mutableListOf<ActiveRun>()
    private val operations = mutableListOf<FileOperation>()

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
        "$remote::${folderPath.trim('/')}"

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
        return statusOf(remote, folderPath, manifest)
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
            val raw = backend.readText(remote, manifestPath, maxBytes = MAX_MANIFEST_BYTES)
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
        val clean = folderPath.trim('/')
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
     * Looks at a folder and its `.img` and lists what has to be converted. Reads only, except that
     * a left-over `.img` is deleted when the folder has no pictures or videos any more.
     *
     * Copies are valid whatever settings made them. With [refreshBefore], copies made before that
     * time are made again.
     */
    suspend fun planFolder(
        remote: String,
        folderPath: String,
        folderEntries: List<FileEntry>,
        config: MediaCacheConfig,
        retry: Boolean = false,
        refreshBefore: Long? = null,
        onManifestUpdated: (MediaCacheManifest) -> Unit = {}
    ): Planned = withContext(ioDispatcher) {
        val cfg = config.normalized()
        val path = folderPath.trim('/')
        val nothing = FolderCacheStatus(remote = remote, folderPath = path)
        if (!mayCache(remote, path, cfg)) return@withContext Planned.Done(nothing)
        val key = folderKey(remote, path)
        if (retry) {
            readOnlyRemotes.remove(remote)
            failed.forgetFolder(remote, path)
        }
        if (remote in readOnlyRemotes) {
            loadManifestIfPresent(remote, path, folderEntries)
            return@withContext Planned.Done(
                statusOf(remote, path, manifestsByFolder[key]).copy(readOnlySkipped = true)
            )
        }
        val run = registerRun(remote, path) ?: return@withContext Planned.Done(nothing)
        try {
            folderMutexes.computeIfAbsent(key) { Mutex() }.withLock {
                plan(run, folderEntries, cfg, refreshBefore, onManifestUpdated)
            }
        } finally {
            unregisterRun(run)
        }
    }

    private suspend fun plan(
        run: ActiveRun,
        folderEntries: List<FileEntry>,
        cfg: MediaCacheConfig,
        refreshBefore: Long?,
        onManifestUpdated: (MediaCacheManifest) -> Unit
    ): Planned {
        val remote = run.remote
        val path = run.path
        val key = folderKey(remote, path)
        val cacheDir = RcloneConfigHelper.mediaCacheDirPath(path)

        // No media in the folder: never create `.img`, and delete one that is left over.
        if (folderEntries.none { RcloneConfigHelper.isCacheableMediaEntry(it) }) {
            if (folderEntries.any { RcloneConfigHelper.isHiddenMediaCacheFolder(it) }) {
                writing(run) { ignoringErrors { backend.delete(remote, cacheDir, isDir = true) } }
                manifestsByFolder.remove(key)
                onManifestUpdated(MediaCacheManifest())
            }
            return Planned.Done(FolderCacheStatus(remote = remote, folderPath = path))
        }

        val expected = manifestsByFolder.containsKey(key) ||
            folderEntries.any { RcloneConfigHelper.isHiddenMediaCacheFolder(it) }
        val (existingFiles, manifest) = try {
            readCacheDir(remote, cacheDir, expected)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            return Planned.Done(statusOf(remote, path, manifestsByFolder[key]).copy(lastError = e.message))
        }
        val found = computeFolderDiff(folderEntries, manifest, existingFiles, cfg, refreshBefore)
        val diff = found.copy(toProcess = found.toProcess.filterNot { failed.contains(remote, path, it) })
        // Files that are waiting for a new copy keep showing the old one.
        val known = manifest.copy(entries = manifest.entries - diff.removedSourceNames.toSet() + diff.upToDate)
        if (known.entries.isEmpty()) {
            manifestsByFolder.remove(key)
        } else {
            manifestsByFolder[key] = known
            onManifestUpdated(known)
        }

        if (!diff.hasWork) return Planned.Done(statusOf(remote, path, known))
        return Planned.Work(
            FolderPlan(
                remote = remote,
                path = path,
                diff = diff,
                refreshBefore = refreshBefore,
                firstMedia = folderEntries.first { RcloneConfigHelper.isCacheableMediaEntry(it) },
                existingFiles = existingFiles.mapTo(HashSet()) { it.name },
                known = known.entries
            )
        )
    }

    /**
     * Converts the files of a plan, several at a time. [stop] ends the work after the files that
     * are being converted; everything finished is kept. [onFile] is called for every file done.
     */
    suspend fun runPlan(
        plan: FolderPlan,
        config: MediaCacheConfig,
        stop: AtomicBoolean,
        onManifestUpdated: (MediaCacheManifest) -> Unit = {},
        onProgress: (FolderCacheStatus) -> Unit = {},
        onFile: () -> Unit = {}
    ): RunOutcome = withContext(ioDispatcher) {
        val cfg = config.normalized()
        val total = plan.diff.toProcess.size
        val key = folderKey(plan.remote, plan.path)
        folderMutexes.computeIfAbsent(key) { Mutex() }.withLock {
            val run = registerRun(plan.remote, plan.path)
                ?: return@withLock RunOutcome(FolderCacheStatus(plan.remote, plan.path), left = total, moved = true)
            try {
                val folder = OpenFolder(run)
                for (orphan in plan.diff.orphanCacheFiles) {
                    if (stop.get()) break
                    val file = RcloneConfigHelper.joinPath(folder.cacheDir, orphan)
                    writing(run) { ignoringErrors { backend.delete(plan.remote, file, isDir = false) } }
                }

                val removed = plan.diff.removedSourceNames
                var unsaved = if (removed.isNotEmpty() || plan.diff.adopted > 0) 1 else 0
                var processed = 0
                var lastError: String? = null
                var witness = plan.firstMedia
                // Before anything is downloaded, to notice a read-only storage.
                try {
                    writing(run) { createCacheDir(folder, plan.firstMedia) }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    val message = e.message ?: "Unable to create .img cache folder"
                    lastError = message
                    if (isLikelyReadOnlyError(message)) readOnlyRemotes += plan.remote
                }
                fun status(syncing: Boolean) = statusOf(plan.remote, plan.path, manifestsByFolder[key]).copy(
                    isSyncing = syncing, processedCount = processed, totalToProcess = total, lastError = lastError
                )
                onProgress(status(syncing = true))

                val results = Mutex()
                val lookEvery = lookEveryMillis * 1_000_000
                var savedAt = System.nanoTime()
                // The plan may have waited for a long time.
                var lookedAt = plan.madeAt
                // Also after saving the manifest: every time if somebody else is here, and less and
                // less often if not. Of two manifests that are saved at the same time only one
                // remains, so the manifest alone doesn't tell what the others did.
                val saves = AtomicInteger()
                val hasSaved = AtomicBoolean()
                val waiting = WorkQueue(plan.diff.toProcess, plan.anywhere)
                fun mustStop() = stop.get() || run.revoked || plan.remote in readOnlyRemotes
                coroutineScope {
                    while (waiting.size > 0) {
                        jobs.acquire()
                        val entry = try {
                            if (mustStop()) null else {
                                // What other clients did may be known now.
                                var hasNews = hasSaved.getAndSet(false)
                                val lookNow = hasNews && (folder.shared || saves.get().countOneBits() == 1)
                                if (lookNow || System.nanoTime() - lookedAt >= lookEvery) {
                                    takeOver(folder, plan, cfg, onManifestUpdated)
                                    lookedAt = System.nanoTime()
                                    hasNews = true
                                }
                                if (hasNews && (folder.shared || plan.anywhere)) {
                                    waiting.spread()
                                    val records = manifestsByFolder[key]?.entries.orEmpty()
                                    val done = waiting.dropDone { file ->
                                        records[file.name]?.let { plan.isNews(file, it) } == true
                                    }
                                    if (done > 0) results.withLock {
                                        processed += done
                                        repeat(done) { onFile() }
                                        onProgress(status(syncing = true))
                                    }
                                }
                                waiting.take()
                            }
                        } catch (e: Throwable) {
                            jobs.release()
                            throw e
                        }
                        if (entry == null) {
                            jobs.release()
                            break
                        }
                        launch {
                            val record = try {
                                Result.success(convert(folder, plan, entry, cfg))
                            } catch (e: CancellationException) {
                                throw e
                            } catch (e: Exception) {
                                Result.failure(e)
                            } finally {
                                jobs.release()
                            }
                            results.withLock {
                                record.getOrNull()?.let {
                                    deleteReplaced(folder, plan, entry, it)
                                    onManifestUpdated(remember(key, entry.name, it))
                                    witness = entry
                                    unsaved++
                                }
                                when (val error = record.exceptionOrNull()) {
                                    null, is SourceGoneException -> Unit
                                    else -> {
                                        val message = error.message ?: "conversion failed"
                                        lastError = "${entry.name}: $message"
                                        if (error is BrokenSourceException) {
                                            failed.add(plan.remote, plan.path, entry)
                                        } else if (isLikelyReadOnlyError(message)) {
                                            readOnlyRemotes += plan.remote
                                        }
                                    }
                                }
                                processed++
                                onFile()
                                onProgress(status(syncing = true))
                                val saveAfter = saveAfter(saves.get(), folder.shared, waiting.size)
                                if (unsaved >= saveAfter || unsaved > 0 && System.nanoTime() - savedAt >= lookEvery) {
                                    saveManifest(folder, removed, witness)
                                    unsaved = 0
                                    savedAt = System.nanoTime()
                                    saves.incrementAndGet()
                                    hasSaved.set(true)
                                }
                            }
                        }
                    }
                }
                if (unsaved > 0) saveManifest(folder, removed, witness)

                if (run.revoked) manifestsByFolder.remove(key)
                val status = status(syncing = false).copy(readOnlySkipped = plan.remote in readOnlyRemotes)
                onProgress(status)
                RunOutcome(status, left = total - processed, moved = run.revoked)
            } finally {
                unregisterRun(run)
            }
        }
    }

    /**
     * Takes over the copies that other clients made in this folder since it was planned, so that they
     * are not made again. This is one request as long as nobody else works here.
     */
    private suspend fun takeOver(
        folder: OpenFolder,
        plan: FolderPlan,
        cfg: MediaCacheConfig,
        onManifestUpdated: (MediaCacheManifest) -> Unit
    ) {
        // A copy of the other client and an old one that has to be made again look the same.
        if (plan.refreshBefore != null) return
        val files = ignoringErrors { backend.list(plan.remote, folder.cacheDir) }.orEmpty().filter {
            !it.isDir && it.name != RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME && it.name !in folder.stored
        }.associateBy { it.name }
        val new = files - plan.existingFiles
        if (new.isEmpty()) return
        folder.shared = true
        val theirs = ignoringErrors { readManifest(plan.remote, folder.cacheDir) }?.entries.orEmpty()
        var found = false
        val manifest = manifestsByFolder.compute(folderKey(plan.remote, plan.path)) { _, old ->
            val ours = old?.entries.orEmpty()
            val records = HashMap<String, CachedMediaEntry>()
            for (entry in plan.diff.toProcess) {
                if (ours[entry.name] != plan.known[entry.name]) continue
                val record = theirs[entry.name]?.takeIf { it.describes(entry) && copiesExist(it, files) }
                    // A video has two copies, and maybe only the first one is there.
                    ?: if (RcloneConfigHelper.isImageEntry(entry)) adoptCopies(entry, new, cfg) else null
                if (record != null) records[entry.name] = record
            }
            found = records.isNotEmpty()
            if (found) MediaCacheManifest(updatedAtMillis = nowMillis(), entries = ours + records) else old
        }
        if (found && manifest != null) onManifestUpdated(manifest)
    }

    /**
     * Remembers that a file on a remote was uploaded from this device. Its copies are made from [file]
     * then, without downloading it again. A [temporary] file is moved away and kept until its folder is
     * done, unless there is little space.
     */
    fun addLocalCopy(remote: String, path: String, file: File, temporary: Boolean) {
        val clean = path.trim('/')
        val key = folderKey(remote, RcloneConfigHelper.parentPath(clean)) to clean.substringAfterLast('/')
        val copy = if (temporary) {
            val kept = localCopies.values.sumOf { if (it.temporary) it.size else 0L }
            workDir.mkdirs()
            if (kept + file.length() > MAX_KEPT_BYTES || workDir.usableSpace in 1 until MIN_FREE_BYTES) return
            val extension = clean.substringAfterLast('.', "bin").take(8).replace(Regex("[^A-Za-z0-9]"), "")
            val own = File(workDir, "uploaded_${UUID.randomUUID()}.$extension")
            if (!file.renameTo(own)) return
            LocalCopy(own, temporary = true)
        } else {
            LocalCopy(file, temporary = false)
        }
        localCopies.put(key, copy)?.takeIf { it.temporary }?.file?.delete()
    }

    /** The file on this device that this one was uploaded from, unless one of them changed. */
    private fun localCopy(remote: String, entry: FileEntry): File? {
        val folder = folderKey(remote, RcloneConfigHelper.parentPath(entry.path.trim('/')))
        val copy = localCopies[folder to entry.name] ?: return null
        val file = copy.file.takeIf { it.isFile && it.length() > 0L } ?: return null
        val time = file.lastModified()
        // Some storages can't keep the date of a file and report when it was uploaded.
        val isSame = file.length() == entry.size && time > 0L &&
            (abs(time - entry.modTimeMillis) <= MediaCacheManifest.MOD_TIME_TOLERANCE_MS ||
                entry.modTimeMillis in time..copy.uploadedAt + CLOCK_DIFFERENCE_MILLIS)
        return file.takeIf { isSame }
    }

    /** Deletes the temporary files that were kept for these folders. */
    suspend fun forgetUploads(which: (remote: String, path: String) -> Boolean) = withContext(ioDispatcher) {
        for ((place, copy) in localCopies.toMap()) {
            val folder = place.first
            if (!copy.temporary || !which(folder.substringBefore("::"), folder.substringAfter("::"))) continue
            // Not while a copy is made from it.
            folderMutexes.computeIfAbsent(folder) { Mutex() }.withLock {
                localCopies.remove(place, copy)
                copy.file.delete()
            }
        }
    }

    /**
     * The pictures and videos in a file or folder of the local storage, by their path below it. For a
     * file that path is empty.
     */
    suspend fun localMedia(path: String): Map<String, File> = withContext(ioDispatcher) {
        val root = localStorageRoot?.canonicalFile ?: return@withContext emptyMap()
        val top = File(root, path.trim('/')).canonicalFile
        if (!top.startsWith(root)) return@withContext emptyMap()
        top.walkTopDown()
            .filter { it.isFile && RcloneConfigHelper.isCacheableMediaEntry(mediaEntry(it.name)) }
            .associateBy { it.relativeTo(top).invariantSeparatorsPath }
    }

    /**
     * Makes the copies of the pictures in a folder that were uploaded from this device. Nothing is
     * downloaded. Returns false when [stop] ended it early.
     */
    suspend fun cacheUploaded(
        remote: String,
        folderPath: String,
        config: MediaCacheConfig,
        stop: AtomicBoolean,
        onManifestUpdated: (MediaCacheManifest) -> Unit
    ): Boolean {
        val path = folderPath.trim('/')
        if (!mayCache(remote, path, config)) return true
        val entries = ignoringErrors { backend.list(remote, path) } ?: return true
        val planned = planFolder(remote, path, entries, config, onManifestUpdated = onManifestUpdated)
        val plan = (planned as? Planned.Work)?.plan ?: return true
        val here = plan.diff.toProcess.filter {
            RcloneConfigHelper.isImageEntry(it) && localCopy(remote, it) != null
        }
        if (here.isEmpty()) return true
        return runPlan(plan.beginAnywhere(here), config, stop, onManifestUpdated).left == 0
    }

    /** Brings `.img` of one folder up to date: plans the work and does it. */
    suspend fun syncFolder(
        remote: String,
        folderPath: String,
        folderEntries: List<FileEntry>,
        config: MediaCacheConfig,
        forceRetryReadOnly: Boolean = false,
        onManifestUpdated: (MediaCacheManifest) -> Unit = {},
        onProgress: (FolderCacheStatus) -> Unit = {}
    ): FolderCacheStatus {
        val planned = planFolder(
            remote, folderPath, folderEntries, config, forceRetryReadOnly, onManifestUpdated = onManifestUpdated
        )
        return when (planned) {
            is Planned.Done -> planned.status.also(onProgress)
            is Planned.Work ->
                runPlan(planned.plan, config, AtomicBoolean(false), onManifestUpdated, onProgress).status
        }
    }

    /**
     * Deletes `<folderPath>/.img` and clears in-memory manifest metadata for this folder.
     */
    suspend fun clearFolderCache(remote: String, folderPath: String): Boolean = withContext(ioDispatcher) {
        val cleanPath = folderPath.trim('/')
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

    /**
     * Caches one picture right away, for the image viewer. Returns the copy, also when it was there
     * already.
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
        val path = folderPath.trim('/')
        if (entry.isDir ||
            !RcloneConfigHelper.isImageEntry(entry) ||
            remote in readOnlyRemotes ||
            !mayCache(remote, path, cfg)
        ) {
            return@withContext null
        }

        val key = folderKey(remote, path)
        val cacheDir = RcloneConfigHelper.mediaCacheDirPath(path)
        if (getCachedEntry(remote, path, entry.name) == null) {
            val (_, stored) = ignoringErrors { readCacheDir(remote, cacheDir, expected = true) }
                ?: return@withContext null
            if (stored.entries.isNotEmpty()) {
                manifestsByFolder.compute(key) { _, ours ->
                    stored.copy(entries = stored.entries + ours?.entries.orEmpty())
                }
            }
        }
        getCachedEntry(remote, path, entry.name)?.takeIf { it.describes(entry) }
            ?.let { return@withContext it }

        val run = registerRun(remote, path) ?: return@withContext null
        try {
            val folder = OpenFolder(run)
            val record = processImageEntry(folder, entry, cfg, sourceLocalFile)
            onManifestUpdated(remember(key, entry.name, record))
            saveManifest(folder, emptyList(), entry)
            record
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (e !is BrokenSourceException && isLikelyReadOnlyError(e.message.orEmpty())) readOnlyRemotes += remote
            null
        } finally {
            unregisterRun(run)
        }
    }

    /** Sets how many files are converted at the same time, over all folders. */
    fun setParallelJobs(limit: Int) = jobs.setLimit(limit)

    /**
     * Announces that these files or folders (remote to path) are about to be moved, renamed or
     * deleted. Work on them loses the right to write, and this returns once no write is under way
     * any more. New work on them starts only after [endFileOperation].
     */
    suspend fun beginFileOperation(paths: List<Pair<String, String>>): FileOperation {
        val operation = FileOperation(paths)
        val writes = synchronized(access) {
            operations += operation
            runs.filter { operation.affects(it.remote, it.path) }.mapNotNull { it.revoke() }
        }
        try {
            writes.awaitAll()
        } catch (e: CancellationException) {
            endFileOperation(operation)
            throw e
        }
        return operation
    }

    fun endFileOperation(operation: FileOperation) {
        // What was known about the old places is not true any more.
        manifestsByFolder.keys.removeIf {
            operation.affects(it.substringBefore("::"), it.substringAfter("::"))
        }
        synchronized(access) { operations -= operation }
    }

    /** Registers work on a folder. Null while a file operation is changing that folder. */
    private fun registerRun(remote: String, path: String): ActiveRun? = synchronized(access) {
        if (operations.any { it.affects(remote, path) }) null else ActiveRun(remote, path).also { runs += it }
    }

    private fun unregisterRun(run: ActiveRun) {
        synchronized(access) { runs -= run }
    }

    /** Every write to the storage goes through here. Null when the folder is being moved or deleted. */
    private suspend fun <T : Any> writing(run: ActiveRun, block: suspend () -> T?): T? {
        if (!synchronized(access) { run.beginWrite() }) return null
        try {
            return block()
        } finally {
            synchronized(access) { run.endWrite() }
        }
    }

    private suspend fun <T> ignoringErrors(block: suspend () -> T): T? = try {
        block()
    } catch (e: CancellationException) {
        throw e
    } catch (_: Exception) {
        null
    } catch (_: OutOfMemoryError) {
        null
    }

    /**
     * The files in `.img` and what the manifest says about them. Throws when this can't be told
     * right now. That is not the same as an empty cache, which would be made all over again.
     */
    private suspend fun readCacheDir(
        remote: String,
        cacheDir: String,
        expected: Boolean
    ): Pair<List<FileEntry>, MediaCacheManifest> {
        val files = try {
            backend.list(remote, cacheDir).filterNot { it.isDir }
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (expected && !isMissingError(e)) throw e
            emptyList()
        }
        val hasManifest = files.any { it.name == RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME }
        return files to if (hasManifest) readManifest(remote, cacheDir) else MediaCacheManifest()
    }

    /** A manifest that is missing or damaged counts as empty. */
    private suspend fun readManifest(remote: String, cacheDir: String): MediaCacheManifest {
        val path = RcloneConfigHelper.joinPath(cacheDir, RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME)
        val raw = try {
            backend.readText(remote, path, maxBytes = MAX_MANIFEST_BYTES)
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (isMissingError(e)) return MediaCacheManifest()
            throw e
        }
        return runCatching { json.decodeFromString<MediaCacheManifest>(raw) }.getOrDefault(MediaCacheManifest())
    }

    /** The storage answered, and there is no such file or folder. */
    private fun isMissingError(error: Exception): Boolean {
        val message = error.message.orEmpty()
        return listOf("not found", "no such file", "does not exist", "doesn't exist")
            .any { message.contains(it, ignoreCase = true) }
    }

    private fun remember(key: String, name: String, record: CachedMediaEntry): MediaCacheManifest =
        manifestsByFolder.compute(key) { _, old ->
            MediaCacheManifest(
                updatedAtMillis = nowMillis(),
                entries = old?.entries.orEmpty() + (name to record)
            )
        }!!

    /** Writes the manifest. Records that another device or app stored in the meantime are kept. */
    private suspend fun saveManifest(folder: OpenFolder, removed: List<String>, witness: FileEntry) {
        val remote = folder.run.remote
        val key = folderKey(remote, folder.run.path)
        val stored = ignoringErrors { readManifest(remote, folder.cacheDir) } ?: MediaCacheManifest()
        writing(folder.run) {
            // Another app may have moved the folder. Writing would bring it back.
            ignoringErrors { backend.stat(remote, witness.path) } ?: return@writing null
            val merged = manifestsByFolder.compute(key) { _, old ->
                val ours = old?.entries.orEmpty()
                // Two clients at the same speed make the same copies. Only the records differ then.
                if (stored.entries.any { (name, record) -> name !in removed && ours[name] != record }) folder.shared = true
                val theirs = stored.entries.filter { (name, record) ->
                    name !in removed && ours[name].let { it == null || it.updatedAtMillis < record.updatedAtMillis }
                }
                MediaCacheManifest(updatedAtMillis = nowMillis(), entries = ours + theirs)
            }!!
            val path = RcloneConfigHelper.joinPath(folder.cacheDir, RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME)
            ignoringErrors { backend.writeText(remote, path, json.encodeToString(merged)) }
            ignoringErrors { savePrints(folder, removed) }
        }
    }

    /** Adds the fingerprints of new copies to the ones that are there. */
    private suspend fun savePrints(folder: OpenFolder, removed: List<String>) {
        val prints = folder.newPrints.toMap()
        if (prints.isEmpty()) return
        val remote = folder.run.remote
        val dir = RcloneConfigHelper.joinPath(folder.cacheDir, ImageFingerprint.DIR)
        val path = RcloneConfigHelper.joinPath(dir, ImageFingerprint.FILE)
        val stored = try {
            val raw = backend.readText(remote, path, maxBytes = MAX_MANIFEST_BYTES)
            runCatching { json.decodeFromString<PrintFile>(raw).images }.getOrDefault(emptyMap())
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (!isMissingError(e)) throw e
            backend.mkdir(remote, dir)
            emptyMap()
        }
        val body = json.encodeToString(PrintFile(stored - removed.toSet() + prints))
        backend.writeText(remote, path, body)
        prints.forEach { (name, record) -> folder.newPrints.remove(name, record) }
    }

    /** Puts a finished copy into `.img`. */
    private suspend fun store(folder: OpenFolder, entry: FileEntry, copy: File, name: String) {
        val remote = folder.run.remote
        writing(folder.run) {
            createCacheDir(folder, entry)
            folder.stored += name
            backend.uploadLocal(copy.absolutePath, remote, RcloneConfigHelper.joinPath(folder.cacheDir, name))
        } ?: throw SourceGoneException()
    }

    /**
     * Makes sure that there is a `.img`. Converting takes a while: when [entry] is gone by now, its
     * folder may be too, and writing would bring that folder back.
     */
    private suspend fun createCacheDir(folder: OpenFolder, entry: FileEntry) {
        val remote = folder.run.remote
        ignoringErrors { backend.stat(remote, entry.path) } ?: throw SourceGoneException()
        folder.creating.withLock {
            if (!folder.created) backend.mkdir(remote, folder.cacheDir)
            folder.created = true
        }
    }

    /** Deletes older copies of a file that the new one does not overwrite, such as another format. */
    private suspend fun deleteReplaced(
        folder: OpenFolder,
        plan: FolderPlan,
        entry: FileEntry,
        record: CachedMediaEntry
    ) {
        val before = plan.known[entry.name]
        val old = possibleCopyNames(entry) + listOfNotNull(before?.cachedFileName, before?.posterFileName)
        for (name in old.toSet() - record.cachedFileName - record.posterFileName) {
            if (name !in plan.existingFiles) continue
            val file = RcloneConfigHelper.joinPath(folder.cacheDir, name)
            writing(folder.run) { ignoringErrors { backend.delete(plan.remote, file, isDir = false) } }
        }
    }

    /** Null when the image viewer cached this file in the meantime. */
    private suspend fun convert(
        folder: OpenFolder,
        plan: FolderPlan,
        entry: FileEntry,
        cfg: MediaCacheConfig
    ): CachedMediaEntry? {
        val current = getCachedEntry(plan.remote, plan.path, entry.name)
        if (current != null && plan.isNews(entry, current)) return null
        val record = if (RcloneConfigHelper.isImageEntry(entry)) {
            processImageEntry(folder, entry, cfg)
        } else {
            processVideoEntry(folder, entry, cfg)
        }
        localCopies.remove(folderKey(plan.remote, plan.path) to entry.name)
            ?.takeIf { it.temporary }?.file?.delete()
        return record
    }

    /** Failures of the converter are about the file, not about the storage. */
    private suspend fun <T> converting(block: suspend () -> T): T = try {
        block()
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        throw BrokenSourceException(e.message ?: "the file can't be converted")
    } catch (_: OutOfMemoryError) {
        // Says nothing about the file, so that it is tried again another time.
        throw IllegalStateException("not enough memory to convert it")
    }

    private suspend fun <T> withTempFile(prefix: String, extension: String, block: suspend (File) -> T): T {
        workDir.mkdirs()
        val file = File(workDir, "${prefix}_${UUID.randomUUID()}.$extension")
        try {
            return block(file)
        } finally {
            file.delete()
        }
    }

    /** Gives [block] the file from this device, or a temporary download of it. */
    private suspend fun <T> withSourceFile(remote: String, entry: FileEntry, block: suspend (File) -> T): T {
        resolveExistingLocalOrOpenCacheFile(remote, entry)?.let { return block(it) }
        val extension = entry.name.substringAfterLast('.', "").take(8).replace(Regex("[^A-Za-z0-9]"), "")
        return withTempFile("src", extension.ifEmpty { "bin" }) { file ->
            backend.downloadLocal(remote, entry.path, file.absolutePath)
            if (!file.exists() || (entry.size > 0 && file.length() == 0L)) {
                throw IllegalStateException("Downloaded source file is empty")
            }
            block(file)
        }
    }

    private suspend fun processImageEntry(
        folder: OpenFolder,
        entry: FileEntry,
        config: MediaCacheConfig,
        localSource: File? = null
    ): CachedMediaEntry = withTempFile("img_out", config.imageAlgorithm.fileExtension) { out ->
        var print: ImagePrint? = null
        val compress: suspend (File) -> CompressedOutput = { source ->
            converting {
                compressor.compressImage(
                    sourceFile = source,
                    destFile = out,
                    algorithm = config.imageAlgorithm,
                    qualityPercent = config.imageQualityPercent,
                    maxDimensionPx = config.imageMaxDimensionPx
                )
            }.also { copy ->
                print = ignoringErrors { compressor.fingerprint(copy.outputFile, source) }
            }
        }
        val usable = localSource?.takeIf { it.isFile && it.length() > 0L }
        val copy = if (usable != null) compress(usable) else withSourceFile(folder.run.remote, entry, compress)
        val name = config.cachedImageFileName(entry.name)
        store(folder, entry, copy.outputFile, name)
        val made = nowMillis()
        print?.let {
            folder.newPrints[entry.name] =
                PrintRecord(entry.size, entry.modTimeMillis, made, it.print, it.width, it.height)
        }
        CachedMediaEntry(
            sourceName = entry.name,
            sourceSize = entry.size,
            sourceModTimeMillis = entry.modTimeMillis,
            mediaKind = MediaKind.IMAGE,
            cachedFileName = name,
            cachedMimeType = copy.mimeType,
            cachedSize = copy.sizeBytes,
            settingsFingerprint = config.imageSettingsFingerprint(),
            updatedAtMillis = made
        )
    }

    private suspend fun processVideoEntry(
        folder: OpenFolder,
        entry: FileEntry,
        config: MediaCacheConfig
    ): CachedMediaEntry {
        val remote = folder.run.remote
        val record = CachedMediaEntry(
            sourceName = entry.name,
            sourceSize = entry.size,
            sourceModTimeMillis = entry.modTimeMillis,
            mediaKind = MediaKind.VIDEO,
            settingsFingerprint = config.videoSettingsFingerprint(),
            updatedAtMillis = nowMillis()
        )
        if (config.videoAlgorithm.transcodesFullVideo && entry.size <= config.maxVideoSourceBytes) {
            return withSourceFile(remote, entry) { source ->
                val withPoster = addPoster(folder, entry, config, record, source.absolutePath, isHttpUrl = false)
                try {
                    addConvertedVideo(folder, entry, config, withPoster, source)
                } catch (e: BrokenSourceException) {
                    // The poster alone is still useful.
                    withPoster.takeIf { it.posterFileName.isNotEmpty() } ?: throw e
                }
            }
        }

        // A video that is not converted is streamed for its poster, without a full download.
        val local = resolveExistingLocalOrOpenCacheFile(remote, entry)
        val done = if (local != null) {
            addPoster(folder, entry, config, record, local.absolutePath, isHttpUrl = false)
        } else {
            val stream = backend.registerStream(remote, entry.path)
            try {
                addPoster(folder, entry, config, record, stream.url, isHttpUrl = true)
            } finally {
                withContext(NonCancellable) { ignoringErrors { backend.revokeStream(stream.token) } }
            }
        }
        if (done.posterFileName.isEmpty()) throw BrokenSourceException("no picture could be read from the video")
        return done
    }

    private suspend fun addPoster(
        folder: OpenFolder,
        entry: FileEntry,
        config: MediaCacheConfig,
        record: CachedMediaEntry,
        source: String,
        isHttpUrl: Boolean
    ): CachedMediaEntry {
        val name = config.cachedVideoPosterFileName(entry.name)
        return withTempFile("vid_poster", name.substringAfterLast('.', "webp")) { out ->
            val poster = ignoringErrors {
                compressor.extractVideoPoster(
                    sourceFileOrUrl = source,
                    isHttpUrl = isHttpUrl,
                    destFile = out,
                    imageAlgorithm = config.imageAlgorithm,
                    qualityPercent = config.imageQualityPercent,
                    maxDimensionPx = config.imageMaxDimensionPx
                )
            }?.takeIf { it.sizeBytes > 0L } ?: return@withTempFile record
            store(folder, entry, poster.outputFile, name)
            record.copy(posterFileName = name, posterSize = poster.sizeBytes)
        }
    }

    private suspend fun addConvertedVideo(
        folder: OpenFolder,
        entry: FileEntry,
        config: MediaCacheConfig,
        record: CachedMediaEntry,
        source: File
    ): CachedMediaEntry = withTempFile("vid_out", config.videoAlgorithm.fileExtension) { out ->
        val video = converting {
            compressor.compressVideo(
                sourceFile = source,
                destFile = out,
                algorithm = config.videoAlgorithm,
                qualityPercent = config.videoQualityPercent,
                maxWidthPx = config.videoMaxWidthPx
            )
        }
        val name = config.cachedVideoFileName(entry.name)
        store(folder, entry, video.outputFile, name)
        record.copy(cachedFileName = name, cachedMimeType = video.mimeType, cachedSize = video.sizeBytes)
    }

    private fun resolveExistingLocalOrOpenCacheFile(remote: String, entry: FileEntry): File? {
        if (remote == "local" && localStorageRoot != null) {
            val localFile = ThumbnailCacheCore.resolveSafeLocalFile(localStorageRoot, entry.path)
            if (localFile != null && localFile.exists() && localFile.isFile && localFile.canRead()) {
                return localFile
            }
        }
        localCopy(remote, entry)?.let { return it }
        val openCached = File(openCacheDir, RcloneConfigHelper.cacheKeyFileName(remote, entry))
        if (openCached.exists() && openCached.length() > 0 && (entry.size <= 0 || openCached.length() == entry.size)) {
            return openCached
        }
        return null
    }

    private fun statusOf(remote: String, folderPath: String, manifest: MediaCacheManifest?): FolderCacheStatus {
        val entries = manifest?.entries?.values.orEmpty()
        return FolderCacheStatus(
            remote = remote,
            folderPath = folderPath,
            cachedItemCount = entries.size,
            totalOriginalBytes = entries.sumOf { it.sourceSize },
            totalCachedBytes = entries.sumOf { it.cachedSize + it.posterSize }
        )
    }

    companion object {
        /** The manifest is saved after this many new copies, and at the end. */
        private const val SAVE_EVERY = 8

        /**
         * How often to look for copies that other clients made in the same folder. New copies are also
         * saved after this time, so that the others know about them.
         */
        private const val LOOK_EVERY_MILLIS = 20_000L

        /** Uploaded pictures that wait for their copy may take this much space. */
        private const val MAX_KEPT_BYTES = 512L * 1024 * 1024
        private const val MIN_FREE_BYTES = 256L * 1024 * 1024

        /** The clock of the storage may be a bit ahead. */
        private const val CLOCK_DIFFERENCE_MILLIS = 60_000L

        /** Room for the records of more than 100,000 files. */
        private const val MAX_MANIFEST_BYTES = 64L * 1024 * 1024

        /**
         * Compares a folder with its manifest and the files in `.img`.
         *
         * A copy counts as long as it was made from the file as it is now, with any settings. Copies
         * that no record mentions, for example because another device wrote its manifest at the same
         * time, are adopted when they are newer than their file.
         */
        fun computeFolderDiff(
            folderEntries: List<FileEntry>,
            existingManifest: MediaCacheManifest,
            existingCacheFiles: List<FileEntry>,
            config: MediaCacheConfig,
            refreshBefore: Long? = null
        ): FolderCacheDiff {
            val files = existingCacheFiles.associateBy { it.name }
            val mediaEntries = folderEntries
                .filter { RcloneConfigHelper.isCacheableMediaEntry(it) }
                .sortedWith(
                    compareBy<FileEntry> { !RcloneConfigHelper.isImageEntry(it) }
                        .thenBy(String.CASE_INSENSITIVE_ORDER) { it.name }
                )
            val toProcess = mutableListOf<FileEntry>()
            val upToDate = linkedMapOf<String, CachedMediaEntry>()
            var adopted = 0
            for (entry in mediaEntries) {
                val recorded = existingManifest.entries[entry.name]
                val record = if (recorded != null) {
                    recorded.takeIf {
                        it.describes(entry) && copiesExist(it, files) &&
                            (refreshBefore == null || it.updatedAtMillis >= refreshBefore)
                    }
                } else if (refreshBefore == null) {
                    adoptCopies(entry, files, config)?.also { adopted++ }
                } else {
                    null
                }
                if (record != null) upToDate[entry.name] = record else toProcess += entry
            }

            val names = mediaEntries.mapTo(HashSet()) { it.name }
            // Copies of files that are still there are never deleted here.
            val prefixes = names.mapTo(HashSet()) { MediaCacheConfig.sanitizeCachePrefix(it) }
            fun hasSource(file: String) = file.indices.any { file[it] == '.' && file.substring(0, it) in prefixes }
            return FolderCacheDiff(
                toProcess = toProcess,
                upToDate = upToDate,
                adopted = adopted,
                orphanCacheFiles = files.keys
                    .filter { it != RcloneConfigHelper.MEDIA_CACHE_MANIFEST_NAME && !hasSource(it) }
                    .sorted(),
                removedSourceNames = existingManifest.entries.keys.filter { it !in names }
            )
        }

        /** After how many new copies the manifest is saved. */
        private fun saveAfter(saves: Int, isShared: Boolean, waiting: Int) = when {
            // The fewer are left, the easier it is that two clients take the same one.
            isShared -> (waiting / 8).coerceIn(1, SAVE_EVERY)
            // Soon, to find out whether somebody else is here. The last one of these is any file.
            saves == 0 -> WorkQueue.PICK_ANY_EVERY
            else -> SAVE_EVERY
        }

        /** To tell from its name what kind of file it is. */
        internal fun mediaEntry(name: String) = FileEntry(
            name = name, path = name, size = 1L, mimeType = "", modTimeMillis = 0L, isDir = false
        )

        /** The copies a record names are really there. */
        private fun copiesExist(record: CachedMediaEntry, files: Map<String, FileEntry>): Boolean {
            val names = listOf(record.cachedFileName, record.posterFileName).filter { it.isNotBlank() }
            return names.isNotEmpty() && names.all { it in files }
        }

        /** Every name that a copy of this file can have, whatever the settings. */
        private fun possibleCopyNames(entry: FileEntry): List<String> {
            val prefix = MediaCacheConfig.sanitizeCachePrefix(entry.name)
            val endings = if (RcloneConfigHelper.isImageEntry(entry)) {
                listOf("webp", "jpg", "png")
            } else {
                listOf("mp4", "poster.webp", "poster.jpg")
            }
            return endings.map { "$prefix.$it" }
        }

        /** Makes a record for copies that no manifest mentions. */
        private fun adoptCopies(
            entry: FileEntry,
            files: Map<String, FileEntry>,
            config: MediaCacheConfig
        ): CachedMediaEntry? {
            val (posters, copies) = possibleCopyNames(entry)
                .mapNotNull { files[it] }
                .filter { it.size > 0 && it.modTimeMillis >= entry.modTimeMillis }
                .partition { !RcloneConfigHelper.isImageEntry(entry) && !it.name.endsWith(".mp4") }
            val copy = copies.maxByOrNull { it.modTimeMillis }
            val poster = posters.maxByOrNull { it.modTimeMillis }
            val isImage = RcloneConfigHelper.isImageEntry(entry)
            if ((if (isImage) copy else poster) == null) return null
            return CachedMediaEntry(
                sourceName = entry.name,
                sourceSize = entry.size,
                sourceModTimeMillis = entry.modTimeMillis,
                mediaKind = if (isImage) MediaKind.IMAGE else MediaKind.VIDEO,
                cachedFileName = copy?.name.orEmpty(),
                cachedMimeType = when (copy?.name?.substringAfterLast('.')) {
                    null -> ""
                    "webp" -> "image/webp"
                    "jpg" -> "image/jpeg"
                    "png" -> "image/png"
                    else -> "video/mp4"
                },
                cachedSize = copy?.size ?: 0L,
                posterFileName = poster?.name.orEmpty(),
                posterSize = poster?.size ?: 0L,
                settingsFingerprint =
                    if (isImage) config.imageSettingsFingerprint() else config.videoSettingsFingerprint(),
                updatedAtMillis = listOfNotNull(copy, poster).maxOf { it.modTimeMillis }
            )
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
