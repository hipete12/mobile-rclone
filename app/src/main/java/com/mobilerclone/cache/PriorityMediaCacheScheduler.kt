package com.mobilerclone.cache

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean

/** A folder to look at. */
private data class Task(
    val remote: String,
    val path: String,
    val depth: Int = 0,
    /** The folder is the one on the screen. */
    val opened: Boolean = false,
    /** Try again what failed before. */
    val retry: Boolean = false,
    /** Make copies again that are older than this. */
    val refreshBefore: Long? = null,
    /** The content, when it is already known. */
    val entries: List<FileEntry>? = null,
    /** Files of this folder that are part of the total already. */
    val counted: Int = 0
) {
    val key: String get() = folderKey(remote, path)
}

private fun folderKey(remote: String, path: String) = "$remote::$path"

/**
 * Decides which folder the media cache works on, and when it has to wait.
 *
 * One loop looks through folders and counts what has to be converted, a second one converts. The
 * open folder always goes first. File operations, transfers and videos pause both.
 *
 * A third loop makes the copies of pictures that are being uploaded from this device, from the files
 * that are here. It doesn't wait for transfers.
 */
class PriorityMediaCacheScheduler(
    private val manager: FolderMediaCacheManager,
    private val backend: RcloneBackend,
    dispatcher: CoroutineDispatcher = Dispatchers.IO,
    initialConfig: MediaCacheConfig = MediaCacheConfig()
) {
    private class Running(var task: Task, val stop: AtomicBoolean)

    /** A folder with pictures that were uploaded from this device. */
    private class Uploaded(val remote: String, val path: String) {
        val since = System.nanoTime()

        /** No more files are coming. */
        var complete = false
    }

    private val scope = CoroutineScope(SupervisorJob() + dispatcher)
    private val lock = Any()

    // Everything up to `changes` is guarded by `lock`.
    private var config = initialConfig.normalized()
    private var started = false
    private var shutdown = false

    /** Set by the user until a folder is opened again. */
    private var stopped = false
    private val pauses = sortedSetOf<CachePause>()
    private var fileOperations = 0
    private var openKey: String? = null

    /** The opened folder, waiting to be looked at. */
    private var open: Task? = null
    private val queue = ArrayDeque<Task>()
    private var scanning: Task? = null
    private val ready = mutableListOf<Pair<Task, FolderPlan>>()
    private var running: Running? = null
    private val uploaded = LinkedHashMap<String, Uploaded>()

    /** Ends the work on a folder with uploaded pictures. */
    private var stopUploaded: AtomicBoolean? = null

    /** Folders found in this session, so that none is looked through twice. */
    private val seen = HashSet<String>()
    private var processed = 0
    private var total = 0

    /** Counts up with every change, to wake the loops. */
    private val changes = MutableStateFlow(0L)

    private val _backgroundStatus = MutableStateFlow(BackgroundCacheStatus())
    val backgroundStatus: StateFlow<BackgroundCacheStatus> = _backgroundStatus.asStateFlow()

    private val _config = MutableStateFlow(config)
    val currentConfig: StateFlow<MediaCacheConfig> = _config.asStateFlow()

    private val _isCachingUploads = MutableStateFlow(false)

    /** Whether uploaded pictures still wait for their copies. */
    val isCachingUploads: StateFlow<Boolean> = _isCachingUploads.asStateFlow()

    private val _manifestUpdates = MutableSharedFlow<Triple<String, String, MediaCacheManifest>>(
        extraBufferCapacity = 256, onBufferOverflow = BufferOverflow.DROP_OLDEST
    )
    val manifestUpdates: SharedFlow<Triple<String, String, MediaCacheManifest>> = _manifestUpdates.asSharedFlow()

    private val _folderStatusUpdates = MutableSharedFlow<Triple<String, String, FolderCacheStatus>>(
        extraBufferCapacity = 256, onBufferOverflow = BufferOverflow.DROP_OLDEST
    )
    val folderStatusUpdates: SharedFlow<Triple<String, String, FolderCacheStatus>> =
        _folderStatusUpdates.asSharedFlow()

    init {
        manager.setParallelJobs(config.parallelJobs)
    }

    private val isActive get() = config.enabled && !stopped && !shutdown
    private val isPaused get() = fileOperations > 0 || pauses.isNotEmpty()

    /** Copies of uploaded pictures are made while files are transferred, that is what they are for. */
    private val isUploadedPaused get() = fileOperations > 0 || pauses.any { it != CachePause.TRANSFER }
    private val hasWork
        get() = open != null || scanning != null || running != null || queue.isNotEmpty() || ready.isNotEmpty()

    /** Changes the state, wakes the loops and reports the progress. */
    private fun <T> update(change: () -> T): T = synchronized(lock) {
        change().also {
            val isRunning = isActive && hasWork
            val tasks = listOfNotNull(open, scanning, running?.task) + queue + ready.map { it.first }
            val reason = if (fileOperations > 0) CachePause.FILE_OPERATION else pauses.firstOrNull()
            _backgroundStatus.value = BackgroundCacheStatus(
                isRunning = isRunning,
                paused = reason.takeIf { isRunning },
                processedFiles = processed,
                totalFiles = total,
                isScanning = isRunning && (open != null || scanning != null || queue.isNotEmpty()),
                elsewhere = isRunning && openKey != null && tasks.none { it.key == openKey }
            )
            _config.value = config
            showUploaded()
            changes.value++
        }
    }

    private fun showUploaded() {
        _isCachingUploads.value = isActive && (uploaded.isNotEmpty() || stopUploaded != null)
    }

    /** Waits until [take] finds something. */
    private suspend fun <T : Any> next(take: () -> T?): T {
        while (true) {
            val version = changes.value
            synchronized(lock) { if (isActive && !isPaused) take() else null }?.let { return it }
            changes.first { it != version }
        }
    }

    private fun start() {
        val first = update { !started && !shutdown && true.also { started = true } }
        if (first) {
            scope.launch { scanLoop() }
            scope.launch { convertLoop() }
            scope.launch { uploadLoop() }
        }
    }

    /** Counting starts again once everything found before is done. */
    private fun beginSession() {
        if (!hasWork) {
            processed = 0
            total = 0
        }
    }

    private fun uncount(files: Int) {
        total = (total - files).coerceAtLeast(processed)
    }

    /** Ends the conversion that is running after its current files. */
    private fun stopRunning(which: (Task) -> Boolean = { true }) {
        running?.takeIf { which(it.task) }?.stop?.set(true)
    }

    /** Takes waiting folders out. Returns how many of their files were counted. */
    private fun takeWaiting(which: (Task) -> Boolean): Int {
        val taken = listOfNotNull(open).filter(which) + queue.filter(which) + ready.map { it.first }.filter(which)
        open = open?.takeUnless(which)
        queue.removeAll(which)
        ready.removeAll { which(it.first) }
        return taken.sumOf { it.counted }
    }

    private fun enqueueChildren(parent: Task, entries: List<FileEntry>) {
        // A refresh covers all levels. Other folders are only followed to a certain depth.
        val refresh = parent.refreshBefore
        if (refresh == null && !config.backgroundCrawlEnabled) return
        val depth = parent.depth + 1
        val children = entries
            .filter { RcloneConfigHelper.shouldBackgroundCrawlDir(it, if (refresh != null) 1 else depth) }
            .sortedBy { it.name.lowercase() }
            .mapNotNull { dir ->
                val path = dir.path.trim('/')
                val key = folderKey(parent.remote, path)
                if (!config.covers(parent.remote, path)) return@mapNotNull null
                var counted = 0
                if (!seen.add(key)) {
                    if (refresh == null) return@mapNotNull null
                    counted = takeWaiting { it.key == key }
                    stopRunning { it.key == key }
                }
                Task(
                    remote = parent.remote,
                    path = path,
                    depth = depth,
                    opened = openKey == key,
                    retry = parent.retry,
                    refreshBefore = refresh,
                    counted = counted
                )
            }
        if (refresh != null) queue.addAll(0, children) else queue.addAll(children)
    }

    private suspend fun scanLoop() {
        while (true) {
            val (task, cfg) = next {
                val busy = running?.task?.key
                val task = open?.takeIf { it.key != busy }?.also { open = null }
                    ?: queue.firstOrNull { it.key != busy }?.also { queue.remove(it) }
                task?.let {
                    scanning = it
                    it to config
                }
            }
            val found = scan(task, cfg)
            update {
                // Null when the task was taken back while it was being looked at.
                val current = scanning ?: return@update
                scanning = null
                uncount(task.counted)
                val (entries, planned) = found ?: return@update
                if (task.entries == null) enqueueChildren(task, entries)
                if (planned is Planned.Work) {
                    val files = planned.plan.files
                    total += files
                    if (current.opened) stopRunning { !it.opened }
                    val isWatched = current.opened || task.refreshBefore != null
                    val plan = if (isWatched) planned.plan else planned.plan.beginAnywhere()
                    ready += current.copy(counted = files, entries = null) to plan
                }
            }
        }
    }

    private suspend fun scan(task: Task, cfg: MediaCacheConfig): Pair<List<FileEntry>, Planned>? = try {
        if (manager.isLocalStorage(task.remote)) {
            null
        } else {
            val entries = task.entries ?: backend.list(task.remote, task.path)
            val planned = manager.planFolder(
                task.remote, task.path, entries, cfg, task.retry, task.refreshBefore
            ) { _manifestUpdates.tryEmit(Triple(task.remote, task.path, it)) }
            if (planned is Planned.Done) {
                _folderStatusUpdates.tryEmit(Triple(task.remote, task.path, planned.status))
            }
            entries to planned
        }
    } catch (e: CancellationException) {
        throw e
    } catch (_: Throwable) {
        null
    }

    /**
     * Makes copies of the pictures that are uploaded, a while after the first one of a folder has
     * arrived and again when all of them have.
     */
    private suspend fun uploadLoop() {
        while (true) {
            val version = changes.value
            val every = manager.lookEveryMillis
            // Null when only a change can bring new work.
            var wait: Long? = null
            val stop = AtomicBoolean(false)
            val next = synchronized(lock) {
                fun left(folder: Uploaded) =
                    if (folder.complete) 0L else every - (System.nanoTime() - folder.since) / 1_000_000
                val found = uploaded.entries.firstOrNull { left(it.value) <= 0 }
                    ?.takeIf { isActive && !isUploadedPaused }
                if (found == null) {
                    wait = uploaded.values.map(::left).filter { it > 0 }.minOrNull()
                    null
                } else {
                    uploaded.remove(found.key)
                    stopUploaded = stop
                    found.toPair() to config
                }
            }
            if (next == null) {
                val time = wait
                if (time == null) {
                    changes.first { it != version }
                } else {
                    withTimeoutOrNull(time) { changes.first { it != version } }
                }
                continue
            }
            val (item, cfg) = next
            val (key, folder) = item
            val done = try {
                manager.cacheUploaded(folder.remote, folder.path, cfg, stop) {
                    _manifestUpdates.tryEmit(Triple(folder.remote, folder.path, it))
                }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Throwable) {
                true
            }
            val isOver = synchronized(lock) {
                stopUploaded = null
                // Interrupted, for example by a video.
                if (!done && stop.get() && isActive && config.covers(folder.remote, folder.path)) {
                    val again = uploaded.getOrPut(key) { Uploaded(folder.remote, folder.path) }
                    again.complete = again.complete || folder.complete
                }
                showUploaded()
                key !in uploaded
            }
            if (isOver) manager.forgetUploads { remote, path -> folderKey(remote, path) == key }
        }
    }

    private suspend fun convertLoop() {
        while (true) {
            val (plan, stop, cfg) = next {
                val item = ready.firstOrNull { it.first.opened }
                    ?: ready.firstOrNull { it.first.refreshBefore != null }
                    ?: ready.firstOrNull()
                item?.let {
                    ready -= it
                    val stop = AtomicBoolean(false)
                    running = Running(it.first, stop)
                    Triple(it.second, stop, config)
                }
            }
            val outcome = try {
                manager.runPlan(
                    plan, cfg, stop,
                    onManifestUpdated = { _manifestUpdates.tryEmit(Triple(plan.remote, plan.path, it)) },
                    onProgress = { _folderStatusUpdates.tryEmit(Triple(plan.remote, plan.path, it)) },
                    onFile = {
                        update {
                            processed++
                            total = total.coerceAtLeast(processed)
                        }
                    }
                )
            } catch (e: CancellationException) {
                throw e
            } catch (_: Throwable) {
                null
            }
            update {
                val task = running?.task ?: return@update
                running = null
                val left = outcome?.left ?: 0
                val waits = open?.key == task.key || queue.any { it.key == task.key }
                val again = left > 0 && stop.get() && outcome?.moved == false && !waits && isActive &&
                    config.covers(task.remote, task.path) &&
                    (task.opened || task.refreshBefore != null || config.backgroundCrawlEnabled)
                if (again) {
                    // Looked at again, because the folder may have changed until its next turn.
                    queue.addFirst(task.copy(counted = left, retry = false))
                } else {
                    uncount(left)
                }
            }
        }
    }

    fun updateConfig(newConfig: MediaCacheConfig) {
        val cfg = newConfig.normalized()
        manager.setParallelJobs(cfg.parallelJobs)
        update {
            val old = config
            config = cfg
            if (!cfg.enabled) {
                clear()
                return@update
            }
            stopped = false
            if (old.allRemotes != cfg.allRemotes || old.locations != cfg.locations) {
                // Folders that were left out may be wanted now.
                seen.clear()
                uncount(takeWaiting { !cfg.covers(it.remote, it.path) })
            }
            if (!cfg.backgroundCrawlEnabled) {
                uncount(takeWaiting { !it.opened && it.refreshBefore == null })
                stopRunning { !it.opened && it.refreshBefore == null }
            }
            // The folder in work continues with the new settings.
            if (old.copy(parallelJobs = cfg.parallelJobs) != cfg) {
                stopRunning()
                stopUploaded?.set(true)
            }
            dropUploaded { remote, path -> !cfg.covers(remote, path) }
        }
        if (cfg.enabled) start()
    }

    fun openFolder(
        remote: String,
        path: String,
        entries: List<FileEntry>,
        forceRetryReadOnly: Boolean = false
    ) {
        val cleanPath = path.trim('/')
        if (RcloneConfigHelper.isInsideMediaCachePath(cleanPath) || !synchronized(lock) { config.enabled }) return
        val key = folderKey(remote, cleanPath)
        update {
            stopped = false
            beginSession()
            // An unfinished refresh of this folder goes on.
            val old = (listOfNotNull(open, scanning, running?.task) + queue + ready.map { it.first })
                .find { it.key == key }
            val counted = takeWaiting { it.key == key }
            // The folder that was open before waits in the queue, or is dropped.
            open?.let {
                open = null
                if (config.backgroundCrawlEnabled || it.refreshBefore != null) queue.addFirst(it) else uncount(it.counted)
            }
            queue.replaceAll { it.copy(opened = false) }
            ready.replaceAll { (task, plan) -> task.copy(opened = false) to plan }
            running?.let { it.task = it.task.copy(opened = false) }
            scanning = scanning?.copy(opened = false)
            if (!config.backgroundCrawlEnabled) {
                uncount(takeWaiting { it.refreshBefore == null })
                stopRunning { it.refreshBefore == null }
            }
            stopRunning { it.key == key }

            openKey = key
            seen += key
            val task = Task(
                remote = remote,
                path = cleanPath,
                opened = true,
                retry = forceRetryReadOnly,
                refreshBefore = old?.refreshBefore,
                entries = entries.toList(),
                counted = counted
            )
            enqueueChildren(task, entries)
            if (config.covers(remote, cleanPath)) open = task else uncount(counted)
        }
        start()
    }

    /** Makes all copies in a folder and everything below it again, with the current settings. */
    fun refreshFolder(remote: String, path: String) {
        val cleanPath = path.trim('/')
        val key = folderKey(remote, cleanPath)
        update {
            stopped = false
            beginSession()
            val counted = takeWaiting { it.key == key }
            stopRunning { it.key == key }
            seen += key
            queue.addFirst(
                Task(
                    remote = remote,
                    path = cleanPath,
                    opened = openKey == key,
                    retry = true,
                    refreshBefore = System.currentTimeMillis(),
                    counted = counted
                )
            )
        }
        start()
    }

    /**
     * Call this when a file from this device has arrived on a remote. If it is a picture, its copy is
     * made soon, without downloading it. [isNew] is false for files that were there already. The caller
     * deletes a [temporary] file afterwards; it is moved away when it is still needed.
     */
    fun addUploaded(remote: String, path: String, file: File, temporary: Boolean, isNew: Boolean) {
        val clean = path.trim('/')
        val folder = RcloneConfigHelper.parentPath(clean)
        val entry = FolderMediaCacheManager.mediaEntry(clean.substringAfterLast('/'))
        val isPicture = RcloneConfigHelper.isImageEntry(entry)
        if (RcloneConfigHelper.isInsideMediaCachePath(clean) || !RcloneConfigHelper.isCacheableMediaEntry(entry)) return
        if (synchronized(lock) { !config.enabled || !config.covers(remote, folder) || (temporary && stopped) }) return
        // Videos take long and a lot of power. They are left to the normal caching.
        if (temporary && !(isPicture && isNew)) return
        if (isNew && isPicture) update { uploaded.getOrPut(folderKey(remote, folder)) { Uploaded(remote, folder) } }
        manager.addLocalCopy(remote, clean, file, temporary)
        if (isNew && isPicture) start()
    }

    /** The same for a file or folder of the local storage that was copied to [path]. */
    suspend fun addUploadedFromStorage(storagePath: String, remote: String, path: String) {
        for ((inside, file) in manager.localMedia(storagePath)) {
            val target = if (inside.isEmpty()) path else RcloneConfigHelper.joinPath(path, inside)
            addUploaded(remote, target, file, temporary = false, isNew = true)
        }
    }

    /** Nothing more is uploaded to this remote for now. */
    fun finishUploads(remote: String) = update {
        uploaded.values.filter { it.remote == remote }.forEach { it.complete = true }
    }

    private fun dropUploaded(which: (remote: String, path: String) -> Boolean) {
        uploaded.values.removeAll { which(it.remote, it.path) }
        scope.launch { manager.forgetUploads(which) }
    }

    /** Waits or goes on, for example while files are uploaded. */
    fun setPaused(reason: CachePause, paused: Boolean) {
        if (synchronized(lock) { reason in pauses } == paused) return
        update {
            if (paused) {
                pauses += reason
                stopRunning()
                if (isUploadedPaused) stopUploaded?.set(true)
            } else {
                pauses -= reason
            }
        }
    }

    /**
     * Runs [block], which moves, renames or deletes [paths] (remote to path, old and new places).
     * All work waits meanwhile, and nothing is written to these paths once [block] starts.
     */
    suspend fun <T> duringFileOperation(paths: List<Pair<String, String>>, block: suspend () -> T): T {
        val affected = FileOperation(paths)
        update {
            fileOperations++
            stopRunning()
            stopUploaded?.set(true)
            uncount(takeWaiting { affected.affects(it.remote, it.path) })
            scanning?.takeIf { affected.affects(it.remote, it.path) }?.let {
                uncount(it.counted)
                scanning = null
            }
            seen.removeAll { affected.affects(it.substringBefore("::"), it.substringAfter("::")) }
        }
        try {
            val operation = manager.beginFileOperation(paths)
            try {
                return block()
            } finally {
                manager.endFileOperation(operation)
            }
        } finally {
            withContext(NonCancellable) { update { fileOperations-- } }
        }
    }

    private fun clear() {
        takeWaiting { true }
        scanning = null
        seen.clear()
        stopRunning()
        stopUploaded?.set(true)
        dropUploaded { _, _ -> true }
        processed = 0
        total = 0
    }

    /** Stops all work until a folder is opened again. */
    fun stopAll() = update {
        stopped = true
        clear()
    }

    fun clearFolderState(remote: String, path: String) {
        val key = folderKey(remote, path.trim('/'))
        update {
            uncount(takeWaiting { it.key == key })
            stopRunning { it.key == key }
            seen -= key
        }
    }

    fun shutdown() {
        update {
            shutdown = true
            clear()
        }
        scope.cancel()
    }
}
