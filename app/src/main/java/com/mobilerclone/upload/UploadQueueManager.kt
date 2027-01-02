package com.mobilerclone.upload

import com.mobilerclone.JobHold
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.cache.MediaCacheManifest
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.JobLimiter
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.TransferJob
import com.mobilerclone.rclone.TransferLimits
import com.mobilerclone.tags.TagKeeper
import com.mobilerclone.tags.UnreadableTagsException
import com.mobilerclone.tags.attempt
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.ConcurrentLinkedQueue
import java.util.concurrent.ConcurrentSkipListMap
import java.util.concurrent.atomic.AtomicInteger
import kotlin.coroutines.coroutineContext
import kotlin.math.abs

interface UploadSourceBridge {
    data class DiscoveredTree(
        val rootName: String,
        val dirs: List<String>,
        val files: List<DiscoveredFile>
    )

    data class DiscoveredFile(
        val displayName: String,
        val relativePath: String,
        val sizeBytes: Long,
        val contentUri: String = "",
        val localPath: String = "",
        val lastModifiedMillis: Long = 0L
    )

    fun takePersistablePermission(uriString: String) {}
    fun takePersistableWritePermission(uriString: String) {}
    fun discoverSafTree(treeUriString: String): DiscoveredTree
    fun discoverSafFiles(uriStrings: List<String>): List<DiscoveredFile>
    fun copyUriToFile(uriString: String, destFile: File): Long
    fun copyFileToSafTree(localFile: File, treeUriString: String, relativePath: String): Long =
        throw UnsupportedOperationException("SAF tree download unavailable")

    /** Null when there is no such file. */
    fun readFromSafTree(treeUriString: String, relativePath: String): ByteArray? = null
    fun localStorageFile(relPath: String): File?
}

sealed interface UploadQueueEvent {
    data class BatchCompleted(val batch: UploadBatch) : UploadQueueEvent
    data class BatchNotice(val message: String, val isError: Boolean = false) : UploadQueueEvent
}

/** Hears about files that have arrived on a remote. */
interface UploadListener {
    /**
     * [isNew] is false when the same file was there already. A [temporary] file is deleted after this
     * call, unless it was moved away.
     */
    fun onUploaded(remote: String, path: String, file: File, temporary: Boolean, isNew: Boolean)

    /** Nothing more is uploaded to [remote] for now. */
    fun onUploadsFinished(remote: String)
}

/**
 * Process-scoped persistent upload queue that:
 * 1. Discovers folders/files and stages SAF content into app-private storage upfront ("prepare first").
 * 2. Keeps running across Activity/Compose lifecycle changes and app backgrounding.
 * 3. Persists per-file progress on disk so interrupted uploads resume from where they left off
 *    without re-uploading completed files or flooding Transfers with individual file cards.
 */
