package com.mobilerclone.upload

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.File
import java.util.UUID
import java.util.concurrent.ConcurrentHashMap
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
    fun localStorageFile(relPath: String): File?
}

sealed interface UploadQueueEvent {
    data class BatchCompleted(val batch: UploadBatch) : UploadQueueEvent
    data class BatchNotice(val message: String, val isError: Boolean = false) : UploadQueueEvent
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
    private val retryDelaysMs: List<Long> = listOf(1500L, 4000L)
) {
    private val scope = CoroutineScope(SupervisorJob() + dispatcher)
    private val batchesDir = File(storageRootDir, "upload_batches").apply { mkdirs() }
    private val stagingRootDir = File(storageRootDir, "upload_staging").apply { mkdirs() }
    private val json = Json { ignoreUnknownKeys = true; encodeDefaults = true; prettyPrint = false }

    private val stateMutex = Mutex()
    private val batchMap = LinkedHashMap<String, UploadBatch>()
    private val pauseRequested = ConcurrentHashMap<String, Boolean>()
    private val cancelRequested = ConcurrentHashMap<String, Boolean>()
    private val activeTransferIds = ConcurrentHashMap<String, String>()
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
            activeTransferIds[batchId]?.let { txId ->
                runCatching { backend.cancelTransfer(txId) }
            }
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
            activeTransferIds[batchId]?.let { txId ->
                runCatching { backend.cancelTransfer(txId) }
            }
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
            activeTransferIds[batchId]?.let { txId ->
                runCatching { backend.cancelTransfer(txId) }
            }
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
                saveBatchLocked(initial)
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

                suspend fun walkRemoteDir(remoteDirPath: String, relPrefix: String) {
                    dirs += relPrefix
                    val children = backend.list(batch.srcRemote, remoteDirPath)
                        .filterNot { RcloneConfigHelper.isHiddenMediaCacheFolder(it) }
                        .sortedBy { it.name.lowercase() }
                    for (child in children) {
                        val childRel = RcloneConfigHelper.joinPath(relPrefix, child.name)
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

                for (entry in batch.sourceRemoteEntries) {
                    if (entry.isDir) {
                        walkRemoteDir(entry.path, entry.name)
                    } else {
                        items += UploadBatchItem(
                            index = items.size,
                            displayName = entry.name,
                            relativePath = entry.name,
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
                            items = mutableItems.toList(),
                            statusDetail = "Preparing files ($stagedSoFar/${mutableItems.size} ready)…"
                        )
                    )
                }
            }
        }

        return if (changed) {
            updateBatch(batch.id) { cur ->
                recomputeMetrics(cur.copy(items = mutableItems.toList()))
            } ?: batch.copy(items = mutableItems.toList())
        } else {
            batch
        }
    }

    private suspend fun runWorkerLoop() {
        while (coroutineContext.isActive) {
            val nextBatchId = stateMutex.withLock {
                batchMap.values
                    .filter { it.status == UploadBatchStatus.QUEUED }
                    .minByOrNull { it.createdAtMillis }
                    ?.id
            }
            if (nextBatchId == null) {
                wakeupChannel.receive()
                continue
            }
            executeBatch(nextBatchId)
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

        var consecutiveFailures = 0
        val batchStagingDir = File(stagingRootDir, batchId).apply { mkdirs() }

        val pendingIndices = batch.items.indices.filter { batch.items[it].status != UploadItemStatus.COMPLETED }
        for (idx in pendingIndices) {
            if (pauseRequested[batchId] == true || cancelRequested[batchId] == true) {
                finalizePausedOrCancelled(batchId)
                return
            }

            val currentBatch = stateMutex.withLock { batchMap[batchId] } ?: return
            var item = currentBatch.items.getOrNull(idx) ?: continue
            if (item.status == UploadItemStatus.COMPLETED) continue

            val uploadFile: File
            val isTemporaryStaging: Boolean
            if (currentBatch.isDownload) {
                if (currentBatch.destTreeUri.isNotBlank()) {
                    uploadFile = stagedFileForItem(batchStagingDir, item)
                    isTemporaryStaging = true
                } else {
                    val destRoot = File(currentBatch.destLocalDirPath.ifBlank { stagingRootDir.absolutePath })
                    uploadFile = File(destRoot, item.relativePath)
                    uploadFile.parentFile?.mkdirs()
                    isTemporaryStaging = false
                }
            } else {
                // Resolve local file (or stage just-in-time if storage limit deferred pre-staging).
                val resolvedFileResult = runCatching {
                    resolveUploadSourceFile(currentBatch, item, batchStagingDir)
                }
                if (resolvedFileResult.isFailure) {
                    val err = resolvedFileResult.exceptionOrNull()!!
                    if (err is CancellationException) throw err
                    val shortErr = summarizeError(err)
                    item = item.copy(status = UploadItemStatus.FAILED, error = shortErr)
                    updateItem(batchId, idx, item)
                    consecutiveFailures++
                    if (consecutiveFailures >= 2 || isConnectionOrAuthError(shortErr)) {
                        pauseAsInterrupted(batchId, shortErr)
                        return
                    }
                    continue
                }
                val pair = resolvedFileResult.getOrThrow()
                uploadFile = pair.first
                isTemporaryStaging = pair.second
            }

            var transferredOk = false
            var lastItemError: String? = null

            for (attempt in 1..(retryDelaysMs.size + 1)) {
                if (pauseRequested[batchId] == true || cancelRequested[batchId] == true) {
                    finalizePausedOrCancelled(batchId)
                    return
                }

                val transferId = "${batchId}_i${item.index}_a$attempt"
                activeTransferIds[batchId] = transferId

                item = item.copy(status = UploadItemStatus.UPLOADING, attempts = item.attempts + 1, error = "")
                updateBatch(batchId) { cur ->
                    val list = cur.items.toMutableList()
                    if (idx < list.size) list[idx] = item
                    recomputeMetrics(
                        cur.copy(
                            items = list,
                            activeFileName = item.relativePath,
                            activeFileIndex = idx,
                            activeFileTransferredBytes = 0L,
                            activeFileTotalBytes = item.sizeBytes,
                            statusDetail = "${cur.verbPresent} ${cur.completedFiles}/${cur.totalFiles}: ${item.displayName}"
                        )
                    )
                }

                val poller = scope.launch {
                    while (isActive) {
                        delay(350)
                        val job = runCatching { backend.getTransfer(transferId) }.getOrNull() ?: continue
                        updateBatch(batchId) { cur ->
                            if (cur.status != UploadBatchStatus.UPLOADING || cur.activeFileIndex != idx) {
                                cur
                            } else {
                                cur.copy(
                                    activeFileTransferredBytes = job.transferredBytes,
                                    activeFileTotalBytes = if (job.totalBytes > 0L) job.totalBytes else cur.activeFileTotalBytes,
                                    speedBytesPerSec = job.speedBytesPerSec
                                )
                            }
                        }
                    }
                }

                val transferResult = try {
                    runCatching {
                        if (currentBatch.isDownload) {
                            val bytesDownloaded = backend.downloadLocalTrackedWithId(
                                remote = currentBatch.srcRemote,
                                path = item.remotePath,
                                destLocalPath = uploadFile.absolutePath,
                                transferId = transferId,
                                hiddenFromList = true
                            )
                            if (currentBatch.destTreeUri.isNotBlank()) {
                                sourceBridge.copyFileToSafTree(uploadFile, currentBatch.destTreeUri, item.relativePath)
                            }
                            bytesDownloaded
                        } else if (currentBatch.onlyChanged) {
                            val uploaded = backend.uploadLocalIfDifferentWithId(
                                localPath = uploadFile.absolutePath,
                                remote = currentBatch.dstRemote,
                                path = item.remotePath,
                                transferId = transferId,
                                hiddenFromList = true
                            )
                            item = item.copy(unchanged = !uploaded)
                            item.sizeBytes
                        } else {
                            backend.uploadLocalTrackedWithId(
                                localPath = uploadFile.absolutePath,
                                remote = currentBatch.dstRemote,
                                path = item.remotePath,
                                transferId = transferId,
                                hiddenFromList = true
                            )
                            item.sizeBytes
                        }
                    }
                } finally {
                    poller.cancel()
                    activeTransferIds.remove(batchId)
                }

                if (pauseRequested[batchId] == true || cancelRequested[batchId] == true) {
                    val resetStatus = if (item.stagedPath.isNotBlank() && File(item.stagedPath).exists()) {
                        UploadItemStatus.STAGED
                    } else {
                        UploadItemStatus.PENDING
                    }
                    updateItem(batchId, idx, item.copy(status = resetStatus))
                    finalizePausedOrCancelled(batchId)
                    return
                }

                if (transferResult.isSuccess) {
                    if (isTemporaryStaging) {
                        runCatching { uploadFile.delete() }
                    }
                    val actualSize = transferResult.getOrNull()?.takeIf { it > 0L } ?: item.sizeBytes
                    item = item.copy(
                        sizeBytes = if (item.sizeBytes > 0L) item.sizeBytes else actualSize,
                        status = UploadItemStatus.COMPLETED,
                        stagedPath = "",
                        error = ""
                    )
                    updateItem(batchId, idx, item, clearActive = true)
                    transferredOk = true
                    consecutiveFailures = 0
                    break
                } else {
                    if (isTemporaryStaging) {
                        runCatching { uploadFile.delete() }
                    }
                    val err = transferResult.exceptionOrNull()
                    if (err is CancellationException) throw err
                    lastItemError = summarizeError(err)
                    if (attempt <= retryDelaysMs.size) {
                        val backoff = retryDelaysMs[attempt - 1]
                        updateBatch(batchId) { cur ->
                            cur.copy(
                                activeFileTransferredBytes = 0L,
                                speedBytesPerSec = 0.0,
                                statusDetail = "Connection hiccup on ${item.displayName}, retrying…"
                            )
                        }
                        var slept = 0L
                        while (slept < backoff) {
                            if (pauseRequested[batchId] == true || cancelRequested[batchId] == true) {
                                val resetStatus = if (item.stagedPath.isNotBlank() && File(item.stagedPath).exists()) {
                                    UploadItemStatus.STAGED
                                } else {
                                    UploadItemStatus.PENDING
                                }
                                updateItem(batchId, idx, item.copy(status = resetStatus))
                                finalizePausedOrCancelled(batchId)
                                return
                            }
                            val chunk = minOf(250L, backoff - slept)
                            delay(chunk)
                            slept += chunk
                        }
                    }
                }
            }

            if (!transferredOk) {
                val shortErr = lastItemError ?: "${if (currentBatch.isDownload) "Download" else "Upload"} failed"
                val hasStaged = item.stagedPath.isNotBlank() && File(item.stagedPath).exists()
                item = item.copy(
                    status = UploadItemStatus.FAILED,
                    stagedPath = if (hasStaged) item.stagedPath else "",
                    error = shortErr
                )
                updateItem(batchId, idx, item, clearActive = true)
                consecutiveFailures++
                if (consecutiveFailures >= 2 || isConnectionOrAuthError(shortErr)) {
                    pauseAsInterrupted(batchId, shortErr)
                    return
                }
            }
        }

        // Batch finished!
        val finalBatch = stateMutex.withLock {
            val cur = batchMap[batchId] ?: return
            if (cur.status == UploadBatchStatus.CANCELLED || cur.status == UploadBatchStatus.PAUSED) {
                return
            }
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
    }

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
            val cur = batchMap[batchId] ?: return@withLock
            val isCancelled = cancelRequested[batchId] == true || cur.status == UploadBatchStatus.CANCELLED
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
        if (paused != null) {
            _events.tryEmit(
                UploadQueueEvent.BatchNotice(
                    "Upload paused at ${paused.completedFiles}/${paused.totalFiles}: $shortErr",
                    isError = true
                )
            )
        }
    }

    private suspend fun updateItem(
        batchId: String,
        idx: Int,
        item: UploadBatchItem,
        clearActive: Boolean = false
    ) {
        updateBatch(batchId) { cur ->
            val list = cur.items.toMutableList()
            if (idx < list.size) {
                list[idx] = item
            }
            val updated = if (clearActive) {
                cur.copy(
                    items = list,
                    activeFileName = "",
                    activeFileIndex = -1,
                    activeFileTransferredBytes = 0L,
                    activeFileTotalBytes = 0L,
                    speedBytesPerSec = 0.0
                )
            } else {
                cur.copy(items = list)
            }
            recomputeMetrics(updated)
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
        return batch.copy(
            totalFiles = totalFiles,
            stagedFiles = stagedFiles,
            completedFiles = completedItems.size,
            failedFiles = failedFiles,
            unchangedFiles = completedItems.count { it.unchanged },
            totalBytes = totalBytes,
            completedBytes = completedBytes
        )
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
        val stamped = batch.copy(updatedAtMillis = System.currentTimeMillis())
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
        val safeName = item.displayName.replace(Regex("[^A-Za-z0-9._-]"), "_").ifBlank { "file" }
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
