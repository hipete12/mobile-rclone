package com.mobilerclone.ui

import com.mobilerclone.BackgroundJobs
import com.mobilerclone.JobHold
import com.mobilerclone.JobSettings
import com.mobilerclone.cache.BackgroundCacheStatus
import com.mobilerclone.cache.CacheLocation
import com.mobilerclone.cache.CachePause
import com.mobilerclone.cache.FolderCacheStatus
import com.mobilerclone.cache.FolderMediaCacheManager
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.cache.MediaCacheManifest
import com.mobilerclone.rclone.BackendTemplate
import com.mobilerclone.rclone.ClipboardEntry
import com.mobilerclone.rclone.ClipboardMode
import com.mobilerclone.rclone.ClipboardState
import com.mobilerclone.rclone.CryptSetupRequest
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.OpenStrategy
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.rclone.SecuritySummary
import com.mobilerclone.rclone.StreamRegistration
import com.mobilerclone.rclone.TransferJob
import com.mobilerclone.rclone.TransferLimits
import com.mobilerclone.tags.FileMove
import com.mobilerclone.tags.Place
import com.mobilerclone.tags.TagFilter
import com.mobilerclone.tags.TagKeeper
import com.mobilerclone.tags.TagTable
import com.mobilerclone.tags.attempt
import com.mobilerclone.ui.theme.AppThemeMode
import com.mobilerclone.upload.UploadBatch
import com.mobilerclone.upload.UploadQueueEvent
import com.mobilerclone.upload.UploadQueueManager
import java.io.File
import kotlinx.coroutines.CoroutineDispatcher
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import kotlin.random.Random

enum class AppTab { EXPLORER, REMOTES, TRANSFERS, SETTINGS }

enum class SortOrder { NAME_ASC, NAME_DESC, SIZE_DESC, MODIFIED_DESC, RANDOM }

/**
 * How the random order is mixed. Only the first [count] entries are: what was found later follows at the
 * end, so that nothing moves.
 */
data class Mixed(val seed: Long = 0, val count: Int = Int.MAX_VALUE) {
    /** Looks random, and is the same each time. */
    fun place(path: String): Long {
        var x = path.hashCode() * -0x61c8864680b583ebL + seed
        x = (x xor (x ushr 30)) * -0x40a7b892e31b1a47L
        x = (x xor (x ushr 27)) * -0x6b2fb644ecceee15L
        return x xor (x ushr 31)
    }
}

enum class ExplorerViewMode { LIST, GRID }

data class SessionNavSnapshot(
    val activeTab: AppTab = AppTab.EXPLORER,
    val currentRemote: String = "local",
    val currentPath: String = "",
    val viewMode: ExplorerViewMode = ExplorerViewMode.LIST,
    val isGridFullScreen: Boolean = false,
    val sortOrder: SortOrder = SortOrder.NAME_ASC,
    val searchQuery: String = ""
)

sealed class ProgressDetailTarget {
    data class Batch(val batchId: String) : ProgressDetailTarget()
    data class Job(val jobId: String) : ProgressDetailTarget()
    data object MediaCache : ProgressDetailTarget()
}

data class GridViewConfig(
    val columns: Int = DEFAULT_COLUMNS,
    val spacingDp: Int = DEFAULT_SPACING_DP,
    val showLabels: Boolean = true
) {
    fun normalized(): GridViewConfig = copy(
        columns = columns.coerceIn(MIN_COLUMNS, MAX_COLUMNS),
        spacingDp = spacingDp.coerceIn(MIN_SPACING_DP, MAX_SPACING_DP)
    )

    companion object {
        const val MIN_COLUMNS = 1
        const val MAX_COLUMNS = 6
        const val DEFAULT_COLUMNS = 3

        const val MIN_SPACING_DP = 0
        const val MAX_SPACING_DP = 24
        const val DEFAULT_SPACING_DP = 8
    }
}

data class EditorDocument(
    val remote: String,
    val path: String,
    val fileName: String,
    val content: String,
    val originalContent: String,
    val isNew: Boolean
) {
    val isDirty: Boolean get() = content != originalContent
}

data class ImageViewerState(
    val remote: String,
    val entries: List<FileEntry>,
    val currentIndex: Int,
    /** Shows the small copies, where there are some. */
    val preferCached: Boolean = true
) {
    val currentEntry: FileEntry? get() = entries.getOrNull(currentIndex)
}

/** The video in the built-in player. */
data class VideoPlayerState(
    val remote: String,
    val entry: FileEntry,
    /** The small copy in the media cache, if there is one that can be played. */
    val copy: FileEntry? = null,
    val showCopy: Boolean = false,
    /** Null until the stream is ready. */
    val stream: StreamRegistration? = null,
    /** Where the player starts. */
    val startMs: Long = 0,
    /** Loaded parts of the file, from 0 to 1. */
    val loaded: List<ClosedFloatingPointRange<Float>> = emptyList(),
    /** The stream could not be started. */
    val error: String? = null
) {
    /** The file that is played. */
    val source: FileEntry get() = copy?.takeIf { showCopy } ?: entry
}