class UploadQueueManager(
    private val backend: RcloneBackend,
    private val sourceBridge: UploadSourceBridge,
    storageRootDir: File,
    private val onNeedForegroundService: () -> Unit = {},
    private val dispatcher: CoroutineDispatcher = Dispatchers.IO,
    private val minStagingHeadroomBytes: Long = 128L * 1024L * 1024L,
    private val retryDelaysMs: List<Long> = listOf(1500L, 4000L),
    private val listener: UploadListener? = null,
    private val copies: UploadCopies? = null,
    tagKeeper: TagKeeper? = null,
    /** Batches wait while this is set, and go on by themselves. */
    private val hold: StateFlow<JobHold?> = MutableStateFlow(null)
) {
    private val tags = tagKeeper?.let { TransferTags(it, sourceBridge) }
    private val scope = CoroutineScope(SupervisorJob() + dispatcher)
    private val batchesDir = File(storageRootDir, "upload_batches").apply { mkdirs() }
    private val stagingRootDir = File(storageRootDir, "upload_staging").apply { mkdirs() }
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true; prettyPrint = false }

    private val stateMutex = Mutex()
    private val batchMap = LinkedHashMap<String, UploadBatch>()
    private val pauseRequested = ConcurrentHashMap<String, Boolean>()
    private val cancelRequested = ConcurrentHashMap<String, Boolean>()

    /** The batch that is being transferred. */
    private val runs = ConcurrentHashMap<String, BatchRun>()
    private val uploadSlots = JobLimiter(TransferLimits.DEFAULT)
    private val downloadSlots = JobLimiter(TransferLimits.DEFAULT)
    private val wakeupChannel = Channel<Unit>(Channel.CONFLATED)

    private val _batches = MutableStateFlow<List<UploadBatch>>(emptyList())
    val batches: StateFlow<List<UploadBatch>> = _batches.asStateFlow()

    private val _events = MutableSharedFlow<UploadQueueEvent>(extraBufferCapacity = 32)
    val events: SharedFlow<UploadQueueEvent> = _events.asSharedFlow()

    @Volatile
    private var engineReady = false

    @Volatile
    private var workerStarted = false

    init {
        loadPersistedBatchesFromDisk()
        if (copies != null) scope.launch { followCopies(copies) }
        scope.launch { hold.collect { wakeupChannel.trySend(Unit) } }
    }

    /** Keeps the numbers of cached pictures up to date, also after an upload is over. */
    private suspend fun followCopies(copies: UploadCopies) = coroutineScope {
        val news = ConcurrentHashMap<Pair<String, String>, MediaCacheManifest>()
        val wake = Channel<Unit>(Channel.CONFLATED)
        launch {
            copies.manifests.collect { (remote, folder, manifest) ->
                news[remote to folder.trim('/')] = manifest
                wake.trySend(Unit)
            }
        }
        launch { copies.config.collect { wake.trySend(Unit) } }
        launch { copies.isWorking.collect { wake.trySend(Unit) } }
        val unsaved = HashSet<String>()
        while (true) {
            // Saving takes long for many files, so it waits until there is nothing new for a while.
            if (unsaved.isEmpty()) wake.receive() else if (withTimeoutOrNull(3000) { wake.receive() } == null) {
                stateMutex.withLock {
                    unsaved.forEach { id -> batchMap[id]?.let(::saveBatchLocked) }
                }
                unsaved.clear()
                continue
            }
            val latest = news.keys.toList().mapNotNull { key -> news.remove(key)?.let { key to it } }
            stateMutex.withLock {
                for (batch in batchMap.values.toList()) {
                    if (!batch.followsCopies || batch.isDownload) continue
                    val marked = latest.filter { (place, _) -> place.first == batch.dstRemote }
                        .fold(batch) { now, (place, manifest) -> markCached(now, place.second, manifest) }
                    val counted = countCopies(marked, copies)
                    if (counted == batch) continue
                    batchMap[batch.id] = counted
                    unsaved += batch.id
                }
                if (unsaved.isNotEmpty()) publishBatchesLocked()
            }
            // Every copy is announced, which is more often than anybody can read it.
            delay(300)
        }
    }

    /** Applies right away. With a smaller number, files in transfer are still finished. */
    fun setTransferLimits(limits: TransferLimits) {
        uploadSlots.setLimit(limits.uploads)
        downloadSlots.setLimit(limits.downloads)
    }

    fun hasActiveBatches(): Boolean = _batches.value.any { it.isActive }

    suspend fun onEngineReady() {
        stateMutex.withLock {
            engineReady = true
            if (!workerStarted) {
                workerStarted = true
                scope.launch { runWorkerLoop() }
            }
            var resumedAny = false
            for ((id, batch) in batchMap.toList()) {
                val normalizedItems = batch.items.map { item ->
                    if (item.status == UploadItemStatus.UPLOADING) {
                        val hasStaged = item.stagedPath.isNotBlank() && File(item.stagedPath).exists()
                        item.copy(status = if (hasStaged) UploadItemStatus.STAGED else UploadItemStatus.PENDING)
                    } else {
                        item
                    }
                }
                val recomputed = recomputeMetrics(batch.copy(items = normalizedItems))
                when (recomputed.status) {
                    UploadBatchStatus.UPLOADING, UploadBatchStatus.QUEUED -> {
                        val remaining = recomputed.totalFiles - recomputed.completedFiles
                        val next = recomputed.copy(
                            status = if (recomputed.manifestPrepared) UploadBatchStatus.QUEUED else UploadBatchStatus.PREPARING,
                            activeFileName = "",
                            activeFileIndex = -1,
                            activeFileTransferredBytes = 0L,
                            activeFileTotalBytes = 0L,
                            speedBytesPerSec = 0.0,
                            statusDetail = if (recomputed.manifestPrepared && recomputed.completedFiles > 0) {
                                "Resuming (${recomputed.completedFiles}/${recomputed.totalFiles} files uploaded, $remaining remaining)…"
                            } else {
                                "Resuming upload…"
                            }
                        )
                        saveBatchLocked(next)
                        resumedAny = true
                    }
                    UploadBatchStatus.PREPARING -> {
                        val canAutoPrepare = recomputed.sourceKind == UploadSourceKind.LOCAL_ENTRIES ||
                            recomputed.sourceKind == UploadSourceKind.REMOTE_ENTRIES ||
                            (recomputed.sourceKind == UploadSourceKind.SAF_TREE && recomputed.sourceTreeUri.isNotBlank())
                        val next = if (recomputed.manifestPrepared) {
                            resumedAny = true
                            recomputed.copy(
                                status = UploadBatchStatus.QUEUED,
                                statusDetail = "Ready to continue (${recomputed.completedFiles}/${recomputed.totalFiles} ${recomputed.verbPast})"
                            )
                        } else if (canAutoPrepare) {
                            resumedAny = true
                            recomputed
                        } else {
                            recomputed.copy(
                                status = UploadBatchStatus.INTERRUPTED,
                                lastError = "Preparation was interrupted before finishing",
                                statusDetail = "Interrupted before transfer started"
                            )
                        }
                        saveBatchLocked(next)
                    }
                    else -> {
                        if (recomputed != batch) {
                            saveBatchLocked(recomputed)
                        }
                    }
                }
            }
            publishBatchesLocked()
            if (resumedAny) {
                runCatching { onNeedForegroundService() }
                wakeupChannel.trySend(Unit)
            }
        }
    }

    /** With [onlyChanged], files that are the same on the remote are skipped. Nothing is ever deleted. */
    fun enqueueSafFolder(
        treeUriString: String,
        dstRemote: String,
        dstDir: String,
        onlyChanged: Boolean = false
    ): String {
        sourceBridge.takePersistablePermission(treeUriString)
        val batchId = newBatchId()
        val initial = UploadBatch(
            id = batchId,
            title = if (onlyChanged) "Folder update" else "Folder upload",
            sourceKind = UploadSourceKind.SAF_TREE,
            dstRemote = dstRemote,
            dstDir = dstDir.trim('/'),
            remoteRoot = dstDir.trim('/'),
            sourceTreeUri = treeUriString,
            onlyChanged = onlyChanged,
            status = UploadBatchStatus.PREPARING,
            statusDetail = "Preparing folder ${if (onlyChanged) "update" else "upload"}…"
        )
        launchPrepareAndQueue(initial)
        return batchId
    }

    fun enqueueSafFiles(
        uriStrings: List<String>,
        dstRemote: String,
        dstDir: String,
        onlyChanged: Boolean = false
    ): String {
        if (uriStrings.isEmpty()) return ""
        uriStrings.forEach { sourceBridge.takePersistablePermission(it) }
        val batchId = newBatchId()
        val title = if (uriStrings.size == 1) "1 selected file" else "${uriStrings.size} selected files"
        val initial = UploadBatch(
            id = batchId,
            title = title,
            sourceKind = UploadSourceKind.SAF_FILES,
            dstRemote = dstRemote,
            dstDir = dstDir.trim('/'),
            remoteRoot = dstDir.trim('/'),
            sourceFileUris = uriStrings,
            onlyChanged = onlyChanged,
            totalFiles = uriStrings.size,
            status = UploadBatchStatus.PREPARING,
            statusDetail = "Preparing ${uriStrings.size} file(s)…"
        )
        launchPrepareAndQueue(initial)
        return batchId
    }

    fun enqueueLocalEntries(entries: List<FileEntry>, dstRemote: String, dstDir: String): String {
        if (entries.isEmpty()) return ""
        val batchId = newBatchId()
        val title = when {
            entries.size == 1 -> entries.first().name
            entries.count { it.isDir } > 0 -> "${entries.size} selected items"
            else -> "${entries.size} selected files"
        }
        val initial = UploadBatch(
            id = batchId,
            title = title,
            sourceKind = UploadSourceKind.LOCAL_ENTRIES,
            dstRemote = dstRemote,
            dstDir = dstDir.trim('/'),
            remoteRoot = dstDir.trim('/'),
            sourceLocalEntries = entries,
            status = UploadBatchStatus.PREPARING,
            statusDetail = "Preparing \"$title\"…"
        )
        launchPrepareAndQueue(initial)
        return batchId
    }

    fun enqueueRemoteDownload(
        srcRemote: String,
        srcDir: String,
        entries: List<FileEntry>,
        destLocalDirPath: String = "",
        destTreeUri: String = ""
    ): String {
        if (entries.isEmpty()) return ""
        if (destTreeUri.isNotBlank()) {
            sourceBridge.takePersistableWritePermission(destTreeUri)
        }
        val batchId = newBatchId()
        val title = when {
            entries.size == 1 -> entries.first().name
            entries.count { it.isDir } > 0 -> "${entries.size} selected items"
            else -> "${entries.size} selected files"
        }
        val destLabel = if (destLocalDirPath.isNotBlank()) {
            destLocalDirPath.substringAfterLast('/').ifBlank { "Device" }
        } else {
            "Selected folder"
        }
        val initial = UploadBatch(
            id = batchId,
            title = title,
            sourceKind = UploadSourceKind.REMOTE_ENTRIES,
            direction = TransferBatchDirection.DOWNLOAD,
            dstRemote = "local",
            dstDir = destLabel,
            remoteRoot = srcDir.trim('/'),
            srcRemote = srcRemote,
            srcDir = srcDir.trim('/'),
            sourceRemoteEntries = entries,
            destLocalDirPath = destLocalDirPath,
            destTreeUri = destTreeUri,
            status = UploadBatchStatus.PREPARING,
            statusDetail = "Scanning \"$title\" for download…"
        )
        launchPrepareAndQueue(initial)
        return batchId
    }

    fun pauseBatch(batchId: String) {
        scope.launch {
            pauseRequested[batchId] = true
            runs[batchId]?.let { stop(it) }
            stateMutex.withLock {
                val cur = batchMap[batchId] ?: return@withLock
                if (cur.isActive) {
                    saveBatchLocked(
                        cur.copy(
                            status = UploadBatchStatus.PAUSED,
                            activeFileName = "",
                            activeFileIndex = -1,
                            activeFileTransferredBytes = 0L,
                            activeFileTotalBytes = 0L,
                            speedBytesPerSec = 0.0,
                            statusDetail = "Paused (${cur.completedFiles}/${cur.totalFiles} files uploaded)"
                        )
                    )
                    publishBatchesLocked()
                }
            }
        }
    }

    fun resumeBatch(batchId: String) {
        scope.launch {
            pauseRequested.remove(batchId)
            cancelRequested.remove(batchId)
            var shouldPrepareFirst = false
            var started = false
            stateMutex.withLock {
                val cur = batchMap[batchId] ?: return@withLock
                if (cur.status == UploadBatchStatus.COMPLETED || cur.status == UploadBatchStatus.CANCELLED) {
                    return@withLock
                }
                val resetItems = cur.items.map { item ->
                    if (item.status == UploadItemStatus.FAILED || item.status == UploadItemStatus.UPLOADING) {
                        val hasStaged = item.stagedPath.isNotBlank() && File(item.stagedPath).exists()
                        item.copy(
                            status = if (hasStaged) UploadItemStatus.STAGED else UploadItemStatus.PENDING,
                            error = ""
                        )
                    } else {
                        item
                    }
                }
                shouldPrepareFirst = !cur.manifestPrepared || resetItems.any {
                    it.status != UploadItemStatus.COMPLETED &&
                        it.localSourcePath.isBlank() &&
                        (it.stagedPath.isBlank() || !File(it.stagedPath).exists())
                }
                val nextStatus = if (shouldPrepareFirst) UploadBatchStatus.PREPARING else UploadBatchStatus.QUEUED
                val updated = recomputeMetrics(
                    cur.copy(
                        items = resetItems,
                        status = nextStatus,
                        lastError = "",
                        activeFileName = "",
                        activeFileIndex = -1,
                        activeFileTransferredBytes = 0L,
                        activeFileTotalBytes = 0L,
                        speedBytesPerSec = 0.0,
                        statusDetail = if (cur.totalFiles > 0) {
                            "Resuming (${cur.completedFiles}/${cur.totalFiles} files uploaded)…"
                        } else {
                            "Preparing to resume…"
                        }
                    )
                )
                saveBatchLocked(updated)
                publishBatchesLocked()
                started = true
            }
            if (started) {
                runCatching { onNeedForegroundService() }
                if (shouldPrepareFirst) {
                    prepareBatchOnBackground(batchId)
                } else {
                    wakeupChannel.trySend(Unit)
                }
            }
        }
    }

    fun cancelBatch(batchId: String) {
        scope.launch {
            cancelRequested[batchId] = true
            pauseRequested.remove(batchId)
            runs[batchId]?.let { stop(it) }
            stateMutex.withLock {
                val cur = batchMap[batchId] ?: return@withLock
                val updated = cur.copy(
                    status = UploadBatchStatus.CANCELLED,
                    activeFileName = "",
                    activeFileIndex = -1,
                    activeFileTransferredBytes = 0L,
                    activeFileTotalBytes = 0L,
                    speedBytesPerSec = 0.0,
                    statusDetail = "Cancelled (${cur.completedFiles}/${cur.totalFiles} files uploaded)"
                )
                saveBatchLocked(updated)
                cleanupBatchStagingDir(batchId)
                publishBatchesLocked()
            }
        }
    }

    fun removeBatch(batchId: String) {
        scope.launch {
            cancelRequested[batchId] = true
            runs[batchId]?.let { stop(it) }
            stateMutex.withLock {
                batchMap.remove(batchId)
                File(batchesDir, "$batchId.json").delete()
                File(batchesDir, "$batchId.json.tmp").delete()
                cleanupBatchStagingDir(batchId)
                publishBatchesLocked()
            }
        }
    }

    fun clearFinishedBatches() {
        scope.launch {
            stateMutex.withLock {
                val toRemove = batchMap.values.filter { it.isFinished }.map { it.id }
                for (id in toRemove) {
                    batchMap.remove(id)
                    File(batchesDir, "$id.json").delete()
                    File(batchesDir, "$id.json.tmp").delete()
                    cleanupBatchStagingDir(id)
                }
                publishBatchesLocked()
            }
        }
    }

    fun shutdown() {
        scope.cancel()
    }

    private fun launchPrepareAndQueue(initial: UploadBatch) {
        pauseRequested.remove(initial.id)
        cancelRequested.remove(initial.id)
        scope.launch {
            stateMutex.withLock {
                saveBatchLocked(initial.copy(followsCopies = copies != null))
                publishBatchesLocked()
                if (engineReady && !workerStarted) {
                    workerStarted = true
                    scope.launch { runWorkerLoop() }
                }
            }
            runCatching { onNeedForegroundService() }
            prepareBatchOnBackground(initial.id)
        }
    }

    private suspend fun prepareBatchOnBackground(batchId: String) {
        try {
            val snap = stateMutex.withLock { batchMap[batchId] } ?: return
            if (cancelRequested[batchId] == true || pauseRequested[batchId] == true) return

            // Step 1: Build complete manifest upfront if not already built.
            var working = snap
            if (!working.manifestPrepared) {
                working = discoverManifest(working)
                if (cancelRequested[batchId] == true || pauseRequested[batchId] == true) return
                stateMutex.withLock {
                    if (batchMap[batchId]?.status == UploadBatchStatus.CANCELLED) return
                    saveBatchLocked(working)
                    publishBatchesLocked()
                }
            }

            if (working.onlyChanged) {
                working = markUnchangedItems(working)
                if (cancelRequested[batchId] == true || pauseRequested[batchId] == true) return
            }

            // Step 2: Stage SAF files upfront into private app storage so leaving the app or
            // provider permission revocation cannot interrupt later files.
            working = stagePendingSafItems(working)
            if (cancelRequested[batchId] == true || pauseRequested[batchId] == true) return

            // Wait until Go engine is initialized before creating remote directories & uploading.
            while (!engineReady && coroutineContext.isActive) {
                if (cancelRequested[batchId] == true || pauseRequested[batchId] == true) return
                delay(150)
            }

            // Step 3: Create all destination directories upfront.
            if (!working.dirsPrepared && working.dirsToCreate.isNotEmpty()) {
                if (working.isDownload) {
                    if (working.destLocalDirPath.isNotBlank()) {
                        for (relDir in working.dirsToCreate) {
                            if (cancelRequested[batchId] == true || pauseRequested[batchId] == true) return
                            File(working.destLocalDirPath, relDir).mkdirs()
                        }
                    }
                    working = updateBatch(working.id) { it.copy(dirsPrepared = true) } ?: working
                } else {
                    working = updateBatch(working.id) {
                        it.copy(statusDetail = "Creating ${it.dirsToCreate.size} folder(s) on ${it.dstRemote}…")
                    } ?: working
                    for (dir in working.dirsToCreate) {
                        if (cancelRequested[batchId] == true || pauseRequested[batchId] == true) return
                        backend.mkdir(working.dstRemote, dir)
                    }
                    working = updateBatch(working.id) { it.copy(dirsPrepared = true) } ?: working
                }
            } else if (!working.dirsPrepared) {
                working = updateBatch(working.id) { it.copy(dirsPrepared = true) } ?: working
            }

            if (working.totalFiles == 0) {
                stateMutex.withLock {
                    val cur = batchMap[batchId] ?: return@withLock
                    if (cur.status == UploadBatchStatus.CANCELLED) return@withLock
                    val done = cur.copy(
                        status = UploadBatchStatus.COMPLETED,
                        dirsPrepared = true,
                        statusDetail = "${if (cur.isDownload) "Downloaded" else "Created"} empty folder \"${cur.title}\""
                    )
                    saveBatchLocked(done)
                    cleanupBatchStagingDir(batchId)
                    publishBatchesLocked()
                }
                _events.tryEmit(UploadQueueEvent.BatchCompleted(working))
                _events.tryEmit(UploadQueueEvent.BatchNotice("${if (working.isDownload) "Downloaded" else "Uploaded"} folder \"${working.title}\" (0 files)"))
                return
            }

            // Step 4: Move into QUEUED and wake execution worker.
            stateMutex.withLock {
                val cur = batchMap[batchId] ?: return@withLock
                if (cur.status == UploadBatchStatus.CANCELLED || cur.status == UploadBatchStatus.PAUSED) {
                    return@withLock
                }
                val queued = recomputeMetrics(cur).copy(
                    status = UploadBatchStatus.QUEUED,
                    statusDetail = "Prepared ${cur.totalFiles} file(s) — queued for ${if (cur.isDownload) "download" else "upload"}"
                )
                saveBatchLocked(queued)
                publishBatchesLocked()
            }
            wakeupChannel.trySend(Unit)
        } catch (ce: CancellationException) {
            throw ce
        } catch (t: Throwable) {
            val shortErr = summarizeError(t)
            stateMutex.withLock {
                val cur = batchMap[batchId] ?: return@withLock
                if (cur.status == UploadBatchStatus.CANCELLED) return@withLock
                val nextStatus = if (pauseRequested[batchId] == true) {
                    UploadBatchStatus.PAUSED
                } else {
                    UploadBatchStatus.INTERRUPTED
                }
                saveBatchLocked(
                    cur.copy(
                        status = nextStatus,
                        lastError = shortErr,
                        statusDetail = if (cur.totalFiles > 0) {
                            "Interrupted (${cur.completedFiles}/${cur.totalFiles}): $shortErr"
                        } else {
                            "Preparation failed: $shortErr"
                        }
                    )
                )
                publishBatchesLocked()
            }
            _events.tryEmit(UploadQueueEvent.BatchNotice("Transfer paused: $shortErr", isError = true))
        }
    }

    private suspend fun discoverManifest(batch: UploadBatch): UploadBatch {
        return when (batch.sourceKind) {
            UploadSourceKind.SAF_TREE -> {
                val tree = sourceBridge.discoverSafTree(batch.sourceTreeUri)
                val remoteRoot = RcloneConfigHelper.joinPath(batch.dstDir, tree.rootName)
                val dirs = buildList {
                    add(remoteRoot)
                    tree.dirs.forEach { relDir -> add(RcloneConfigHelper.joinPath(remoteRoot, relDir)) }
                }.distinct()
                val items = tree.files.mapIndexed { idx, file ->
                    UploadBatchItem(
                        index = idx,
                        displayName = file.displayName,
                        relativePath = file.relativePath,
                        remotePath = RcloneConfigHelper.joinPath(remoteRoot, file.relativePath),
                        sizeBytes = file.sizeBytes,
                        contentUri = file.contentUri,
                        lastModifiedMillis = file.lastModifiedMillis
                    )
                }
                recomputeMetrics(
                    batch.copy(
                        title = tree.rootName,
                        remoteRoot = remoteRoot,
                        dirsToCreate = dirs,
                        items = items,
                        manifestPrepared = true,
                        statusDetail = "Found ${items.size} file(s) in \"${tree.rootName}\""
                    )
                )
            }
            UploadSourceKind.SAF_FILES -> {
                val files = sourceBridge.discoverSafFiles(batch.sourceFileUris)
                val title = if (files.size == 1) files.first().displayName else "${files.size} files"
                val items = files.mapIndexed { idx, file ->
                    UploadBatchItem(
                        index = idx,
                        displayName = file.displayName,
                        relativePath = file.relativePath,
                        remotePath = RcloneConfigHelper.joinPath(batch.dstDir, file.relativePath),
                        sizeBytes = file.sizeBytes,
                        contentUri = file.contentUri,
                        lastModifiedMillis = file.lastModifiedMillis
                    )
                }
                recomputeMetrics(
                    batch.copy(
                        title = title,
                        dirsToCreate = emptyList(),
                        items = items,
                        manifestPrepared = true,
                        statusDetail = "Found ${items.size} file(s)"
                    )
                )
            }
            UploadSourceKind.LOCAL_ENTRIES -> {
                while (!engineReady && coroutineContext.isActive) {
                    delay(100)
                }
                val dirs = linkedSetOf<String>()
                val discovered = mutableListOf<UploadSourceBridge.DiscoveredFile>()

                suspend fun walkLocalDir(localDirPath: String, remoteDirPath: String, relPrefix: String) {
                    dirs += remoteDirPath
                    val children = backend.list("local", localDirPath).sortedBy { it.name.lowercase() }
                    for (child in children) {
                        val childRemote = RcloneConfigHelper.joinPath(remoteDirPath, child.name)
                        val childRel = RcloneConfigHelper.joinPath(relPrefix, child.name)
                        if (child.isDir) {
                            walkLocalDir(child.path, childRemote, childRel)
                        } else {
                            discovered += UploadSourceBridge.DiscoveredFile(
                                displayName = child.name,
                                relativePath = childRel,
                                sizeBytes = child.size.coerceAtLeast(0L),
                                localPath = child.path
                            )
                        }
                    }
                }

                for (entry in batch.sourceLocalEntries) {
                    val target = RcloneConfigHelper.joinPath(batch.dstDir, entry.name)
                    if (batch.dstRemote == "local" && entry.path == target) continue
                    if (entry.isDir) {
                        walkLocalDir(entry.path, target, entry.name)
                    } else {
                        discovered += UploadSourceBridge.DiscoveredFile(
                            displayName = entry.name,
                            relativePath = entry.name,
                            sizeBytes = entry.size.coerceAtLeast(0L),
                            localPath = entry.path
                        )
                    }
                }

                val items = discovered.mapIndexed { idx, file ->
                    val target = RcloneConfigHelper.joinPath(batch.dstDir, file.relativePath)
                    UploadBatchItem(
                        index = idx,
                        displayName = file.displayName,
                        relativePath = file.relativePath,
                        remotePath = target,
                        sizeBytes = file.sizeBytes,
                        localSourcePath = file.localPath
                    )
                }
                val title = when {
                    batch.sourceLocalEntries.size == 1 -> batch.sourceLocalEntries.first().name
                    items.size == 1 -> items.first().displayName
                    else -> "${items.size} items"
                }
                recomputeMetrics(
                    batch.copy(
                        title = title,
                        dirsToCreate = dirs.toList(),
                        items = items,
                        manifestPrepared = true,
                        statusDetail = "Found ${items.size} file(s)"
                    )
                )
            }
            UploadSourceKind.REMOTE_ENTRIES -> {
                while (!engineReady && coroutineContext.isActive) {
                    delay(100)
                }
                val dirs = linkedSetOf<String>()
                val items = mutableListOf<UploadBatchItem>()

                /** Names that differ only in what the phone can't store must not end up in the same file. */
                fun localName(entry: FileEntry, taken: MutableSet<String>): String =
                    RcloneConfigHelper.freeName(RcloneConfigHelper.localFileName(entry.name), taken).also(taken::add)

                suspend fun walkRemoteDir(remoteDirPath: String, relPrefix: String) {
                    dirs += relPrefix
                    val children = backend.list(batch.srcRemote, remoteDirPath)
                        .filterNot { RcloneConfigHelper.isHiddenMediaCacheFolder(it) }
                        .sortedBy { it.name.lowercase() }
                    val names = HashSet<String>()
                    for (child in children) {
                        val childRel = RcloneConfigHelper.joinPath(relPrefix, localName(child, names))
                        if (child.isDir) {
                            walkRemoteDir(child.path, childRel)
                        } else {
                            items += UploadBatchItem(
                                index = items.size,
                                displayName = child.name,
                                relativePath = childRel,
                                remotePath = child.path,
                                sizeBytes = child.size.coerceAtLeast(0L)
                            )
                        }
                    }
                }

                val names = HashSet<String>()
                for (entry in batch.sourceRemoteEntries) {
                    if (entry.isDir) {
                        walkRemoteDir(entry.path, localName(entry, names))
                    } else {
                        items += UploadBatchItem(
                            index = items.size,
                            displayName = entry.name,
                            relativePath = localName(entry, names),
                            remotePath = entry.path,
                            sizeBytes = entry.size.coerceAtLeast(0L)
                        )
                    }
                }

                val title = when {
                    batch.sourceRemoteEntries.size == 1 -> batch.sourceRemoteEntries.first().name
                    items.size == 1 -> items.first().displayName
                    else -> "${items.size} items"
                }
                recomputeMetrics(
                    batch.copy(
                        title = title,
                        dirsToCreate = dirs.toList(),
                        items = items,
                        manifestPrepared = true,
                        statusDetail = "Found ${items.size} file(s) to download"
                    )
                )
            }
        }
    }

    /**
     * Completes the files whose size and date match the remote copy, so they are not even staged.
     * The engine compares the others with their content right before the upload.
     */
    private suspend fun markUnchangedItems(batch: UploadBatch): UploadBatch {
        while (!engineReady && coroutineContext.isActive) {
            if (cancelRequested[batch.id] == true || pauseRequested[batch.id] == true) return batch
            delay(150)
        }
        updateBatch(batch.id) { it.copy(statusDetail = "Comparing \"${it.title}\" with ${it.dstRemote}…") }
        val folders = HashMap<String, Map<String, FileEntry>>()
        val items = batch.items.map { item ->
            val stop = cancelRequested[batch.id] == true || pauseRequested[batch.id] == true
            if (stop || item.status == UploadItemStatus.COMPLETED || item.lastModifiedMillis <= 0L || item.sizeBytes <= 0L) {
                return@map item
            }
            val folder = RcloneConfigHelper.parentPath(item.remotePath)
            val existing = folders.getOrPut(folder) {
                // A folder that is not there yet has no copies. Real problems show up in the upload.
                val listed = try {
                    backend.list(batch.dstRemote, folder)
                } catch (e: CancellationException) {
                    throw e
                } catch (_: Exception) {
                    emptyList()
                }
                listed.filterNot { it.isDir }.associateBy { it.name }
            }[item.remotePath.substringAfterLast('/')]
            val same = existing != null && existing.size == item.sizeBytes &&
                abs(existing.modTimeMillis - item.lastModifiedMillis) < 1000L
            if (same) item.copy(status = UploadItemStatus.COMPLETED, unchanged = true) else item
        }
        return updateBatch(batch.id) { recomputeMetrics(it.copy(items = items)) } ?: batch
    }

    /** Copies the picked file and keeps its date, which the upload passes on to the remote. */
    private fun copySourceTo(item: UploadBatchItem, destFile: File): Long {
        val copied = sourceBridge.copyUriToFile(item.contentUri, destFile)
        if (item.lastModifiedMillis > 0L) destFile.setLastModified(item.lastModifiedMillis)
        return copied
    }

    private suspend fun stagePendingSafItems(batch: UploadBatch): UploadBatch {
        if (batch.isDownload || batch.sourceKind == UploadSourceKind.LOCAL_ENTRIES || batch.sourceKind == UploadSourceKind.REMOTE_ENTRIES || batch.items.isEmpty()) {
            return batch
        }
        val batchStagingDir = File(stagingRootDir, batch.id).apply { mkdirs() }
        val mutableItems = batch.items.toMutableList()
        var changed = false

        for (i in mutableItems.indices) {
            if (cancelRequested[batch.id] == true || pauseRequested[batch.id] == true) break
            val item = mutableItems[i]
            if (item.status == UploadItemStatus.COMPLETED || item.localSourcePath.isNotBlank()) continue
            val existingStaged = item.stagedPath.takeIf { it.isNotBlank() }?.let(::File)
            if (existingStaged != null && existingStaged.exists() && (item.sizeBytes <= 0L || existingStaged.length() > 0L)) {
                if (item.status == UploadItemStatus.PENDING) {
                    mutableItems[i] = item.copy(status = UploadItemStatus.STAGED)
                    changed = true
                }
                continue
            }
            if (item.contentUri.isBlank()) continue

            // Keep safety headroom on internal storage for very large folders; any un-staged items
            // fall back to staging right before their upload after earlier staged files are deleted.
            val usable = stagingRootDir.usableSpace
            if (usable > 0L && item.sizeBytes > 0L && usable - item.sizeBytes < minStagingHeadroomBytes) {
                break
            }

            val destFile = stagedFileForItem(batchStagingDir, item)
            val copiedBytes = copySourceTo(item, destFile)
            mutableItems[i] = item.copy(
                stagedPath = destFile.absolutePath,
                sizeBytes = if (item.sizeBytes > 0L) item.sizeBytes else copiedBytes,
                status = UploadItemStatus.STAGED,
                error = ""
            )
            changed = true

            if (i % 3 == 0 || i == mutableItems.lastIndex) {
                val stagedSoFar = mutableItems.count {
                    it.status == UploadItemStatus.STAGED || it.status == UploadItemStatus.COMPLETED
                }
                updateBatch(batch.id) { cur ->
                    recomputeMetrics(
                        cur.copy(
                            items = keepCompleted(cur, mutableItems),
                            statusDetail = "Preparing files ($stagedSoFar/${mutableItems.size} ready)…"
                        )
                    )
                }
            }
        }

        return if (changed) {
            updateBatch(batch.id) { cur ->
                recomputeMetrics(cur.copy(items = keepCompleted(cur, mutableItems)))
            } ?: batch.copy(items = mutableItems.toList())
        } else {
            batch
        }
    }

    /** After a quick pause and resume, the last files may have been completed in the meantime. */
    private fun keepCompleted(batch: UploadBatch, items: List<UploadBatchItem>): List<UploadBatchItem> =
        items.mapIndexed { i, item ->
            batch.items.getOrNull(i)?.takeIf { it.status == UploadItemStatus.COMPLETED } ?: item
        }

    private fun mustWait(batch: UploadBatch, hold: JobHold?): Boolean = when (hold) {
        null -> false
        JobHold.SUSPENDED -> true
        JobHold.MOBILE_DATA -> (if (batch.isDownload) batch.srcRemote else batch.dstRemote) != MediaCacheConfig.LOCAL_REMOTE
    }

    private suspend fun runWorkerLoop() {
        while (coroutineContext.isActive) {
            val nextBatchId = stateMutex.withLock {
                batchMap.values
                    .filter { it.status == UploadBatchStatus.QUEUED && !mustWait(it, hold.value) }
                    .minByOrNull { it.createdAtMillis }
                    ?.id
            }
            if (nextBatchId == null) {
                wakeupChannel.receive()
                continue
            }
            try {
                executeBatch(nextBatchId)
            } catch (ce: CancellationException) {
                throw ce
            } catch (t: Throwable) {
                // Such as too little memory. It must not end the app, nor the work on other batches.
                pauseAsInterrupted(nextBatchId, summarizeError(t))
                delay(1000)
            }
        }
    }

    private suspend fun executeBatch(batchId: String) {
        var batch = stateMutex.withLock {
            val cur = batchMap[batchId] ?: return
            if (cur.status != UploadBatchStatus.QUEUED) return
            val started = cur.copy(
                status = UploadBatchStatus.UPLOADING,
                lastError = "",
                statusDetail = "${cur.verbPresent} ${cur.completedFiles}/${cur.totalFiles} files…"
            )
            saveBatchLocked(started)
            publishBatchesLocked()
            started
        }
        runCatching { onNeedForegroundService() }

        try {
            if (!batch.dirsPrepared && batch.dirsToCreate.isNotEmpty()) {
                if (batch.isDownload) {
                    if (batch.destLocalDirPath.isNotBlank()) {
                        for (relDir in batch.dirsToCreate) {
                            if (pauseRequested[batchId] == true || cancelRequested[batchId] == true) {
                                finalizePausedOrCancelled(batchId)
                                return
                            }
                            File(batch.destLocalDirPath, relDir).mkdirs()
                        }
                    }
                    batch = updateBatch(batchId) { it.copy(dirsPrepared = true) } ?: batch
                } else {
                    for (dir in batch.dirsToCreate) {
                        if (pauseRequested[batchId] == true || cancelRequested[batchId] == true) {
                            finalizePausedOrCancelled(batchId)
                            return
                        }
                        backend.mkdir(batch.dstRemote, dir)
                    }
                    batch = updateBatch(batchId) { it.copy(dirsPrepared = true) } ?: batch
                }
            }
        } catch (ce: CancellationException) {
            throw ce
        } catch (t: Throwable) {
            val shortErr = summarizeError(t)
            updateBatch(batchId) { cur ->
                cur.copy(
                    status = UploadBatchStatus.INTERRUPTED,
                    lastError = shortErr,
                    statusDetail = "Paused (${cur.completedFiles}/${cur.totalFiles}): $shortErr"
                )
            }
            _events.tryEmit(UploadQueueEvent.BatchNotice("Transfer paused: $shortErr", isError = true))
            return
        }

        val run = BatchRun(batchId, File(stagingRootDir, batchId).apply { mkdirs() })
        runs[batchId] = run
        try {
            // Requests from before the run was there.
            if (pauseRequested[batchId] == true || cancelRequested[batchId] == true) run.stopped = true
            coroutineScope {
                val watch = launch {
                    hold.first { mustWait(batch, it) }
                    run.held = true
                    stop(run)
                }
                transferFiles(run, batch)
                watch.cancel()
            }
        } finally {
            runs.remove(batchId)
            if (!batch.isDownload) runCatching { listener?.onUploadsFinished(batch.dstRemote) }
        }
        val interruption = run.interruption
        if (interruption != null) {
            pauseAsInterrupted(batchId, interruption)
            return
        }
        if (run.held && pauseRequested[batchId] != true && cancelRequested[batchId] != true) {
            val isLeft = stateMutex.withLock { batchMap[batchId] }?.run { completedFiles < totalFiles } == true
            if (isLeft) {
                waitForTurn(batchId)
                return
            }
        } else if (run.stopped) {
            finalizePausedOrCancelled(batchId)
            return
        }

        if (tags != null) {
            val done = stateMutex.withLock { batchMap[batchId] } ?: return
            val temporary = File(stagingRootDir, "$batchId.tags")
            attempt { tags.finish(done, temporary) }.onFailure { run.tagProblems += summarizeError(it) }
            temporary.delete()
        }

        // Batch finished!
        val finalBatch = stateMutex.withLock {
            val cur = batchMap[batchId] ?: return
            if (cur.status != UploadBatchStatus.UPLOADING) return
            val recomputed = recomputeMetrics(
                cur.copy(
                    activeFileName = "",
                    activeFileIndex = -1,
                    activeFileTransferredBytes = 0L,
                    activeFileTotalBytes = 0L,
                    speedBytesPerSec = 0.0
                )
            )
            val pastVerbCap = if (recomputed.isDownload) "Downloaded" else "Uploaded"
            val done = if (recomputed.failedFiles == 0 && recomputed.completedFiles >= recomputed.totalFiles) {
                cleanupBatchStagingDir(batchId)
                recomputed.copy(
                    status = UploadBatchStatus.COMPLETED,
                    lastError = "",
                    statusDetail = if (recomputed.onlyChanged) {
                        recomputed.updateSummary.replaceFirstChar { it.uppercase() }
                    } else {
                        "$pastVerbCap ${recomputed.completedFiles}/${recomputed.totalFiles} file(s)"
                    }
                )
            } else {
                recomputed.copy(
                    status = UploadBatchStatus.FAILED,
                    lastError = recomputed.items.firstOrNull { it.error.isNotBlank() }?.error ?: "Some files failed",
                    statusDetail = "$pastVerbCap ${recomputed.completedFiles}/${recomputed.totalFiles} (${recomputed.failedFiles} failed)"
                )
            }
            saveBatchLocked(done)
            publishBatchesLocked()
            done
        }

        val pastCap = if (finalBatch.isDownload) "Downloaded" else "Uploaded"
        _events.tryEmit(UploadQueueEvent.BatchCompleted(finalBatch))
        if (finalBatch.status == UploadBatchStatus.COMPLETED) {
            _events.tryEmit(
                UploadQueueEvent.BatchNotice(
                    if (finalBatch.onlyChanged) {
                        "\"${finalBatch.title}\": ${finalBatch.updateSummary}"
                    } else {
                        "$pastCap \"${finalBatch.title}\" (${finalBatch.completedFiles}/${finalBatch.totalFiles} files)"
                    }
                )
            )
        } else {
            _events.tryEmit(
                UploadQueueEvent.BatchNotice(
                    "$pastCap ${finalBatch.completedFiles}/${finalBatch.totalFiles} files (${finalBatch.failedFiles} failed)",
                    isError = true
                )
            )
        }
        run.tagProblems.firstOrNull()?.let {
            _events.tryEmit(UploadQueueEvent.BatchNotice("The files are done, but not all of their tags: $it", isError = true))
        }
    }

    /** Back in the queue, to go on when background jobs may run again. */
    private suspend fun waitForTurn(batchId: String) {
        updateBatch(batchId) { cur ->
            if (cur.status != UploadBatchStatus.UPLOADING) return@updateBatch cur
            withoutActive(cur).copy(
                status = UploadBatchStatus.QUEUED,
                statusDetail = "Waiting (${cur.completedFiles}/${cur.totalFiles} files ${cur.verbPast})"
            )
        }
    }

    /** A file while it is being transferred. */
    private class ActiveFile(val name: String, val path: String, val sizeBytes: Long) {
        /** Empty while it is prepared or waits for the next attempt. */
        @Volatile
        var transferId = ""

        @Volatile
        var progress: TransferJob? = null

        @Volatile
        var note = ""
    }

    /** The files of a batch that are being transferred now. */
    private class BatchRun(val batchId: String, val stagingDir: File) {
        val active = ConcurrentSkipListMap<Int, ActiveFile>()

        /** No new file or attempt is started any more. Set for good, a resumed batch gets a new run. */
        @Volatile
        var stopped = false

        /** It was stopped because background jobs have to wait. */
        @Volatile
        var held = false

        /** The error that stopped it. */
        @Volatile
        var interruption: String? = null
        val failuresInARow = AtomicInteger()

        /** What went wrong with tags. The files are done nevertheless. */
        val tagProblems = ConcurrentLinkedQueue<String>()

        /** Two files can have the same target. The later one waits. */
        val targets = ConcurrentHashMap<String, Mutex>()

        /** Room for files that are copied through this app, by index. */
        val reserved = HashMap<Int, Long>()

        /** Guarded by `stateMutex`. */
        var unsaved = false
        var nextSaveNanos = System.nanoTime()
    }

    private suspend fun stop(run: BatchRun) {
        run.stopped = true
        for (file in run.active.values) {
            val id = file.transferId
            if (id.isNotEmpty()) runCatching { backend.cancelTransfer(id) }
        }
    }

    private suspend fun transferFiles(run: BatchRun, batch: UploadBatch) = coroutineScope {
        val progress = launch {
            while (true) {
                delay(350)
                // Also catches transfers that started while the others were cancelled.
                if (run.stopped) stop(run)
                for (file in run.active.values) {
                    val id = file.transferId
                    if (id.isEmpty()) continue
                    val job = runCatching { backend.getTransfer(id) }.getOrNull()
                    if (job != null && file.transferId == id) file.progress = job
                }
                updateRun(run)
            }
        }
        val slots = if (batch.isDownload) downloadSlots else uploadSlots
        coroutineScope {
            for (item in batch.items.filter { it.status != UploadItemStatus.COMPLETED }) {
                slots.acquire()
                if (run.stopped) {
                    slots.release()
                    break
                }
                launch {
                    try {
                        transferItem(run, batch, item)
                    } finally {
                        slots.release()
                    }
                }
            }
        }
        progress.cancel()
    }

    private suspend fun transferItem(run: BatchRun, batch: UploadBatch, item: UploadBatchItem) {
        val file = ActiveFile(item.displayName, item.relativePath, item.sizeBytes)
        val target = if (batch.isDownload) item.relativePath else item.remotePath
        val done = run.targets.computeIfAbsent(target) { Mutex() }
            .withLock { transferWithRetries(run, batch, item, file) }
        updateRun(run, done, finished = true)
        if (done.status == UploadItemStatus.COMPLETED) {
            run.failuresInARow.set(0)
        } else if (done.status == UploadItemStatus.FAILED) {
            val several = run.failuresInARow.incrementAndGet() >= 2
            if (!run.stopped && (several || isConnectionOrAuthError(done.error))) {
                run.interruption = done.error
                stop(run)
            }
        }
    }

    /** Returns the item as it is afterwards: completed, failed, or ready for another run. */
    private suspend fun transferWithRetries(
        run: BatchRun,
        batch: UploadBatch,
        original: UploadBatchItem,
        file: ActiveFile
    ): UploadBatchItem {
        var item = original
        var temporary: File? = null
        var completed = false
        try {
            val viaApp = if (batch.isDownload) {
                batch.destTreeUri.isNotBlank()
            } else {
                item.contentUri.isNotBlank() && !(item.stagedPath.isNotBlank() && File(item.stagedPath).exists())
            }
            if (viaApp) reserveSpace(run, item)
            if (run.stopped) return waitingAgain(item)
            val local = try {
                if (!batch.isDownload) {
                    // Resolve local file (or stage just-in-time if storage limit deferred pre-staging).
                    val (source, isTemporary) = resolveUploadSourceFile(batch, item, run.stagingDir)
                    if (isTemporary) temporary = source
                    source
                } else if (viaApp) {
                    stagedFileForItem(run.stagingDir, item).also { temporary = it }
                } else {
                    val root = File(batch.destLocalDirPath.ifBlank { stagingRootDir.absolutePath })
                    File(root, item.relativePath).also { it.parentFile?.mkdirs() }
                }
            } catch (ce: CancellationException) {
                throw ce
            } catch (t: Throwable) {
                return item.copy(status = UploadItemStatus.FAILED, error = summarizeError(t))
            }

            var error = ""
            for (attempt in 0..retryDelaysMs.size) {
                if (run.stopped) return waitingAgain(item)
                item = item.copy(status = UploadItemStatus.UPLOADING, attempts = item.attempts + 1, error = "")
                val transferId = "${run.batchId}_i${item.index}_a${item.attempts}"
                file.note = ""
                file.transferId = transferId
                run.active[item.index] = file
                updateRun(run, item)
                val isTags = tags?.isFor(item) == true
                val result = runCatching {
                    if (isTags) item.sizeBytes to transferTags(run, batch, item, local) else transferOnce(batch, item, local, transferId)
                }
                file.transferId = ""
                result.onSuccess { (bytes, uploaded) ->
                    completed = true
                    if (!batch.isDownload && !isTags) {
                        runCatching {
                            listener?.onUploaded(batch.dstRemote, item.remotePath, local, temporary != null, uploaded)
                        }
                    }
                    return item.copy(
                        sizeBytes = if (item.sizeBytes > 0L) item.sizeBytes else bytes.coerceAtLeast(0L),
                        status = UploadItemStatus.COMPLETED,
                        unchanged = !uploaded,
                        stagedPath = "",
                        error = ""
                    )
                }
                val failure = result.exceptionOrNull()
                if (failure is CancellationException) throw failure
                if (run.stopped) return waitingAgain(item)
                error = summarizeError(failure)
                file.progress = null
                file.note = "Connection hiccup on ${item.displayName}, retrying…"
                var left = retryDelaysMs.getOrElse(attempt) { 0L }
                while (left > 0L && !run.stopped) {
                    delay(minOf(250L, left))
                    left -= 250L
                }
            }
            return item.copy(status = UploadItemStatus.FAILED, error = error)
        } finally {
            // A copy made in advance is still needed for the next attempt.
            temporary?.takeIf { completed || it.absolutePath != original.stagedPath }?.delete()
            synchronized(run.reserved) { run.reserved.remove(item.index) }
        }
    }

    private fun waitingAgain(item: UploadBatchItem): UploadBatchItem {
        val hasStaged = item.stagedPath.isNotBlank() && File(item.stagedPath).exists()
        return item.copy(status = if (hasStaged) UploadItemStatus.STAGED else UploadItemStatus.PENDING)
    }

    private suspend fun transferTags(run: BatchRun, batch: UploadBatch, item: UploadBatchItem, local: File): Boolean = try {
        tags!!.transfer(batch, item, local)
    } catch (e: UnreadableTagsException) {
        // Trying again would not help, and what can't be read is never replaced.
        run.tagProblems += e.message.orEmpty()
        false
    }

    /** Returns the size, and whether anything had to be sent. */
    private suspend fun transferOnce(
        batch: UploadBatch,
        item: UploadBatchItem,
        local: File,
        transferId: String
    ): Pair<Long, Boolean> {
        if (batch.isDownload) {
            val bytes = backend.downloadLocalTrackedWithId(
                remote = batch.srcRemote,
                path = item.remotePath,
                destLocalPath = local.absolutePath,
                transferId = transferId,
                hiddenFromList = true
            )
            if (batch.destTreeUri.isNotBlank()) {
                sourceBridge.copyFileToSafTree(local, batch.destTreeUri, item.relativePath)
            }
            return bytes to true
        }
        if (batch.onlyChanged) {
            val uploaded = backend.uploadLocalIfDifferentWithId(
                localPath = local.absolutePath,
                remote = batch.dstRemote,
                path = item.remotePath,
                transferId = transferId,
                hiddenFromList = true
            )
            return item.sizeBytes to uploaded
        }
        backend.uploadLocalTrackedWithId(
            localPath = local.absolutePath,
            remote = batch.dstRemote,
            path = item.remotePath,
            transferId = transferId,
            hiddenFromList = true
        )
        return item.sizeBytes to true
    }

    /**
     * Files that go through the storage of this app wait here while there is too little of it for
     * all of them. One is always let through.
     */
    private suspend fun reserveSpace(run: BatchRun, item: UploadBatchItem) {
        while (!run.stopped) {
            synchronized(run.reserved) {
                val free = stagingRootDir.usableSpace
                val left = free - run.reserved.values.sum() - item.sizeBytes
                if (run.reserved.isEmpty() || free <= 0L || left >= minStagingHeadroomBytes) {
                    run.reserved[item.index] = item.sizeBytes
                    return
                }
            }
            delay(200)
        }
    }

    /**
     * Shows the progress of all files in transfer, after changing [item]. A [finished] one is also
     * saved on disk. That takes long for a batch of many files, so then it is done less often.
     */
    private suspend fun updateRun(run: BatchRun, item: UploadBatchItem? = null, finished: Boolean = false) {
        stateMutex.withLock {
            if (item != null && finished) run.active.remove(item.index)
            val cur = batchMap[run.batchId] ?: return
            val changed = if (item == null) {
                cur
            } else {
                recomputeMetrics(cur.copy(items = cur.items.map {
                    if (it.index == item.index) item.copy(isCached = item.isCached || it.isCached) else it
                }))
            }
            val next = showActive(changed, run).copy(updatedAtMillis = System.currentTimeMillis())
            run.unsaved = run.unsaved || finished
            val start = System.nanoTime()
            if (run.unsaved && start >= run.nextSaveNanos) {
                saveBatchLocked(next)
                run.unsaved = false
                run.nextSaveNanos = System.nanoTime().let { it + (it - start) * 10 }
            } else {
                batchMap[next.id] = next
            }
            publishBatchesLocked()
        }
    }

    private fun showActive(batch: UploadBatch, run: BatchRun): UploadBatch {
        // Paused by the user, while the last files end.
        if (batch.status != UploadBatchStatus.UPLOADING) return batch
        val files = run.active.toList()
        val (index, first) = files.firstOrNull() ?: return withoutActive(batch)
        val more = if (files.size > 1) " and ${files.size - 1} more" else ""
        val note = files.firstNotNullOfOrNull { (_, file) -> file.note.ifEmpty { null } }
        return batch.copy(
            activeFileName = first.path + more,
            activeFileIndex = index,
            activeFileTransferredBytes = files.sumOf { (_, file) -> file.progress?.transferredBytes ?: 0L },
            activeFileTotalBytes = files.sumOf { (_, file) -> file.progress?.totalBytes?.takeIf { it > 0L } ?: file.sizeBytes },
            speedBytesPerSec = files.sumOf { (_, file) -> file.progress?.speedBytesPerSec ?: 0.0 },
            statusDetail = note ?: "${batch.verbPresent} ${batch.completedFiles}/${batch.totalFiles}: ${first.name}$more"
        )
    }

    private fun withoutActive(batch: UploadBatch) = batch.copy(
        activeFileName = "",
        activeFileIndex = -1,
        activeFileTransferredBytes = 0L,
        activeFileTotalBytes = 0L,
        speedBytesPerSec = 0.0
    )

    private suspend fun resolveUploadSourceFile(
        batch: UploadBatch,
        item: UploadBatchItem,
        batchStagingDir: File
    ): Pair<File, Boolean> {
        if (item.stagedPath.isNotBlank()) {
            val f = File(item.stagedPath)
            if (f.exists() && f.isFile) {
                return f to true
            }
        }
        if (item.localSourcePath.isNotBlank()) {
            val direct = sourceBridge.localStorageFile(item.localSourcePath)
            if (direct != null && direct.exists()) {
                return direct to false
            }
            val destFile = stagedFileForItem(batchStagingDir, item)
            if (item.contentUri.isNotBlank()) {
                copySourceTo(item, destFile)
            } else {
                // Fallback via backend downloadLocal from local remote
                backend.downloadLocal("local", item.localSourcePath, destFile.absolutePath)
            }
            return destFile to true
        }
        if (item.contentUri.isNotBlank()) {
            val destFile = stagedFileForItem(batchStagingDir, item)
            copySourceTo(item, destFile)
            return destFile to true
        }
        throw IllegalStateException("Source file unavailable for ${item.displayName}")
    }

    private suspend fun finalizePausedOrCancelled(batchId: String) {
        stateMutex.withLock {
            val cur = batchMap[batchId]
            if (cur == null) {
                // Removed from the list.
                cleanupBatchStagingDir(batchId)
                return@withLock
            }
            val isCancelled = cancelRequested[batchId] == true || cur.status == UploadBatchStatus.CANCELLED
            if (!isCancelled && cur.status != UploadBatchStatus.UPLOADING) {
                // The pause is shown already, or it even goes on again. The last files may be new.
                saveBatchLocked(cur)
                return@withLock
            }
            val next = recomputeMetrics(
                cur.copy(
                    status = if (isCancelled) UploadBatchStatus.CANCELLED else UploadBatchStatus.PAUSED,
                    activeFileName = "",
                    activeFileIndex = -1,
                    activeFileTransferredBytes = 0L,
                    activeFileTotalBytes = 0L,
                    speedBytesPerSec = 0.0,
                    statusDetail = if (isCancelled) {
                        "Cancelled (${cur.completedFiles}/${cur.totalFiles} files uploaded)"
                    } else {
                        "Paused (${cur.completedFiles}/${cur.totalFiles} files uploaded)"
                    }
                )
            )
            saveBatchLocked(next)
            if (isCancelled) cleanupBatchStagingDir(batchId)
            publishBatchesLocked()
        }
    }

    private suspend fun pauseAsInterrupted(batchId: String, shortErr: String) {
        val paused = updateBatch(batchId) { cur ->
            // Paused or cancelled by the user meanwhile.
            if (cur.status != UploadBatchStatus.UPLOADING) return@updateBatch cur
            recomputeMetrics(
                cur.copy(
                    status = UploadBatchStatus.INTERRUPTED,
                    activeFileName = "",
                    activeFileIndex = -1,
                    activeFileTransferredBytes = 0L,
                    activeFileTotalBytes = 0L,
                    speedBytesPerSec = 0.0,
                    lastError = shortErr,
                    statusDetail = "Interrupted at ${cur.completedFiles}/${cur.totalFiles} files — tap Resume ($shortErr)"
                )
            )
        }
        if (paused?.status == UploadBatchStatus.INTERRUPTED) {
            _events.tryEmit(
                UploadQueueEvent.BatchNotice(
                    "Upload paused at ${paused.completedFiles}/${paused.totalFiles}: $shortErr",
                    isError = true
                )
            )
        }
    }

    private suspend fun updateBatch(batchId: String, transform: (UploadBatch) -> UploadBatch): UploadBatch? {
        return stateMutex.withLock {
            val cur = batchMap[batchId] ?: return@withLock null
            val next = transform(cur).copy(updatedAtMillis = System.currentTimeMillis())
            saveBatchLocked(next)
            publishBatchesLocked()
            next
        }
    }

    private fun recomputeMetrics(batch: UploadBatch): UploadBatch {
        val items = batch.items
        val totalFiles = if (items.isNotEmpty()) items.size else batch.totalFiles
        val stagedFiles = items.count { it.status == UploadItemStatus.STAGED || it.status == UploadItemStatus.COMPLETED }
        val completedItems = items.filter { it.status == UploadItemStatus.COMPLETED }
        val failedFiles = items.count { it.status == UploadItemStatus.FAILED }
        val totalBytes = if (items.isNotEmpty()) items.sumOf { it.sizeBytes.coerceAtLeast(0L) } else batch.totalBytes
        val completedBytes = completedItems.sumOf { it.sizeBytes.coerceAtLeast(0L) }
        val counted = batch.copy(
            totalFiles = totalFiles,
            stagedFiles = stagedFiles,
            completedFiles = completedItems.size,
            failedFiles = failedFiles,
            unchangedFiles = completedItems.count { it.unchanged },
            totalBytes = totalBytes,
            completedBytes = completedBytes
        )
        return countCopies(counted, copies)
    }

    private fun loadPersistedBatchesFromDisk() {
        val files = batchesDir.listFiles { f -> f.isFile && f.name.endsWith(".json") } ?: return
        for (file in files) {
            runCatching {
                json.decodeFromString<UploadBatch>(file.readText())
            }.onSuccess { batch ->
                batchMap[batch.id] = recomputeMetrics(batch)
            }
        }
        publishBatchesLocked()
    }

    private fun saveBatchLocked(batch: UploadBatch) {
        val stamped = countCopies(batch, copies).copy(updatedAtMillis = System.currentTimeMillis())
        batchMap[batch.id] = stamped
        val target = File(batchesDir, "${batch.id}.json")
        val tmp = File(batchesDir, "${batch.id}.json.tmp")
        runCatching {
            tmp.writeText(json.encodeToString(stamped))
            if (target.exists()) target.delete()
            if (!tmp.renameTo(target)) {
                tmp.copyTo(target, overwrite = true)
                tmp.delete()
            }
        }
    }

    private fun publishBatchesLocked() {
        _batches.value = batchMap.values.sortedByDescending { it.createdAtMillis }
    }

    private fun cleanupBatchStagingDir(batchId: String) {
        runCatching {
            File(stagingRootDir, batchId).deleteRecursively()
        }
    }

    private fun stagedFileForItem(batchStagingDir: File, item: UploadBatchItem): File {
        val safeName = item.displayName.replace(Regex("[^A-Za-z0-9._-]"), "_").takeLast(120).ifBlank { "file" }
        return File(batchStagingDir, "${item.index}_$safeName")
    }

    private fun newBatchId(): String = "up-${System.currentTimeMillis()}-${UUID.randomUUID().toString().take(8)}"

    private fun isConnectionOrAuthError(msg: String): Boolean {
        val lower = msg.lowercase()
        return listOf(
            "timeout", "timed out", "connection", "network", "offline", "eof",
            "broken pipe", "reset by peer", "unreachable", "dns", "no such host",
            "401", "403", "unauthorized", "expired", "token", "permission", "revoked"
        ).any { it in lower }
    }

    private fun summarizeError(t: Throwable?): String {
        val raw = t?.message.orEmpty().ifBlank { t?.javaClass?.simpleName ?: "Unknown error" }
        val clean = raw
            .replace(Regex("[\\r\\n\\t]+"), " ")
            .replace(Regex("\\s+"), " ")
            .removePrefix("engine: ")
            .trim()
        return if (clean.length > 160) clean.take(157) + "…" else clean
    }
}
