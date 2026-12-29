package com.mobilerclone.cache

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.util.ArrayDeque
import java.util.concurrent.atomic.AtomicBoolean

private data class ForegroundCacheRequest(
    val remote: String,
    val path: String,
    val entries: List<FileEntry>,
    val forceRetryReadOnly: Boolean
)

private data class BgCrawlTask(
    val remote: String,
    val path: String,
    val depth: Int
)

/**
 * Process-scoped two-tier priority `.img` cache scheduler active only while the app is open:
 * - **High priority:** the currently open folder ([openFolder]), immediately preempting any
 *   in-progress background sync without losing incremental `.manifest.json` progress.
 * - **Low priority:** unfinished visited folders and crawlable subdirectories discovered
 *   under visited directories, resuming automatically whenever the open folder is caught up.
 */
class PriorityMediaCacheScheduler(
    private val manager: FolderMediaCacheManager,
    private val backend: RcloneBackend,
    dispatcher: CoroutineDispatcher = Dispatchers.IO,
    initialConfig: MediaCacheConfig = MediaCacheConfig()
) {
    private val scope = CoroutineScope(SupervisorJob() + dispatcher)
    private val lock = Any()
    private val wakeSignal = Channel<Unit>(Channel.CONFLATED)

    private var config: MediaCacheConfig = initialConfig.normalized()
    private var fgPending: ForegroundCacheRequest? = null
    private var fgActive: Triple<String, String, AtomicBoolean>? = null
    private var currentOpenKey: String? = null
    private val bgQueue = ArrayDeque<BgCrawlTask>()
    private val bgQueuedKeys = HashSet<String>()
    private val completedKeys = HashSet<String>()
    private val bgPreempt = AtomicBoolean(false)
    private var stopped = false
    private var workerJob: Job? = null
    private var shutdown = false
    private var completedFolders = 0

    private val _backgroundStatus = MutableStateFlow(BackgroundCacheStatus())
    val backgroundStatus: StateFlow<BackgroundCacheStatus> = _backgroundStatus.asStateFlow()

    private val _manifestUpdates = MutableSharedFlow<Triple<String, String, MediaCacheManifest>>(extraBufferCapacity = 32)
    val manifestUpdates: SharedFlow<Triple<String, String, MediaCacheManifest>> = _manifestUpdates.asSharedFlow()

    private val _folderStatusUpdates = MutableSharedFlow<Triple<String, String, FolderCacheStatus>>(extraBufferCapacity = 32)
    val folderStatusUpdates: SharedFlow<Triple<String, String, FolderCacheStatus>> = _folderStatusUpdates.asSharedFlow()

    private fun key(remote: String, path: String): String =
        "$remote::${path.trim().trim('/')}"

    private fun ensureWorkerStarted() {
        synchronized(lock) {
            if (shutdown || (workerJob?.isActive == true)) return
            workerJob = scope.launch { workerLoop() }
        }
    }

    fun updateConfig(newConfig: MediaCacheConfig) {
        val cfg = newConfig.normalized()
        var shouldWake = false
        var idleCompleted = 0
        synchronized(lock) {
            val prevFingerprints = config.imageSettingsFingerprint() to config.videoSettingsFingerprint()
            val nextFingerprints = cfg.imageSettingsFingerprint() to cfg.videoSettingsFingerprint()
            val placesChanged = config.allRemotes != cfg.allRemotes || config.locations != cfg.locations
            config = cfg

            if (!cfg.enabled) {
                stopped = true
                fgPending = null
                fgActive?.third?.set(true)
                bgPreempt.set(true)
                bgQueue.clear()
                bgQueuedKeys.clear()
                completedKeys.clear()
                idleCompleted = completedFolders
            } else {
                stopped = false
                if (prevFingerprints != nextFingerprints) {
                    completedKeys.clear()
                }
                if (placesChanged) {
                    // Running work stops here; the worker drops queued folders that are no longer chosen.
                    fgPending = fgPending?.takeIf { cfg.covers(it.remote, it.path) }
                    fgActive?.third?.set(true)
                    bgPreempt.set(true)
                }
                if (!cfg.backgroundCrawlEnabled) {
                    bgPreempt.set(true)
                    bgQueue.clear()
                    bgQueuedKeys.clear()
                }
                shouldWake = true
            }
        }

        if (!shouldWake) {
            _backgroundStatus.value = BackgroundCacheStatus(
                isRunning = false,
                completedFolders = idleCompleted
            )
        } else {
            ensureWorkerStarted()
            wakeSignal.trySend(Unit)
        }
    }

    fun openFolder(
        remote: String,
        path: String,
        entries: List<FileEntry>,
        forceRetryReadOnly: Boolean = false
    ) {
        val cleanPath = path.trim().trim('/')
        if (RcloneConfigHelper.isInsideMediaCachePath(cleanPath)) return
        val openKey = key(remote, cleanPath)

        var shouldWake = false
        synchronized(lock) {
            if (!config.enabled || shutdown) return
            stopped = false
            currentOpenKey = openKey
            completedKeys.remove(openKey)

            fgActive?.let { (prevR, prevP, prevCancel) ->
                val prevKey = key(prevR, prevP)
                prevCancel.set(true)
                if (prevKey != openKey && config.backgroundCrawlEnabled && bgQueuedKeys.add(prevKey)) {
                    bgQueue.addFirst(BgCrawlTask(prevR, prevP, depth = 0))
                }
            }

            bgPreempt.set(true)

            if (config.backgroundCrawlEnabled) {
                enqueueChildDirsLocked(remote, entries, depth = 1)
            }

            fgPending = if (config.covers(remote, cleanPath)) {
                ForegroundCacheRequest(
                    remote = remote,
                    path = cleanPath,
                    entries = entries.toList(),
                    forceRetryReadOnly = forceRetryReadOnly
                )
            } else {
                null
            }
            shouldWake = true
        }

        if (shouldWake) {
            ensureWorkerStarted()
            wakeSignal.trySend(Unit)
        }
    }

    fun stopAll() {
        var doneCount = 0
        synchronized(lock) {
            stopped = true
            fgPending = null
            fgActive?.third?.set(true)
            bgPreempt.set(true)
            bgQueue.clear()
            bgQueuedKeys.clear()
            doneCount = completedFolders
        }
        _backgroundStatus.value = BackgroundCacheStatus(
            isRunning = false,
            completedFolders = doneCount
        )
        wakeSignal.trySend(Unit)
    }

    fun clearFolderState(remote: String, path: String) {
        val targetKey = key(remote, path)
        synchronized(lock) {
            fgPending?.let { req ->
                if (key(req.remote, req.path) == targetKey) fgPending = null
            }
            fgActive?.let { (r, p, cancel) ->
                if (key(r, p) == targetKey) cancel.set(true)
            }
            bgQueue.removeAll { key(it.remote, it.path) == targetKey }
            bgQueuedKeys.remove(targetKey)
            completedKeys.remove(targetKey)
        }
    }

    fun shutdown() {
        synchronized(lock) {
            shutdown = true
            stopped = true
            fgPending = null
            fgActive?.third?.set(true)
            bgPreempt.set(true)
            bgQueue.clear()
            bgQueuedKeys.clear()
        }
        wakeSignal.close()
        scope.cancel()
    }

    private fun enqueueChildDirsLocked(remote: String, entries: List<FileEntry>, depth: Int) {
        val dirs = entries
            .filter { RcloneConfigHelper.shouldBackgroundCrawlDir(it, depth) }
            .sortedBy { it.name.lowercase() }
        for (dir in dirs) {
            val k = key(remote, dir.path)
            if (currentOpenKey == k || !config.covers(remote, dir.path)) continue
            if (k in completedKeys || !bgQueuedKeys.add(k)) continue
            bgQueue.addLast(BgCrawlTask(remote = remote, path = dir.path, depth = depth))
        }
    }

    private sealed class WorkItem {
        data class Foreground(
            val req: ForegroundCacheRequest,
            val cancel: AtomicBoolean,
            val cfg: MediaCacheConfig
        ) : WorkItem()

        data class Background(
            val task: BgCrawlTask,
            val preempt: AtomicBoolean,
            val cfg: MediaCacheConfig,
            val queuedRemaining: Int,
            val completedSoFar: Int
        ) : WorkItem()
    }

    private suspend fun workerLoop() {
        while (true) {
            var nextWork: WorkItem? = null
            var idleQueued = 0
            var idleDone = 0
            var isShutdown = false

            synchronized(lock) {
                if (shutdown) {
                    isShutdown = true
                } else if (config.enabled && !stopped) {
                    val fg = fgPending
                    if (fg != null) {
                        fgPending = null
                        val cancel = AtomicBoolean(false)
                        fgActive = Triple(fg.remote, fg.path, cancel)
                        nextWork = WorkItem.Foreground(fg, cancel, config)
                    } else if (config.backgroundCrawlEnabled) {
                        var chosen: BgCrawlTask? = null
                        while (bgQueue.isNotEmpty()) {
                            val cand = bgQueue.removeFirst()
                            val k = key(cand.remote, cand.path)
                            bgQueuedKeys.remove(k)
                            if (!config.covers(cand.remote, cand.path)) continue
                            if (k in completedKeys || manager.isRemoteReadOnly(cand.remote)) continue
                            chosen = cand
                            break
                        }
                        if (chosen != null) {
                            bgPreempt.set(false)
                            nextWork = WorkItem.Background(
                                task = chosen,
                                preempt = bgPreempt,
                                cfg = config,
                                queuedRemaining = bgQueue.size,
                                completedSoFar = completedFolders
                            )
                        }
                    }
                }
                if (nextWork == null) {
                    idleQueued = bgQueue.size
                    idleDone = completedFolders
                }
            }

            if (isShutdown) return

            if (nextWork == null) {
                _backgroundStatus.value = BackgroundCacheStatus(
                    isRunning = false,
                    queuedFolders = idleQueued,
                    completedFolders = idleDone
                )
                val recv = wakeSignal.receiveCatching()
                if (recv.isClosed) return
                continue
            }

            when (val work = nextWork!!) {
                is WorkItem.Foreground -> {
                    val req = work.req
                    val cancel = work.cancel
                    val fgKey = key(req.remote, req.path)
                    try {
                        val status = withContext(NonCancellable) {
                            manager.syncFolder(
                                remote = req.remote,
                                folderPath = req.path,
                                folderEntries = req.entries,
                                config = work.cfg,
                                forceRetryReadOnly = req.forceRetryReadOnly,
                                preemptFlag = cancel,
                                onManifestUpdated = { manifest ->
                                    _manifestUpdates.tryEmit(Triple(req.remote, req.path, manifest))
                                },
                                onProgress = { folderStatus ->
                                    _folderStatusUpdates.tryEmit(Triple(req.remote, req.path, folderStatus))
                                }
                            )
                        }
                        val wasCanceled = cancel.get()
                        synchronized(lock) {
                            if (fgActive?.third === cancel) {
                                fgActive = null
                            }
                            if (!wasCanceled && !status.readOnlySkipped && !stopped) {
                                completedKeys.add(fgKey)
                            }
                        }
                    } catch (e: CancellationException) {
                        synchronized(lock) {
                            if (fgActive?.third === cancel) fgActive = null
                        }
                        throw e
                    }
                }

                is WorkItem.Background -> {
                    val task = work.task
                    val preempt = work.preempt
                    val bgKey = key(task.remote, task.path)
                    if (manager.isLocalStorage(task.remote)) continue

                    _backgroundStatus.value = BackgroundCacheStatus(
                        isRunning = true,
                        activeRemote = task.remote,
                        activePath = task.path,
                        queuedFolders = work.queuedRemaining,
                        completedFolders = work.completedSoFar
                    )

                    val entries = runCatching { backend.list(task.remote, task.path) }.getOrNull()
                    if (preempt.get()) {
                        synchronized(lock) {
                            if (config.enabled && config.backgroundCrawlEnabled && !stopped && bgQueuedKeys.add(bgKey)) {
                                bgQueue.addFirst(task)
                            }
                        }
                        continue
                    }
                    if (entries == null) continue

                    synchronized(lock) {
                        if (config.backgroundCrawlEnabled && !stopped) {
                            enqueueChildDirsLocked(task.remote, entries, task.depth + 1)
                        }
                    }

                    val status = manager.syncFolder(
                        remote = task.remote,
                        folderPath = task.path,
                        folderEntries = entries,
                        config = work.cfg,
                        forceRetryReadOnly = false,
                        preemptFlag = preempt,
                        onManifestUpdated = { manifest ->
                            _manifestUpdates.tryEmit(Triple(task.remote, task.path, manifest))
                        },
                        onProgress = { folderStatus ->
                            _folderStatusUpdates.tryEmit(Triple(task.remote, task.path, folderStatus))
                            val (qLen, doneCnt) = synchronized(lock) { bgQueue.size to completedFolders }
                            _backgroundStatus.value = BackgroundCacheStatus(
                                isRunning = folderStatus.isSyncing,
                                activeRemote = task.remote,
                                activePath = task.path,
                                activeFileName = folderStatus.currentFileName,
                                queuedFolders = qLen,
                                completedFolders = doneCnt
                            )
                        }
                    )

                    val wasPreempted = preempt.get()
                    synchronized(lock) {
                        if (wasPreempted) {
                            if (config.enabled && config.backgroundCrawlEnabled && !stopped && bgQueuedKeys.add(bgKey)) {
                                bgQueue.addFirst(task)
                            }
                        } else if (!status.readOnlySkipped && !stopped) {
                            completedKeys.add(bgKey)
                            completedFolders += 1
                        }
                    }
                }
            }
        }
    }
}