data class MainUiState(
    val isInitializing: Boolean = true,
    val activeTab: AppTab = AppTab.EXPLORER,
    val themeMode: AppThemeMode = AppThemeMode.SYSTEM,
    val security: SecuritySummary = SecuritySummary(),
    val templates: List<BackendTemplate> = emptyList(),
    val remotes: List<RemoteInfo> = emptyList(),

    // Explorer state
    val currentRemote: String = "local",
    val currentPath: String = "",
    val entries: List<FileEntry> = emptyList(),
    /** Remote and path of the folder that was loaded last. [entries] are its files, if there are any. */
    val shownFolder: Pair<String, String>? = null,
    val searchQuery: String = "",
    val sortOrder: SortOrder = SortOrder.NAME_ASC,
    val viewMode: ExplorerViewMode = ExplorerViewMode.LIST,
    val gridConfig: GridViewConfig = GridViewConfig(),
    val isGridFullScreen: Boolean = false,
    val useBuiltinImageViewer: Boolean = true,
    val imageViewer: ImageViewerState? = null,
    val useBuiltinVideoPlayer: Boolean = true,
    val videoPlayer: VideoPlayerState? = null,
    val mediaCacheConfig: MediaCacheConfig = MediaCacheConfig(),
    val folderCacheStatus: FolderCacheStatus? = null,
    val backgroundCacheStatus: BackgroundCacheStatus = BackgroundCacheStatus(),
    val transferLimits: TransferLimits = TransferLimits(),
    val jobSettings: JobSettings = JobSettings(),
    /** Why background jobs wait now, if they do. */
    val jobHold: JobHold? = null,
    val currentFolderCacheManifest: MediaCacheManifest = MediaCacheManifest(),
    val tags: ListedTags = ListedTags(),
    /** Set while the grid shows the pictures of all subfolders. [entries] are what was found then. */
    val subfolders: SubfolderView? = null,
    val mixed: Mixed = Mixed(),
    val selectedPaths: Set<String> = emptySet(),
    val clipboard: ClipboardState? = null,
    val isLoadingFiles: Boolean = false,

    // Editor state
    val editorDoc: EditorDocument? = null,
    val isSavingEditor: Boolean = false,

    // Transfers & streaming state
    val uploadBatches: List<UploadBatch> = emptyList(),
    val transfers: List<TransferJob> = emptyList(),
    val activeStream: StreamRegistration? = null,
    val progressDetailTarget: ProgressDetailTarget? = null,

    // Feedback
    val statusMessage: String? = null,
    val errorMessage: String? = null
) {
    /** The open storage keeps its files on this device, so its previews are never cached. */
    val isOnThisDevice: Boolean
        get() = currentRemote == MediaCacheConfig.LOCAL_REMOTE ||
            remotes.any { it.name == currentRemote && it.isLocalStorage }

    /** Small copies are made for the open folder. */
    val cachesCurrentFolder: Boolean get() = cachesFolder(currentPath)

    /** Whether small copies are kept in this folder of the current remote. */
    fun cachesFolder(path: String): Boolean = !isOnThisDevice && mediaCacheConfig.caches(currentRemote, path)

    /** The files of this folder are listed. */
    fun listsFolder(path: String): Boolean = subfolders?.folders?.contains(path) ?: (path == currentPath)

    /** What the media cache has of the folder that [entry] is in. */
    fun manifestOf(entry: FileEntry): MediaCacheManifest =
        if (subfolders == null) currentFolderCacheManifest
        else subfolders.manifests[RcloneConfigHelper.parentPath(entry.path)] ?: MediaCacheManifest()

    /** The copy of a picture or video in the media cache of its folder. */
    fun cachedCopy(entry: FileEntry): FileEntry? {
        val record = manifestOf(entry).entries[entry.name]?.takeIf { it.cachedFileName.isNotBlank() } ?: return null
        val folder = RcloneConfigHelper.parentPath(entry.path)
        return entry.copy(
            name = record.cachedFileName,
            path = RcloneConfigHelper.joinPath(RcloneConfigHelper.mediaCacheDirPath(folder), record.cachedFileName),
            size = if (record.cachedSize > 0) record.cachedSize else entry.size,
            mimeType = record.cachedMimeType.ifBlank { entry.mimeType },
            modTimeMillis = if (record.updatedAtMillis > 0) record.updatedAtMillis else entry.modTimeMillis
        )
    }

    /** With what is known of the media cache in a listed folder. A copy can be found or finished while its video plays. */
    fun withManifest(folder: String, manifest: MediaCacheManifest): MainUiState {
        val next = if (subfolders == null) {
            copy(currentFolderCacheManifest = manifest)
        } else {
            copy(subfolders = subfolders.copy(manifests = subfolders.manifests + (folder to manifest)))
        }
        val video = videoPlayer?.takeIf {
            !it.showCopy && it.remote == currentRemote && RcloneConfigHelper.parentPath(it.entry.path) == folder.trim('/')
        } ?: return next
        return next.copy(videoPlayer = video.copy(copy = next.playableCopy(video.entry)))
    }

    /** The small copy of a video, if there is one that can be played. */
    fun playableCopy(video: FileEntry): FileEntry? = cachedCopy(video)?.takeIf(RcloneConfigHelper::isVideoEntry)

    /** The remotes whose previews can be cached. */
    val onlineRemotes: List<String>
        get() = remotes.filterNot { it.isLocalStorage || it.name == MediaCacheConfig.LOCAL_REMOTE }.map { it.name }

    /** Files are being uploaded, downloaded, copied or moved. */
    val isTransferring: Boolean
        get() = uploadBatches.any { it.isActive } || transfers.any { it.isUnfinished }

    /** There is work that [jobHold] keeps from being done. */
    val isSomethingHeld: Boolean
        get() = jobHold != null && (isTransferring || backgroundCacheStatus.isVisible)

    /** The entries that can be shown, whatever their tags are. */
    private fun isShown(entry: FileEntry, query: String): Boolean =
        (mediaCacheConfig.showHiddenCacheFolders || !RcloneConfigHelper.isHiddenAppEntry(entry)) &&
            (query.isEmpty() || query in entry.name.lowercase())

    /** How many files and folders there are without the filter for tags. */
    val countWithoutTagFilter: Int by lazy(LazyThreadSafetyMode.PUBLICATION) {
        val query = searchQuery.trim().lowercase()
        entries.count { isShown(it, query) }
    }

    /** What is shown in random order. A tag to sort by wins. */
    val isMixed: Boolean get() = sortOrder == SortOrder.RANDOM && tags.sortBy == null

    private class Sortable(val entry: FileEntry, val section: Int, val folder: Int, val value: Double, val found: Int, val random: Long)

    val visibleEntries: List<FileEntry> by lazy(LazyThreadSafetyMode.PUBLICATION) {
        val query = searchQuery.trim().lowercase()
        val shown = entries.withIndex().filter { (_, entry) ->
            isShown(entry, query) && (tags.filter == null || tags.filter.shows(tags.tableOf(entry), entry))
        }
        // By folder, unless all are mixed.
        val folders = if (subfolders == null || isMixed) {
            emptyMap()
        } else {
            shown.map { RcloneConfigHelper.parentPath(it.value.path) }.distinct()
                .sortedWith(compareBy(folderOrder, ::folderKey)).withIndex().associate { (i, folder) -> folder to i }
        }
        val sortable = shown.map { (i, entry) ->
            Sortable(
                entry,
                section = when {
                    subfolders != null -> 0
                    viewMode == ExplorerViewMode.LIST -> if (entry.isDir) 0 else 1
                    entry.isDir -> 2
                    RcloneConfigHelper.isImageEntry(entry) -> 0
                    RcloneConfigHelper.isVideoEntry(entry) -> 1
                    else -> 3
                },
                folder = if (folders.isEmpty()) 0 else folders.getValue(RcloneConfigHelper.parentPath(entry.path)),
                value = tags.sortBy?.let { tags.value(entry, it) } ?: 0.0,
                found = if (!isMixed || i < mixed.count) 0 else i,
                random = if (!isMixed || entry.isDir || i >= mixed.count) 0 else mixed.place(entry.path)
            )
        }
        val byName = compareBy<Sortable, String>(String.CASE_INSENSITIVE_ORDER) { it.entry.name }
        val order: Comparator<Sortable> = when {
            tags.sortBy != null -> compareByDescending<Sortable> { it.value }.then(byName)
            else -> when (sortOrder) {
                SortOrder.NAME_ASC -> byName
                SortOrder.NAME_DESC -> byName.reversed()
                SortOrder.SIZE_DESC -> compareByDescending<Sortable> { it.entry.size }.then(byName)
                SortOrder.MODIFIED_DESC -> compareByDescending<Sortable> { it.entry.modTimeMillis }.then(byName)
                SortOrder.RANDOM -> compareBy<Sortable>({ it.found }, { it.random }).then(byName)
            }
        }
        sortable.sortedWith(compareBy<Sortable>({ it.section }, { it.folder }).then(order)).map { it.entry }
    }

    /** What is selected and can be seen. Nothing else may be changed. */
    val selectedEntries: List<FileEntry> get() = visibleEntries.filter { it.path in selectedPaths }
}

sealed class UiEvent {
    data class OpenStreamUrl(val registration: StreamRegistration, val alwaysChoose: Boolean = false) : UiEvent()
    data class OpenProxyContent(val remote: String, val entry: FileEntry, val alwaysChoose: Boolean = false) : UiEvent()
    data class DownloadAndOpen(val remote: String, val entry: FileEntry, val alwaysChoose: Boolean = false) : UiEvent()
    data class LaunchOAuthBrowser(val authUrl: String, val provider: String) : UiEvent()
    data class TransfersStarted(val count: Int) : UiEvent()
}

class MainController(
    val backend: RcloneBackend,
    private val initializer: suspend () -> Unit = {},
    dispatcher: CoroutineDispatcher = Dispatchers.Main.immediate,
    initialGridConfig: GridViewConfig = GridViewConfig(),
    private val onGridConfigChanged: (GridViewConfig) -> Unit = {},
    private val mediaCacheManager: FolderMediaCacheManager? = null,
    initialMediaCacheConfig: MediaCacheConfig = MediaCacheConfig(),
    private val onMediaCacheConfigChanged: (MediaCacheConfig) -> Unit = {},
    private val uploadQueueManager: UploadQueueManager? = null,
    initialTransferLimits: TransferLimits = TransferLimits(),
    private val onTransferLimitsChanged: (TransferLimits) -> Unit = {},
    initialUseBuiltinImageViewer: Boolean = true,
    private val onUseBuiltinImageViewerChanged: (Boolean) -> Unit = {},
    initialUseBuiltinVideoPlayer: Boolean = true,
    private val onUseBuiltinVideoPlayerChanged: (Boolean) -> Unit = {},
    initialThemeMode: AppThemeMode = AppThemeMode.SYSTEM,
    private val onThemeModeChanged: (AppThemeMode) -> Unit = {},
    /** Where files are downloaded to when they are opened in another app. */
    private val openCacheDir: File? = null,
    private val onStreamStopped: () -> Unit = {},
    private val jobs: BackgroundJobs = BackgroundJobs(),
    /** The remote that was open when the app was used last. */
    private val lastRemote: String? = null,
    private val onRemoteOpened: (String) -> Unit = {},
    tagKeeper: TagKeeper = TagKeeper(backend, CoroutineScope(SupervisorJob() + dispatcher)),
    initialKnownTags: List<String> = emptyList(),
    onKnownTagsChanged: (List<String>) -> Unit = {},
    /** What a double tap in the grid adds. */
    initialGridTag: String? = null,
    onGridTagChanged: (String) -> Unit = {},
    maxSubfolderFiles: Int = MAX_SUBFOLDER_FILES
) {
    private val scope = CoroutineScope(SupervisorJob() + dispatcher)
    private val _state = MutableStateFlow(
        MainUiState(
            themeMode = initialThemeMode,
            gridConfig = initialGridConfig.normalized(),
            useBuiltinImageViewer = initialUseBuiltinImageViewer,
            useBuiltinVideoPlayer = initialUseBuiltinVideoPlayer,
            mediaCacheConfig = initialMediaCacheConfig.normalized(),
            transferLimits = initialTransferLimits.normalized(),
            uploadBatches = uploadQueueManager?.batches?.value ?: emptyList(),
            tags = ListedTags(known = initialKnownTags, gridTag = usableGridTag(initialGridTag)),
            jobSettings = jobs.settings.value,
            jobHold = jobs.hold.value
        )
    )
    val state: StateFlow<MainUiState> = _state.asStateFlow()

    /** Everything about the tags of the listed files. */
    val tagging = Tagging(_state, scope, tagKeeper, onKnownTagsChanged, onGridTagChanged)
    private val subfolderSearch = SubfolderSearch(backend, mediaCacheManager, _state, scope, tagging, tagKeeper, maxSubfolderFiles)

    /** Where a download of the streamed file would be. */
    private var streamedFile: File? = null
    private var videoJob: Job? = null

    private val limitsLock = Mutex()

    /** Counts the times a folder was loaded. An answer that comes after the next question is not shown. */
    private var folderLoads = 0

    private val _events = MutableSharedFlow<UiEvent>(extraBufferCapacity = 16)
    val events: SharedFlow<UiEvent> = _events.asSharedFlow()

    init {
        tagging.start()
        scope.launch { jobs.settings.collect { settings -> _state.update { it.copy(jobSettings = settings) } } }
        scope.launch { jobs.hold.collect { hold -> _state.update { it.copy(jobHold = hold) } } }
        scope.launch {
            // The one shown before the start is not a choice.
            _state.filter { !it.isInitializing && it.remotes.isNotEmpty() }.map { it.currentRemote }.distinctUntilChanged()
                .collect { onRemoteOpened(it) }
        }
        mediaCacheManager?.backgroundScheduler?.let { scheduler ->
            scheduler.updateConfig(initialMediaCacheConfig.normalized())
            scope.launch {
                scheduler.manifestUpdates.collect { (remote, path, manifest) ->
                    _state.update { cur ->
                        if (cur.currentRemote == remote && cur.listsFolder(path)) {
                            cur.withManifest(path, manifest)
                        } else {
                            cur
                        }
                    }
                }
            }
            scope.launch {
                scheduler.folderStatusUpdates.collect { (remote, path, status) ->
                    _state.update { cur ->
                        if (cur.currentRemote == remote && cur.currentPath == path) {
                            cur.copy(folderCacheStatus = status)
                        } else {
                            cur
                        }
                    }
                }
            }
            scope.launch {
                scheduler.backgroundStatus.collect { bgStatus ->
                    _state.update { cur -> cur.copy(backgroundCacheStatus = bgStatus) }
                }
            }
            // The media cache waits while files are transferred or a video plays.
            scope.launch {
                _state.map { it.activeStream != null || it.videoPlayer != null }.distinctUntilChanged()
                    .collect { scheduler.setPaused(CachePause.PLAYBACK, it) }
            }
            scope.launch {
                _state.map { it.isTransferring }.distinctUntilChanged().collectLatest { transferring ->
                    scheduler.setPaused(CachePause.TRANSFER, transferring)
                    // Jobs of the engine don't report when they are done.
                    while (transferring) {
                        delay(TRANSFER_POLL_MS)
                        refreshTransfersInternal()
                    }
                }
            }
        }
        uploadQueueManager?.let { queue ->
            scope.launch {
                queue.batches.collect { batches ->
                    _state.update { cur -> cur.copy(uploadBatches = batches) }
                }
            }
            scope.launch {
                queue.events.collect { event ->
                    when (event) {
                        is UploadQueueEvent.BatchCompleted -> {
                            val snap = _state.value
                            if (snap.currentRemote == event.batch.dstRemote) reload(snap.currentRemote, event.batch.dstDir)
                            refreshTransfersInternal()
                        }
                        is UploadQueueEvent.BatchNotice -> {
                            _state.update { cur ->
                                if (event.isError) {
                                    cur.copy(errorMessage = event.message)
                                } else {
                                    cur.copy(statusMessage = event.message, errorMessage = null)
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fun captureNavSnapshot(): SessionNavSnapshot {
        val cur = _state.value
        return SessionNavSnapshot(
            activeTab = cur.activeTab,
            currentRemote = cur.currentRemote,
            currentPath = cur.currentPath,
            viewMode = cur.viewMode,
            isGridFullScreen = cur.isGridFullScreen,
            sortOrder = cur.sortOrder,
            searchQuery = cur.searchQuery
        )
    }

    fun start(restoreState: SessionNavSnapshot? = null) {
        scope.launch {
            _state.update { it.copy(isInitializing = true, errorMessage = null) }
            runCatching {
                initializer()
                val sec = backend.securityInfo()
                val templates = backend.supportedBackends()
                val remotes = backend.listRemotes()
                val restoredValidRemote = restoreState?.currentRemote
                    ?.takeIf { target -> remotes.any { it.name == target } }
                val initialRemote = restoredValidRemote
                    ?: lastRemote?.takeIf { target -> remotes.any { it.name == target } }
                    ?: remotes.firstOrNull { it.isDefaultLocal }?.name
                    ?: remotes.firstOrNull()?.name
                    ?: "local"
                val initialPath = if (restoredValidRemote != null) restoreState.currentPath else ""
                _state.update {
                    it.copy(
                        isInitializing = false,
                        security = sec,
                        templates = templates,
                        remotes = remotes,
                        activeTab = restoreState?.activeTab ?: AppTab.EXPLORER,
                        currentRemote = initialRemote,
                        currentPath = initialPath,
                        viewMode = restoreState?.viewMode ?: ExplorerViewMode.LIST,
                        isGridFullScreen = restoreState?.isGridFullScreen ?: false,
                        sortOrder = restoreState?.sortOrder ?: SortOrder.NAME_ASC,
                        searchQuery = restoreState?.searchQuery ?: ""
                    )
                }
                if (remotes.isNotEmpty()) {
                    val ok = loadDirectoryInternal(initialRemote, initialPath)
                    if (!ok && restoreState != null && initialPath.isNotEmpty()) {
                        _state.update { it.copy(currentPath = "") }
                        loadDirectoryInternal(initialRemote, "")
                    }
                }
                refreshTransfersInternal()
            }.onFailure { err ->
                _state.update {
                    it.copy(isInitializing = false, errorMessage = err.message ?: "Initialization failed")
                }
            }
        }
    }

    fun selectTab(tab: AppTab) {
        _state.update {
            it.copy(
                activeTab = tab,
                isGridFullScreen = if (tab == AppTab.EXPLORER) it.isGridFullScreen else false
            )
        }
        if (tab == AppTab.TRANSFERS) {
            refreshTransfers()
        } else if (tab == AppTab.REMOTES || tab == AppTab.SETTINGS) {
            refreshRemotes()
        }
    }

    fun clearMessages() {
        _state.update { it.copy(statusMessage = null, errorMessage = null) }
    }

    fun setSearchQuery(query: String) {
        _state.update { it.copy(searchQuery = query) }
    }

    fun setSortOrder(order: SortOrder) {
        tagging.sortBy(null)
        // Choosing the random order again mixes again.
        _state.update {
            val count = if (it.subfolders?.isRunning == true) it.entries.size else Int.MAX_VALUE
            it.copy(sortOrder = order, mixed = if (order == SortOrder.RANDOM) Mixed(Random.nextLong(), count) else it.mixed)
        }
    }

    /** Shows the pictures and videos of all folders below the open one too, or only this folder again. */
    fun showSubfolders(on: Boolean) {
        val s = _state.value
        if (on == (s.subfolders != null)) return
        if (on) {
            // An answer for the folder alone must not replace what is found.
            folderLoads++
            _state.update { it.copy(viewMode = ExplorerViewMode.GRID, selectedPaths = emptySet()) }
            subfolderSearch.start()
        } else {
            leaveSubfolders()
            refreshCurrentDirectory()
        }
    }

    fun stopSubfolderSearch() = subfolderSearch.stop()

    /** Shows only files that fit, in the open folder or also in everything below it. */
    fun filterByTags(filter: TagFilter?, inSubfolders: Boolean = _state.value.subfolders != null) {
        val wanted = filter?.takeIf { it.conditions.isNotEmpty() }
        val view = _state.value.subfolders
        when {
            view != null && !inSubfolders -> {
                showSubfolders(false)
                tagging.setFilter(wanted)
            }
            // Known before the search, so that it only collects these.
            view == null && inSubfolders && wanted != null -> {
                tagging.setFilter(wanted)
                showSubfolders(true)
            }
            view == null || view.hasAll || view.filter == wanted -> tagging.setFilter(wanted)
            else -> {
                _state.update { it.copy(selectedPaths = emptySet()) }
                tagging.setFilter(wanted)
                subfolderSearch.start()
            }
        }
    }

    private fun leaveSubfolders() {
        if (_state.value.subfolders == null) return
        subfolderSearch.cancel()
        tagging.leave()
        _state.update {
            it.copy(
                subfolders = null,
                entries = emptyList(),
                selectedPaths = emptySet(),
                mixed = it.mixed.copy(count = Int.MAX_VALUE),
                tags = it.tags.left()
            )
        }
    }

    fun enterGridView(config: GridViewConfig, fullScreen: Boolean = false) {
        val normalized = config.normalized()
        _state.update {
            it.copy(
                viewMode = ExplorerViewMode.GRID,
                gridConfig = normalized,
                isGridFullScreen = fullScreen
            )
        }
        onGridConfigChanged(normalized)
    }

    fun updateGridConfig(config: GridViewConfig) {
        val normalized = config.normalized()
        _state.update { it.copy(gridConfig = normalized) }
        onGridConfigChanged(normalized)
    }

    fun setGridFullScreen(enabled: Boolean) {
        _state.update { s ->
            val effective = enabled && s.viewMode == ExplorerViewMode.GRID
            s.copy(isGridFullScreen = effective)
        }
    }

    fun toggleGridFullScreen() {
        val s = _state.value
        setGridFullScreen(!s.isGridFullScreen)
    }

    fun exitGridView() {
        _state.update { it.copy(viewMode = ExplorerViewMode.LIST, isGridFullScreen = false) }
        showSubfolders(false)
    }

    fun updateMediaCacheConfig(config: MediaCacheConfig) {
        val normalized = config.normalized()
        _state.update { it.copy(mediaCacheConfig = normalized) }
        onMediaCacheConfigChanged(normalized)
        mediaCacheManager?.backgroundScheduler?.updateConfig(normalized)
        val s = _state.value
        if (normalized.enabled) {
            if (!s.cachesCurrentFolder) _state.update { it.copy(folderCacheStatus = null) }
            // A folder that is still loading does this when it is there.
            if (!s.isLoadingFiles) cacheOpenFolder()
        } else {
            _state.update {
                it.copy(
                    folderCacheStatus = null,
                    backgroundCacheStatus = BackgroundCacheStatus(),
                    currentFolderCacheManifest = MediaCacheManifest(),
                    subfolders = it.subfolders?.copy(manifests = emptyMap())
                )
            }
        }
    }

    /** Has a folder of the current remote take part in the media cache, with everything in it, or not any more. */
    fun chooseFolder(path: String, takePart: Boolean) {
        val s = _state.value
        val place = CacheLocation(s.currentRemote, path).normalized()
        val name = place.path.substringAfterLast('/')
        updateMediaCacheConfig(s.mediaCacheConfig.run { if (takePart) withPlace(place) else withoutPlace(place) })
        val message = if (takePart) {
            "$name is cached from now on. Copies are made when you open it"
        } else {
            "$name isn't cached any more. Copies that are there stay"
        }
        _state.update { it.copy(statusMessage = message) }
    }

    /** Folders that were chosen for the cache stay so under their new name. */
    private fun onFolderMoved(from: CacheLocation, to: CacheLocation) {
        val config = _state.value.mediaCacheConfig
        val places = config.locations.map { it.afterMove(from, to) }
        if (places != config.locations) updateMediaCacheConfig(config.copy(locations = places))
    }

    private fun cacheOpenFolder() {
        val s = _state.value
        if (s.subfolders == null) {
            triggerFolderCacheSync(s.currentRemote, s.currentPath, s.entries, forceRetryReadOnly = true)
            return
        }
        // The list has the pictures of all folders, and the cache needs everything in this one.
        scope.launch {
            val entries = runCatching { backend.list(s.currentRemote, s.currentPath) }.getOrNull() ?: return@launch
            val isOpen = _state.value.run { currentRemote == s.currentRemote && currentPath == s.currentPath }
            if (isOpen) triggerFolderCacheSync(s.currentRemote, s.currentPath, entries, forceRetryReadOnly = true)
        }
    }

    fun syncCurrentFolderCacheNow() {
        val s = _state.value
        if (canCache(s.currentPath)) cacheOpenFolder()
    }

    /** Makes all copies in a folder of the current remote and everything below it again. */
    fun refreshFolderCache(path: String) {
        val scheduler = mediaCacheManager?.backgroundScheduler ?: return
        if (!canCache(path)) return
        val remote = _state.value.currentRemote
        scheduler.refreshFolder(remote, path)
        val name = path.trim('/').substringAfterLast('/').ifEmpty { remote }
        _state.update { it.copy(statusMessage = "Refreshing the cached copies in $name") }
    }

    /** Tells the user why not, when files in this folder are not cached. */
    private fun canCache(path: String): Boolean {
        val s = _state.value
        val problem = when {
            !s.mediaCacheConfig.enabled -> "Turn the media cache on first"
            s.isOnThisDevice -> "Files on this device are never cached"
            !s.cachesFolder(path) -> "This folder is not chosen for caching"
            else -> return true
        }
        _state.update { it.copy(statusMessage = problem) }
        return false
    }

    /** Keeps the media cache away from [paths] of the storage while [block] moves or deletes them. */
    private suspend fun changingFiles(paths: List<Pair<String, String>>, block: suspend () -> Unit) {
        val scheduler = mediaCacheManager?.backgroundScheduler
        if (scheduler == null) block() else scheduler.duringFileOperation(paths, block)
    }

    fun cancelCurrentFolderCacheSync() {
        mediaCacheManager?.backgroundScheduler?.stopAll()
        _state.update { s ->
            s.copy(
                folderCacheStatus = s.folderCacheStatus?.copy(isSyncing = false),
                backgroundCacheStatus = BackgroundCacheStatus(),
                statusMessage = "Stopped .img cache sync"
            )
        }
    }

    fun clearCurrentFolderCache() {
        val manager = mediaCacheManager ?: return
        val s = _state.value
        manager.backgroundScheduler.clearFolderState(s.currentRemote, s.currentPath)
        scope.launch {
            var removed = false
            changingFiles(listOf(s.currentRemote to s.currentPath)) {
                removed = manager.clearFolderCache(s.currentRemote, s.currentPath)
            }
            _state.update {
                it.copy(
                    folderCacheStatus = null,
                    currentFolderCacheManifest = MediaCacheManifest(),
                    statusMessage = if (removed) "Cleared .img cache for this folder" else "No .img cache found in this folder"
                )
            }
            reload(s.currentRemote, s.currentPath, skipAutoCacheSync = true)
        }
    }

    private fun triggerFolderCacheSync(
        remote: String,
        path: String,
        entries: List<FileEntry>,
        forceRetryReadOnly: Boolean = false
    ) {
        val manager = mediaCacheManager ?: return
        val cfg = _state.value.mediaCacheConfig
        if (!cfg.enabled || RcloneConfigHelper.isInsideMediaCachePath(path)) {
            _state.update {
                it.copy(
                    folderCacheStatus = null,
                    currentFolderCacheManifest = if (RcloneConfigHelper.isInsideMediaCachePath(path)) {
                        MediaCacheManifest()
                    } else {
                        it.currentFolderCacheManifest
                    }
                )
            }
            return
        }
        manager.backgroundScheduler.openFolder(
            remote = remote,
            path = path,
            entries = entries,
            forceRetryReadOnly = forceRetryReadOnly
        )
    }

    fun refreshRemotes() {
        scope.launch {
            runCatching { backend.listRemotes() }
                .onSuccess { list -> _state.update { it.copy(remotes = list) } }
                .onFailure { err -> _state.update { it.copy(errorMessage = err.message) } }
        }
    }

    fun openRemote(remote: String, path: String = "") {
        scope.launch {
            leaveSubfolders()
            if (_state.value.currentRemote != remote) tagging.leave()
            _state.update {
                it.copy(
                    activeTab = AppTab.EXPLORER,
                    currentRemote = remote,
                    currentPath = path,
                    // Or a tap would do something to files with the same names on the other remote.
                    entries = if (it.currentRemote == remote) it.entries else emptyList(),
                    tags = if (it.currentRemote == remote) it.tags else it.tags.left(),
                    folderCacheStatus = null,
                    currentFolderCacheManifest = MediaCacheManifest(),
                    selectedPaths = emptySet(),
                    searchQuery = "",
                    viewMode = ExplorerViewMode.LIST,
                    isGridFullScreen = false,
                    imageViewer = null
                )
            }
            loadDirectoryInternal(remote, path)
        }
    }

    fun navigateToPath(path: String) {
        val remote = _state.value.currentRemote
        scope.launch {
            leaveSubfolders()
            _state.update {
                it.copy(
                    currentPath = path,
                    folderCacheStatus = null,
                    currentFolderCacheManifest = MediaCacheManifest(),
                    selectedPaths = emptySet(),
                    viewMode = ExplorerViewMode.LIST,
                    isGridFullScreen = false,
                    imageViewer = null
                )
            }
            loadDirectoryInternal(remote, path)
        }
    }

    fun navigateUp(): Boolean {
        val cur = _state.value.currentPath
        if (cur.isEmpty()) return false
        navigateToPath(RcloneConfigHelper.parentPath(cur))
        return true
    }

    fun refreshCurrentDirectory() {
        val s = _state.value
        if (s.subfolders != null) subfolderSearch.start() else scope.launch { loadDirectoryInternal(s.currentRemote, s.currentPath) }
    }

    /** Loads a folder again after a change, if its files are shown. [others] are folders that changed too. */
    private suspend fun reload(
        remote: String,
        path: String,
        others: List<String> = emptyList(),
        skipAutoCacheSync: Boolean = false
    ) {
        val s = _state.value
        when {
            s.currentRemote != remote -> Unit
            s.subfolders != null -> subfolderSearch.refresh(others + path)
            else -> loadDirectoryInternal(remote, path, skipAutoCacheSync)
        }
    }

    /** Loads the open folder again. Does nothing when another one was opened in the meantime. */
    private suspend fun loadDirectoryInternal(
        remote: String,
        path: String,
        skipAutoCacheSync: Boolean = false
    ): Boolean {
        fun isOpen() = _state.value.run { currentRemote == remote && currentPath == path }
        if (!isOpen()) return false
        val load = ++folderLoads
        _state.update { it.copy(isLoadingFiles = true, errorMessage = null) }
        return runCatching { backend.list(remote, path) }
            .fold(
                onSuccess = { items ->
                    val fastManifest = mediaCacheManager?.loadExistingManifestFast(remote, path, items)
                        ?: MediaCacheManifest()
                    if (load != folderLoads || !isOpen()) return false
                    val isOther = _state.value.shownFolder != remote to path
                    if (isOther) tagging.leave()
                    _state.update {
                        it.copy(
                            entries = items,
                            shownFolder = remote to path,
                            tags = if (isOther) it.tags.left() else it.tags,
                            isLoadingFiles = false
                        ).withManifest(path, fastManifest)
                    }
                    tagging.load(path, items)
                    if (!skipAutoCacheSync) {
                        triggerFolderCacheSync(remote, path, items)
                    }
                    true
                },
                onFailure = { err ->
                    if (load != folderLoads || !isOpen()) return false
                    _state.update {
                        it.copy(
                            // Never the files of the folder before under the name of this one.
                            entries = if (it.shownFolder == remote to path) it.entries else emptyList(),
                            tags = if (it.shownFolder == remote to path) it.tags else it.tags.left(),
                            isLoadingFiles = false,
                            errorMessage = err.message ?: "Failed to list $remote:$path"
                        )
                    }
                    false
                }
            )
    }

    fun toggleSelection(entry: FileEntry) {
        _state.update { s ->
            val next = s.selectedPaths.toMutableSet()
            if (!next.add(entry.path)) next.remove(entry.path)
            s.copy(selectedPaths = next)
        }
    }

    fun clearSelection() {
        _state.update { it.copy(selectedPaths = emptySet()) }
    }

    fun selectAllVisible() {
        _state.update { s ->
            s.copy(selectedPaths = s.visibleEntries.map { it.path }.toSet())
        }
    }

    fun copySelectionToClipboard(mode: ClipboardMode, singleEntry: FileEntry? = null) {
        val s = _state.value
        val targets = if (singleEntry != null) {
            listOf(singleEntry)
        } else {
            s.selectedEntries
        }
        if (targets.isEmpty()) return
        _state.update {
            it.copy(
                clipboard = ClipboardState(
                    mode = mode,
                    items = targets.map { entry -> ClipboardEntry(s.currentRemote, entry) }
                ),
                selectedPaths = emptySet(),
                statusMessage = "${targets.size} item(s) ready to ${if (mode == ClipboardMode.COPY) "copy" else "move"}"
            )
        }
    }

    fun clearClipboard() {
        _state.update { it.copy(clipboard = null) }
    }

    fun pasteClipboardHere() {
        val s = _state.value
        val cb = s.clipboard ?: return
        val op = if (cb.mode == ClipboardMode.COPY) "copy" else "move"
        val dstRemote = s.currentRemote
        val dstDir = s.currentPath
        val isCut = cb.mode == ClipboardMode.CUT
        val sources = if (isCut) cb.items.filter { it.remote == dstRemote }.map { RcloneConfigHelper.parentPath(it.entry.path) } else emptyList()

        val paths = cb.items.flatMap { item ->
            val target = dstRemote to RcloneConfigHelper.joinPath(dstDir, item.entry.name)
            if (isCut) listOf(item.remote to item.entry.path, target) else listOf(target)
        }
        /** Jobs, with the item they copy, where to, and the tags of folders that they write over. */
        class PasteJob(val id: String, val item: ClipboardEntry, val dstPath: String, val replaced: List<Pair<Place, TagTable>>)
        val jobs = mutableListOf<PasteJob>()
        suspend fun startJobs() {
            var started = 0
            var firstError: String? = null
            // Files from several folders can have the same name.
            val names = HashSet<String>()
            val needsNames = cb.items.any { it.entry.isDir } || cb.items.distinctBy { it.entry.name.lowercase() }.size < cb.items.size
            val there = if (!needsNames) {
                emptySet()
            } else {
                attempt { backend.list(dstRemote, dstDir) }.getOrDefault(emptyList()).mapTo(HashSet()) { it.name.lowercase() }
            }
            for (item in cb.items) {
                var dstPath = RcloneConfigHelper.joinPath(dstDir, item.entry.name)
                if (item.remote == dstRemote && item.entry.path == dstPath) {
                    names += item.entry.name.lowercase()
                    continue
                }
                if (item.entry.name.lowercase() in names) {
                    val free = RcloneConfigHelper.freeName(item.entry.name) { it.lowercase() in names || it.lowercase() in there }
                    dstPath = RcloneConfigHelper.joinPath(dstDir, free)
                }
                names += dstPath.substringAfterLast('/').lowercase()
                val replaced = if (item.entry.isDir && item.entry.name.lowercase() in there) {
                    tagging.beforeOverwriting(Place(item.remote, item.entry.path), Place(dstRemote, dstPath))
                } else {
                    emptyList()
                }
                runCatching {
                    backend.startTransfer(
                        operation = op,
                        srcRemote = item.remote,
                        srcPath = item.entry.path,
                        dstRemote = dstRemote,
                        dstPath = dstPath,
                        isDir = item.entry.isDir
                    ).also { jobs += PasteJob(it.id, item, dstPath, replaced) }
                    started++
                }.onFailure { err ->
                    if (firstError == null) firstError = err.message
                }
            }
            _state.update {
                it.copy(
                    clipboard = if (isCut && firstError == null) null else it.clipboard,
                    statusMessage = if (started > 0) "Started $started background $op job(s)" else it.statusMessage,
                    errorMessage = firstError
                )
            }
            if (started > 0) {
                _events.tryEmit(UiEvent.TransfersStarted(started))
                refreshTransfersInternal()
                reload(dstRemote, dstDir, sources)
            }
        }
        scope.launch {
            var waited = false
            val tagged = mutableListOf<FileMove>()
            var tagProblem: String? = null
            tagging.saveAll()
            changingFiles(paths) {
                startJobs()
                // The jobs run in the engine. The media cache stays away until they are done.
                val scheduler = mediaCacheManager?.backgroundScheduler
                for (paste in jobs) {
                    val item = paste.item
                    var job = runCatching { backend.getTransfer(paste.id) }.getOrNull()
                    while (job?.isUnfinished == true) {
                        waited = true
                        delay(TRANSFER_POLL_MS)
                        job = runCatching { backend.getTransfer(paste.id) }.getOrNull()
                    }
                    tagging.restore(paste.replaced)
                    val isDone = job?.status == "completed"
                    if (isDone) {
                        val isDir = item.entry.isDir
                        tagged += FileMove(Place.tagged(item.remote, item.entry.path, isDir), Place.tagged(dstRemote, paste.dstPath, isDir))
                    }
                    if (isDone && isCut && item.entry.isDir) {
                        onFolderMoved(CacheLocation(item.remote, item.entry.path), CacheLocation(dstRemote, paste.dstPath))
                    }
                    // Files that were moved are not here any more.
                    val isStillHere = item.remote == MediaCacheConfig.LOCAL_REMOTE && !isCut
                    if (isStillHere && isDone) {
                        runCatching { scheduler?.addUploadedFromStorage(item.entry.path, dstRemote, paste.dstPath) }
                    }
                }
                tagProblem = tagging.carry(tagged, isCopy = !isCut)
                scheduler?.finishUploads(dstRemote)
            }
            if (waited) reload(dstRemote, dstDir, sources)
            tagProblem?.let(::postError)
        }
    }

    fun createFolder(folderName: String) {
        val trimmed = folderName.trim()
        if (trimmed.isEmpty() || trimmed.contains('/')) {
            _state.update { it.copy(errorMessage = "Invalid folder name") }
            return
        }
        val s = _state.value
        val fullPath = RcloneConfigHelper.joinPath(s.currentPath, trimmed)
        scope.launch {
            runCatching { backend.mkdir(s.currentRemote, fullPath) }
                .onSuccess {
                    _state.update { it.copy(statusMessage = "Created folder $trimmed") }
                    reload(s.currentRemote, s.currentPath)
                }
                .onFailure { err -> _state.update { it.copy(errorMessage = err.message) } }
        }
    }

    fun createNewTextFile(fileName: String) {
        val trimmed = fileName.trim()
        if (trimmed.isEmpty() || trimmed.contains('/')) {
            _state.update { it.copy(errorMessage = "Invalid file name") }
            return
        }
        val s = _state.value
        val fullPath = RcloneConfigHelper.joinPath(s.currentPath, trimmed)
        _state.update {
            it.copy(
                editorDoc = EditorDocument(
                    remote = s.currentRemote,
                    path = fullPath,
                    fileName = trimmed,
                    content = "",
                    originalContent = "",
                    isNew = true
                )
            )
        }
    }

    fun openTextEditor(entry: FileEntry) {
        val remote = _state.value.currentRemote
        scope.launch {
            _state.update { it.copy(isLoadingFiles = true, errorMessage = null) }
            runCatching { backend.readText(remote, entry.path) }
                .onSuccess { text ->
                    _state.update {
                        it.copy(
                            isLoadingFiles = false,
                            editorDoc = EditorDocument(
                                remote = remote,
                                path = entry.path,
                                fileName = entry.name,
                                content = text,
                                originalContent = text,
                                isNew = false
                            )
                        )
                    }
                }
                .onFailure { err ->
                    _state.update {
                        it.copy(
                            isLoadingFiles = false,
                            errorMessage = err.message ?: "Unable to open text file"
                        )
                    }
                }
        }
    }

    fun updateEditorContent(newContent: String) {
        _state.update { s ->
            s.copy(editorDoc = s.editorDoc?.copy(content = newContent))
        }
    }

    fun saveEditorDocument(closeAfterSave: Boolean = false) {
        val doc = _state.value.editorDoc ?: return
        scope.launch {
            _state.update { it.copy(isSavingEditor = true, errorMessage = null) }
            runCatching { backend.writeText(doc.remote, doc.path, doc.content) }
                .onSuccess {
                    _state.update {
                        it.copy(
                            isSavingEditor = false,
                            // What was typed while it was being saved is kept, and is not saved yet.
                            editorDoc = it.editorDoc?.copy(originalContent = doc.content, isNew = false)
                                ?.takeUnless { now -> closeAfterSave && !now.isDirty },
                            statusMessage = "Saved ${doc.fileName}"
                        )
                    }
                    reload(_state.value.currentRemote, _state.value.currentPath)
                }
                .onFailure { err ->
                    _state.update {
                        it.copy(isSavingEditor = false, errorMessage = err.message ?: "Save failed")
                    }
                }
        }
    }

    fun closeEditor() {
        _state.update { it.copy(editorDoc = null) }
    }

    fun renameEntry(entry: FileEntry, newName: String) {
        val trimmed = newName.trim()
        if (trimmed.isEmpty() || trimmed.contains('/')) {
            _state.update { it.copy(errorMessage = "Invalid name") }
            return
        }
        val s = _state.value
        val newPath = RcloneConfigHelper.joinPath(RcloneConfigHelper.parentPath(entry.path), trimmed)
        scope.launch {
            tagging.saveAll()
            changingFiles(listOf(s.currentRemote to entry.path, s.currentRemote to newPath)) {
                runCatching { backend.rename(s.currentRemote, entry.path, newPath, entry.isDir) }
                    .onSuccess {
                        _state.update { it.copy(statusMessage = "Renamed to $trimmed") }
                        val move = FileMove(Place.tagged(s.currentRemote, entry.path, entry.isDir), Place.tagged(s.currentRemote, newPath, entry.isDir))
                        if (entry.isDir) onFolderMoved(CacheLocation(s.currentRemote, entry.path), CacheLocation(s.currentRemote, newPath))
                        val tagProblem = tagging.carry(listOf(move), isCopy = false)
                        reload(s.currentRemote, s.currentPath, listOf(RcloneConfigHelper.parentPath(entry.path)))
                        tagProblem?.let(::postError)
                    }
                    .onFailure { err -> _state.update { it.copy(errorMessage = err.message) } }
            }
        }
    }

    fun deleteEntries(entries: List<FileEntry>) {
        if (entries.isEmpty()) return
        val s = _state.value
        scope.launch {
            var deleted = 0
            var firstError: String? = null
            val gone = mutableListOf<Place>()
            var tagProblem: String? = null
            tagging.saveAll()
            changingFiles(entries.map { s.currentRemote to it.path }) {
                for (entry in entries) {
                    runCatching { backend.delete(s.currentRemote, entry.path, entry.isDir) }
                        .onSuccess {
                            deleted++
                            gone += Place.tagged(s.currentRemote, entry.path, entry.isDir)
                        }
                        .onFailure { err -> if (firstError == null) firstError = err.message }
                }
                tagProblem = tagging.forget(gone)
            }
            _state.update {
                it.copy(
                    selectedPaths = emptySet(),
                    statusMessage = if (deleted > 0) "Deleted $deleted item(s)" else it.statusMessage,
                    errorMessage = firstError
                )
            }
            reload(s.currentRemote, s.currentPath, entries.map { RcloneConfigHelper.parentPath(it.path) })
            tagProblem?.let(::postError)
        }
    }

    fun postStatus(message: String) {
        _state.update { it.copy(statusMessage = message, errorMessage = null) }
    }

    fun postError(message: String) {
        _state.update { it.copy(errorMessage = message) }
    }

    /** With [onlyChanged], files that are the same on the remote are skipped. Nothing is ever deleted. */
    fun enqueueSafFolder(treeUriString: String, onlyChanged: Boolean = false) {
        val s = _state.value
        val queue = uploadQueueManager ?: return
        queue.enqueueSafFolder(treeUriString, s.currentRemote, s.currentPath, onlyChanged)
        val what = if (onlyChanged) "update" else "upload"
        _state.update { it.copy(statusMessage = "Preparing folder $what to ${s.currentRemote}…", errorMessage = null) }
        _events.tryEmit(UiEvent.TransfersStarted(1))
    }

    fun enqueueSafFiles(uriStrings: List<String>, onlyChanged: Boolean = false) {
        if (uriStrings.isEmpty()) return
        val s = _state.value
        val queue = uploadQueueManager ?: return
        queue.enqueueSafFiles(uriStrings, s.currentRemote, s.currentPath, onlyChanged)
        val what = if (onlyChanged) "update" else "upload"
        _state.update {
            it.copy(
                statusMessage = "Preparing $what of ${uriStrings.size} file(s) to ${s.currentRemote}…",
                errorMessage = null
            )
        }
        _events.tryEmit(UiEvent.TransfersStarted(1))
    }

    fun uploadLocalEntries(entries: List<FileEntry>) {
        if (entries.isEmpty()) return
        val s = _state.value
        val dstRemote = s.currentRemote
        val dstDir = s.currentPath
        val queue = uploadQueueManager
        if (queue != null) {
            queue.enqueueLocalEntries(entries, dstRemote, dstDir)
            _state.update {
                it.copy(
                    statusMessage = "Preparing upload of ${entries.size} item(s) to $dstRemote…",
                    errorMessage = null
                )
            }
            _events.tryEmit(UiEvent.TransfersStarted(1))
            return
        }
        scope.launch {
            var started = 0
            var firstError: String? = null
            for (entry in entries) {
                val dstPath = RcloneConfigHelper.joinPath(dstDir, entry.name)
                if (dstRemote == "local" && entry.path == dstPath) continue
                runCatching {
                    backend.startTransfer(
                        operation = if (dstRemote != "local") "upload" else "copy",
                        srcRemote = "local",
                        srcPath = entry.path,
                        dstRemote = dstRemote,
                        dstPath = dstPath,
                        isDir = entry.isDir
                    )
                    started++
                }.onFailure { err ->
                    if (firstError == null) firstError = err.message
                }
            }
            _state.update {
                it.copy(
                    statusMessage = if (started > 0) "Uploading $started item(s) to $dstRemote" else it.statusMessage,
                    errorMessage = firstError
                )
            }
            if (started > 0) {
                _events.tryEmit(UiEvent.TransfersStarted(started))
                refreshTransfersInternal()
                loadDirectoryInternal(dstRemote, dstDir)
            }
        }
    }

    fun setThemeMode(mode: AppThemeMode) {
        _state.update { it.copy(themeMode = mode) }
        onThemeModeChanged(mode)
    }

    fun openProgressDetail(target: ProgressDetailTarget) {
        _state.update { it.copy(progressDetailTarget = target) }
    }

    fun closeProgressDetail() {
        _state.update { it.copy(progressDetailTarget = null) }
    }

    fun downloadRemoteEntries(
        entries: List<FileEntry>,
        destLocalDirPath: String = "",
        destTreeUri: String = ""
    ) {
        if (entries.isEmpty()) return
        val s = _state.value
        val queue = uploadQueueManager
        if (queue != null && (destLocalDirPath.isNotBlank() || destTreeUri.isNotBlank())) {
            queue.enqueueRemoteDownload(
                srcRemote = s.currentRemote,
                srcDir = s.currentPath,
                entries = entries,
                destLocalDirPath = destLocalDirPath,
                destTreeUri = destTreeUri
            )
            _state.update {
                it.copy(
                    selectedPaths = emptySet(),
                    statusMessage = "Preparing download of ${entries.size} item(s) from ${s.currentRemote}…",
                    errorMessage = null
                )
            }
            _events.tryEmit(UiEvent.TransfersStarted(1))
            return
        }
        // Fallback: copy to default local root via transfer jobs
        scope.launch {
            var started = 0
            var firstError: String? = null
            for (entry in entries) {
                runCatching {
                    backend.startTransfer(
                        operation = "download",
                        srcRemote = s.currentRemote,
                        srcPath = entry.path,
                        dstRemote = "local",
                        dstPath = entry.name,
                        isDir = entry.isDir
                    )
                    started++
                }.onFailure { err -> if (firstError == null) firstError = err.message }
            }
            _state.update {
                it.copy(
                    selectedPaths = emptySet(),
                    statusMessage = if (started > 0) "Downloading $started item(s)…" else it.statusMessage,
                    errorMessage = firstError
                )
            }
            if (started > 0) {
                _events.tryEmit(UiEvent.TransfersStarted(started))
                refreshTransfersInternal()
            }
        }
    }

    fun setUseBuiltinImageViewer(enabled: Boolean) {
        _state.update { it.copy(useBuiltinImageViewer = enabled) }
        onUseBuiltinImageViewerChanged(enabled)
    }

    fun setUseBuiltinVideoPlayer(enabled: Boolean) {
        _state.update { it.copy(useBuiltinVideoPlayer = enabled) }
        onUseBuiltinVideoPlayerChanged(enabled)
    }

    fun setTransferLimits(limits: TransferLimits) {
        val normalized = limits.normalized()
        _state.update { it.copy(transferLimits = normalized) }
        onTransferLimitsChanged(normalized)
        uploadQueueManager?.setTransferLimits(normalized)
        scope.launch {
            // One after the other, and always the latest, or an older number could arrive last.
            limitsLock.withLock { runCatching { backend.setTransferLimits(_state.value.transferLimits) } }.onFailure { postError(it.message ?: "Unable to set the limits") }
        }
    }

    /** Plays a video in the app. The small copy is used where the settings prefer it. */
    fun openVideoPlayer(entry: FileEntry, forceOriginal: Boolean = false) {
        val snap = _state.value
        val copy = snap.playableCopy(entry)
        val preferCopy = !forceOriginal && snap.mediaCacheConfig.prefersCopy(video = true)
        loadVideo(VideoPlayerState(snap.currentRemote, entry, copy, showCopy = preferCopy && copy != null))
    }

    /** Goes on with the [small] copy or the original, and opens the next videos in the same way. */
    fun switchVideoCopy(small: Boolean, positionMs: Long) {
        val video = _state.value.videoPlayer ?: return
        if (video.showCopy == small || small && video.copy == null) return
        loadVideo(video.copy(showCopy = small, startMs = positionMs))
        remember { it.copy(preferCachedVideos = small) }
    }

    /** Keeps what was chosen in the viewer or the player. The media cache itself works on as before. */
    private fun remember(choice: (MediaCacheConfig) -> MediaCacheConfig) {
        _state.update { it.copy(mediaCacheConfig = choice(it.mediaCacheConfig).normalized()) }
        onMediaCacheConfigChanged(_state.value.mediaCacheConfig)
    }

    /** Where to go on should Android build the screen anew. */
    fun rememberVideoPosition(positionMs: Long) = updateVideo { it.copy(startMs = positionMs) }

    fun retryVideo() {
        _state.value.videoPlayer?.let(::loadVideo)
    }

    /** Closes the player, which also ends the stream and drops everything it had loaded. */
    fun closeVideoPlayer() {
        if (_state.value.videoPlayer == null) return
        videoJob?.cancel()
        _state.update { it.copy(videoPlayer = null) }
        stopActiveStream(silent = true)
    }

    private fun loadVideo(video: VideoPlayerState) {
        videoJob?.cancel()
        stopActiveStream(silent = true)
        _state.update { it.copy(videoPlayer = video.copy(stream = null, loaded = emptyList(), error = null)) }
        videoJob = scope.launch {
            // Not cancelled half way, or a stream could stay open that nobody knows of.
            val result = withContext(NonCancellable) {
                runCatching { backend.registerStream(video.remote, video.source.path) }
            }
            val stream = result.getOrElse { err ->
                ensureActive()
                updateVideo { it.copy(error = err.message ?: "The file can't be read.") }
                return@launch
            }
            if (!isActive) {
                withContext(NonCancellable) { runCatching { backend.revokeStream(stream.token) } }
                return@launch
            }
            _state.update { it.copy(activeStream = stream, videoPlayer = it.videoPlayer?.copy(stream = stream)) }
            while (true) {
                val status = runCatching { backend.streamStatus(stream.token) }.getOrNull()
                ensureActive()
                if (status != null && status.size > 0) {
                    val parts = status.loaded.filter { it.size == 2 }
                        .map { (from, to) -> from.toFloat() / status.size..to.toFloat() / status.size }
                    updateVideo { if (it.loaded == parts) it else it.copy(loaded = parts) }
                }
                delay(VIDEO_POLL_MS)
            }
        }
    }

    private fun updateVideo(change: (VideoPlayerState) -> VideoPlayerState) =
        _state.update { s -> s.videoPlayer?.let { s.copy(videoPlayer = change(it)) } ?: s }

    fun openImageViewer(entry: FileEntry, forceOriginal: Boolean = false) {
        val snap = _state.value
        val images = snap.visibleEntries.filter { !it.isDir && RcloneConfigHelper.isImageEntry(it) }
            .ifEmpty { listOf(entry) }
        val idx = images.indexOfFirst { it.path == entry.path }.let { if (it >= 0) it else 0 }
        _state.update {
            it.copy(
                imageViewer = ImageViewerState(
                    remote = snap.currentRemote,
                    entries = images,
                    currentIndex = idx,
                    preferCached = !forceOriginal && snap.mediaCacheConfig.prefersCopy(video = false)
                )
            )
        }
    }

    fun setImageViewerIndex(index: Int) {
        _state.update { s ->
            val v = s.imageViewer ?: return@update s
            val clamped = index.coerceIn(0, (v.entries.size - 1).coerceAtLeast(0))
            if (clamped == v.currentIndex) s else s.copy(imageViewer = v.copy(currentIndex = clamped))
        }
    }

    /** Shows the [small] copies or the originals, of this picture and the next ones, also the next time. */
    fun switchViewerCopies(small: Boolean) {
        val viewer = _state.value.imageViewer ?: return
        if (viewer.preferCached == small) return
        _state.update { s -> s.copy(imageViewer = s.imageViewer?.copy(preferCached = small)) }
        remember { it.copy(preferCachedWhenOpening = small) }
    }

    fun closeImageViewer() {
        _state.update { it.copy(imageViewer = null) }
    }

    suspend fun cacheImageEntryOnDemand(
        remote: String,
        folderPath: String,
        entry: FileEntry,
        sourceLocalFile: File? = null
    ) {
        val manager = mediaCacheManager ?: return
        val cfg = _state.value.mediaCacheConfig
        if (!cfg.enabled || jobs.hold.value != null) return
        manager.cacheSingleImageIfNeeded(
            remote = remote,
            folderPath = folderPath,
            entry = entry,
            config = cfg,
            sourceLocalFile = sourceLocalFile
        ) { updatedManifest ->
            _state.update { cur ->
                if (cur.currentRemote == remote && cur.listsFolder(folderPath)) {
                    cur.withManifest(folderPath, updatedManifest)
                } else {
                    cur
                }
            }
        }
    }

    fun openFile(
        entry: FileEntry,
        forcedStrategy: OpenStrategy? = null,
        alwaysChoose: Boolean = false,
        forceOriginal: Boolean = false
    ) {
        if (entry.isDir) {
            navigateToPath(entry.path)
            return
        }
        val stateSnap = _state.value
        if (RcloneConfigHelper.isImageEntry(entry) &&
            stateSnap.useBuiltinImageViewer &&
            forcedStrategy == null &&
            !alwaysChoose &&
            !forceOriginal
        ) {
            openImageViewer(entry)
            return
        }

        if (RcloneConfigHelper.isVideoEntry(entry) &&
            stateSnap.useBuiltinVideoPlayer &&
            forcedStrategy == null &&
            !alwaysChoose
        ) {
            openVideoPlayer(entry, forceOriginal)
            return
        }

        val remote = stateSnap.currentRemote
        val preferCopy = !forceOriginal && stateSnap.mediaCacheConfig.enabled &&
            stateSnap.mediaCacheConfig.prefersCopy(RcloneConfigHelper.isVideoEntry(entry))
        val targetEntry = (if (preferCopy) stateSnap.cachedCopy(entry) else null) ?: entry

        val strategy = forcedStrategy ?: RcloneConfigHelper.chooseOpenStrategy(targetEntry)
        when (strategy) {
            OpenStrategy.IN_APP_TEXT_EDITOR -> openTextEditor(targetEntry)
            OpenStrategy.HTTP_STREAM -> {
                stopActiveStream(silent = true)
                scope.launch {
                    runCatching { backend.registerStream(remote, targetEntry.path) }
                        .onSuccess { reg ->
                            streamedFile = openCacheDir?.resolve(RcloneConfigHelper.cacheKeyFileName(remote, targetEntry))
                            _state.update { it.copy(activeStream = reg, statusMessage = "Streaming ${reg.fileName}") }
                            _events.tryEmit(UiEvent.OpenStreamUrl(reg, alwaysChoose))
                        }
                        .onFailure { err -> _state.update { it.copy(errorMessage = err.message) } }
                }
            }
            OpenStrategy.PROXY_CONTENT_URI -> {
                _events.tryEmit(UiEvent.OpenProxyContent(remote, targetEntry, alwaysChoose))
            }
            OpenStrategy.DOWNLOAD_CACHE -> {
                _events.tryEmit(UiEvent.DownloadAndOpen(remote, targetEntry, alwaysChoose))
            }
        }
    }

    /** Ends the stream, removes its notification and deletes a download of the file. */
    fun stopActiveStream(silent: Boolean = false) {
        val active = _state.value.activeStream ?: return
        val download = streamedFile
        streamedFile = null
        _state.update {
            it.copy(
                activeStream = null,
                statusMessage = if (silent) it.statusMessage else "Stream stopped"
            )
        }
        scope.launch(NonCancellable) {
            runCatching { backend.revokeStream(active.token) }
            withContext(Dispatchers.IO) { download?.delete() }
        }
        onStreamStopped()
    }

    /** The stream was stopped somewhere else, or its player was closed. */
    fun onStreamEnded(token: String) {
        if (_state.value.activeStream?.token == token) stopActiveStream(silent = true)
    }

    // --- Remote Management ---

    fun saveRemote(
        name: String,
        type: String,
        params: Map<String, String>,
        obscureKeys: List<String>
    ) {
        if (!RcloneConfigHelper.isValidRemoteName(name)) {
            _state.update { it.copy(errorMessage = "Invalid remote name. Use letters, digits, '.', '_', '-'") }
            return
        }
        val endpointUrl = params["endpoint"] ?: params["url"]
        if (!endpointUrl.isNullOrBlank()) {
            val err = RcloneConfigHelper.validateEndpointUrl(endpointUrl)
            if (err != null) {
                _state.update { it.copy(errorMessage = err) }
                return
            }
        }
        scope.launch {
            runCatching {
                val validation = runCatching { backend.validateRemote(type.trim(), params) }.getOrNull()
                if (validation != null && !validation.valid && validation.fieldErrors.isNotEmpty()) {
                    val msg = validation.fieldErrors.entries.joinToString("; ") { (k, v) -> "$k: $v" }
                    throw IllegalArgumentException("Invalid config — $msg")
                }
                val mergedObscure = (obscureKeys + (validation?.obscureKeys ?: emptyList())).distinct()
                backend.saveRemote(name.trim(), type.trim(), params, mergedObscure)
                backend.listRemotes()
            }.onSuccess { remotes ->
                _state.update {
                    it.copy(remotes = remotes, statusMessage = "Saved remote $name")
                }
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = err.message) }
            }
        }
    }

    fun setupCryptRemote(request: CryptSetupRequest) {
        if (!RcloneConfigHelper.isValidRemoteName(request.name)) {
            _state.update { it.copy(errorMessage = "Invalid crypt remote name") }
            return
        }
        scope.launch {
            runCatching {
                backend.setupCrypt(request)
                backend.listRemotes()
            }.onSuccess { remotes ->
                _state.update {
                    it.copy(remotes = remotes, statusMessage = "Created encrypted remote ${request.name}")
                }
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = err.message) }
            }
        }
    }

    fun deleteRemote(name: String) {
        scope.launch {
            runCatching {
                backend.deleteRemote(name)
                backend.listRemotes()
            }.onSuccess { remotes ->
                val next = remotes.firstOrNull()?.name
                val wasOpen = _state.value.currentRemote == name
                if (wasOpen) leaveSubfolders()
                _state.update {
                    it.copy(
                        remotes = remotes,
                        currentRemote = if (wasOpen) next ?: "local" else it.currentRemote,
                        currentPath = if (wasOpen) "" else it.currentPath,
                        entries = if (wasOpen) emptyList() else it.entries,
                        tags = if (wasOpen) it.tags.left() else it.tags,
                        selectedPaths = if (wasOpen) emptySet() else it.selectedPaths,
                        statusMessage = "Removed remote $name"
                    )
                }
                if (wasOpen && next != null) loadDirectoryInternal(next, "")
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = err.message) }
            }
        }
    }

    fun testRemote(name: String) {
        scope.launch {
            runCatching { backend.testRemote(name) }
                .onSuccess { _state.update { it.copy(statusMessage = "Connection to $name succeeded") } }
                .onFailure { err -> _state.update { it.copy(errorMessage = "Connection to $name failed: ${err.message}") } }
        }
    }

    fun importRcloneConf(content: String, merge: Boolean) {
        scope.launch {
            runCatching {
                val count = backend.importConf(content, merge)
                val remotes = backend.listRemotes()
                count to remotes
            }.onSuccess { (count, remotes) ->
                _state.update {
                    it.copy(
                        remotes = remotes,
                        statusMessage = "Imported $count remote(s) into PQ-encrypted vault"
                    )
                }
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = err.message) }
            }
        }
    }

    fun importPqVault(passphrase: String, vaultB64: String, merge: Boolean) {
        scope.launch {
            runCatching {
                val count = backend.importPqVault(passphrase, vaultB64, merge)
                val remotes = backend.listRemotes()
                count to remotes
            }.onSuccess { (count, remotes) ->
                _state.update {
                    it.copy(
                        remotes = remotes,
                        statusMessage = "Decrypted & imported $count remote(s) from PQ vault"
                    )
                }
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = err.message) }
            }
        }
    }

    fun startOAuthFlow(
        provider: String,
        authEndpoint: String,
        clientId: String,
        scopeStr: String,
        extraParams: Map<String, String> = emptyMap(),
        onCodeReceived: (String) -> Unit
    ) {
        scope.launch {
            runCatching {
                val started = backend.oauthStart(
                    port = 53682,
                    authEndpoint = authEndpoint,
                    clientId = clientId,
                    scope = scopeStr,
                    extraParams = extraParams
                )
                _events.tryEmit(UiEvent.LaunchOAuthBrowser(started.authUrl, provider))
                backend.oauthWait(180)
            }.onSuccess { res ->
                if (res.error.isNotBlank()) {
                    _state.update { it.copy(errorMessage = "OAuth error: ${res.error} ${res.errorDescription}") }
                } else if (res.code.isNotBlank()) {
                    _state.update { it.copy(statusMessage = "OAuth2 authorization code captured for $provider") }
                    onCodeReceived(res.code)
                }
            }.onFailure { err ->
                _state.update { it.copy(errorMessage = "OAuth failed: ${err.message}") }
            }
        }
    }

    // --- Transfers ---

    /** Stops all work in the background, or lets it go on. */
    fun suspendJobs(on: Boolean) = jobs.change { it.copy(suspended = on) }

    fun setWaitForWifi(on: Boolean) = jobs.change { it.copy(waitForWifi = on) }

    fun refreshTransfers() {
        scope.launch { refreshTransfersInternal() }
    }

    private suspend fun refreshTransfersInternal() {
        runCatching { backend.listTransfers() }
            .onSuccess { jobs -> _state.update { it.copy(transfers = jobs) } }
    }

    fun cancelTransfer(id: String) {
        scope.launch {
            runCatching { backend.cancelTransfer(id) }
            refreshTransfersInternal()
        }
    }

    fun pauseUploadBatch(batchId: String) {
        uploadQueueManager?.pauseBatch(batchId)
    }

    fun resumeUploadBatch(batchId: String) {
        uploadQueueManager?.resumeBatch(batchId)
    }

    fun cancelUploadBatch(batchId: String) {
        uploadQueueManager?.cancelBatch(batchId)
    }

    fun removeUploadBatch(batchId: String) {
        uploadQueueManager?.removeBatch(batchId)
    }

    fun clearFinishedTransfers() {
        uploadQueueManager?.clearFinishedBatches()
        scope.launch {
            runCatching { backend.clearFinishedTransfers() }
            refreshTransfersInternal()
        }
    }

    fun dispose() {
        mediaCacheManager?.backgroundScheduler?.let { scheduler ->
            scheduler.setPaused(CachePause.PLAYBACK, false)
            scheduler.setPaused(CachePause.TRANSFER, false)
        }
        scope.cancel()
    }

    private companion object {
        const val TRANSFER_POLL_MS = 1000L
        const val VIDEO_POLL_MS = 500L
    }
}
