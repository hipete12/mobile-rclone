package com.mobilerclone.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.CreateNewFolder
import androidx.compose.material.icons.outlined.DriveFolderUpload
import androidx.compose.material.icons.outlined.EditNote
import androidx.compose.material.icons.outlined.FileUpload
import androidx.compose.material.icons.outlined.FullscreenExit
import androidx.compose.material.icons.outlined.Shuffle
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.AppMenu
import com.mobilerclone.ui.components.AppMenuItem
import com.mobilerclone.ui.components.Banner
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.explorer.ActivityBanners
import com.mobilerclone.ui.explorer.ClipboardBar
import com.mobilerclone.ui.explorer.DeleteDialog
import com.mobilerclone.ui.explorer.DeviceUploadDialog
import com.mobilerclone.ui.explorer.EmptyFolder
import com.mobilerclone.ui.explorer.ExplorerTopBar
import com.mobilerclone.ui.explorer.FileActions
import com.mobilerclone.ui.explorer.FileGrid
import com.mobilerclone.ui.explorer.FileList
import com.mobilerclone.ui.explorer.FolderError
import com.mobilerclone.ui.explorer.FolderScroll
import com.mobilerclone.ui.explorer.GridLayoutDialog
import com.mobilerclone.ui.explorer.LoadingBar
import com.mobilerclone.ui.explorer.LoadingFolder
import com.mobilerclone.ui.explorer.NameDialog
import com.mobilerclone.ui.explorer.NoMatches
import com.mobilerclone.ui.explorer.NoPictures
import com.mobilerclone.ui.explorer.NoTaggedFiles
import com.mobilerclone.ui.explorer.PermissionBanner
import com.mobilerclone.ui.explorer.PermissionNeeded
import com.mobilerclone.ui.explorer.SelectionTopBar
import com.mobilerclone.ui.explorer.SubfolderBanner
import com.mobilerclone.ui.explorer.TagDialog
import com.mobilerclone.ui.explorer.TagFilterBanner
import com.mobilerclone.ui.explorer.TagFilterDialog
import com.mobilerclone.ui.explorer.rememberLoadError
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors

/** Browses one folder of a storage as a list or a grid, with everything that can be done to its entries. */
@Composable
fun ExplorerScreen(
    state: MainUiState,
    controller: MainController,
    thumbnailCache: ImageThumbnailCache,
    scroll: FolderScroll,
    needsStoragePermission: Boolean,
    onRequestStoragePermission: () -> Unit,
    onPickUploadFiles: () -> Unit,
    onPickUploadFolder: () -> Unit,
    onPickUpdateFiles: () -> Unit,
    onPickUpdateFolder: () -> Unit,
    onPickDownloadFolder: (List<FileEntry>) -> Unit = {}
) {
    var showNewFolder by remember { mutableStateOf(false) }
    var showNewFile by remember { mutableStateOf(false) }
    var showDeviceUpload by remember { mutableStateOf(false) }
    var showGridLayout by remember { mutableStateOf(false) }
    var showMediaCache by remember { mutableStateOf(false) }
    var renameTarget by remember { mutableStateOf<FileEntry?>(null) }
    var deleteTargets by remember { mutableStateOf<List<FileEntry>?>(null) }
    var showSearch by remember { mutableStateOf(state.searchQuery.isNotEmpty()) }

    var tagTargets by remember { mutableStateOf<List<FileEntry>?>(null) }
    var showTagFilter by remember { mutableStateOf(false) }

    val selecting = state.selectedPaths.isNotEmpty()
    val isGrid = state.viewMode == ExplorerViewMode.GRID
    val fullScreen = isGrid && state.isGridFullScreen
    val wide = LocalConfiguration.current.screenWidthDp >= Dimens.wideLayout.value
    val permissionMissing = needsStoragePermission && state.currentRemote == "local"
    val loadError = rememberLoadError(state)
    val clipboard = state.clipboard.takeUnless { fullScreen }
    val snackbarSpace = LocalSnackbarSpace.current

    val visible = remember(
        state.entries,
        state.searchQuery,
        state.sortOrder,
        state.mixed,
        state.viewMode,
        state.tags,
        state.subfolders != null,
        state.mediaCacheConfig.showHiddenCacheFolders
    ) {
        state.visibleEntries
    }
    // Never what is hidden by a filter.
    val selected = remember(visible, state.selectedPaths) { visible.filter { it.path in state.selectedPaths } }

    Scaffold(
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        containerColor = MaterialTheme.colorScheme.background,
        topBar = {
            if (selecting) {
                SelectionTopBar(
                    state, controller, wide,
                    showPath = !fullScreen,
                    showSearch = showSearch,
                    selected = selected,
                    onDownload = { if (selected.isNotEmpty()) onPickDownloadFolder(selected) },
                    onTags = { tagTargets = selected.filterNot { it.isDir } },
                    onDelete = { if (selected.isNotEmpty()) deleteTargets = selected }
                )
            } else if (!fullScreen) {
                ExplorerTopBar(
                    state, controller, wide, showSearch,
                    onToggleSearch = {
                        showSearch = !showSearch
                        if (!showSearch) controller.setSearchQuery("")
                    },
                    onOpenTagFilter = { showTagFilter = true },
                    onOpenGridLayout = { showGridLayout = true },
                    onOpenMediaCache = { showMediaCache = true }
                )
            }
        },
        bottomBar = {
            if (clipboard != null) ClipboardBar(clipboard, controller, Modifier.padding(bottom = snackbarSpace))
        },
        floatingActionButton = {
            if (!fullScreen) {
                AddButton(
                    onUploadFiles = onPickUploadFiles,
                    onUploadFolder = onPickUploadFolder,
                    onUpdateFiles = onPickUpdateFiles,
                    onUpdateFolder = onPickUpdateFolder,
                    onUploadFromDevice = { showDeviceUpload = true },
                    onNewFolder = { showNewFolder = true },
                    onNewFile = { showNewFile = true },
                    modifier = if (clipboard == null) Modifier.padding(bottom = snackbarSpace) else Modifier
                )
            }
        }
    ) { innerPadding ->
        val actions = FileActions(
            onRename = { renameTarget = it },
            onDelete = { deleteTargets = listOf(it) },
            onDownload = { onPickDownloadFolder(listOf(it)) },
            onTags = { tagTargets = listOf(it) }
        )
        val mix = {
            controller.setSortOrder(SortOrder.RANDOM)
            scroll.grid.requestScrollToItem(0)
        }
        val banners = @Composable { padding: PaddingValues ->
            if (permissionMissing && visible.isNotEmpty()) PermissionBanner(onRequestStoragePermission, padding)
            state.tags.errors.values.firstOrNull()?.let {
                Banner("Tags can't be used here", Tone.WARN, Modifier.padding(padding), message = it)
            }
            // With a filter it stays above the list.
            if (state.tags.filter == null) {
                SubfolderBanner(state, visible.size, controller, mix, { showTagFilter = true }, Modifier.padding(padding))
            }
            ActivityBanners(state, controller, onOpenMediaCache = { showMediaCache = true }, padding)
        }
        val bannerPadding = PaddingValues(start = Dimens.gutter, end = Dimens.gutter, top = 8.dp, bottom = 4.dp)
        Column(Modifier.fillMaxSize().padding(innerPadding)) {
            // The search below a folder has errors of its own.
            val subfolders = state.subfolders
            val listError = if (subfolders == null) loadError else subfolders.failed[state.currentPath]?.takeIf { state.entries.isEmpty() }
            val showsEntries = visible.isNotEmpty() && listError == null
            // Does not scroll away, and is there on the full screen too.
            if (state.tags.filter != null) {
                val above = Modifier.padding(start = Dimens.gutter, end = Dimens.gutter, top = 8.dp, bottom = 4.dp)
                if (subfolders != null) SubfolderBanner(state, visible.size, controller, mix, { showTagFilter = true }, above)
                else TagFilterBanner(state, visible.count { !it.isDir }, controller, onChange = { showTagFilter = true }, above)
            }
            if (!fullScreen && !showsEntries) banners(bannerPadding)
            Box(Modifier.weight(1f)) {
                when {
                    !showsEntries -> Box(Modifier.padding(bottom = if (clipboard == null) snackbarSpace else 0.dp)) {
                        when {
                            state.isLoadingFiles -> LoadingFolder()
                            permissionMissing -> PermissionNeeded(onRequestStoragePermission)
                            listError != null -> FolderError(listError) { controller.refreshCurrentDirectory() }
                            subfolders?.isRunning == true -> LoadingFolder(
                                if (state.tags.filter == null) "Looking for pictures and videos…" else "Looking for files with these tags…"
                            )
                            state.tags.filter != null -> NoTaggedFiles(subfolders != null) { controller.filterByTags(null, inSubfolders = false) }
                            state.searchQuery.isNotBlank() -> NoMatches(state.searchQuery) { controller.setSearchQuery("") }
                            subfolders != null -> NoPictures { controller.showSubfolders(false) }
                            else -> EmptyFolder(onPickUploadFiles)
                        }
                    }
                    isGrid -> {
                        val controls = remember { ScrollHidden() }
                        Box(if (fullScreen) Modifier.nestedScroll(controls) else Modifier) {
                            FileGrid(
                                state, visible, scroll, fullScreen, thumbnailCache, controller, actions,
                                bottomPadding = if (fullScreen) FULL_SCREEN_CONTROLS_SPACE else FAB_SPACE,
                                header = { banners(PaddingValues(top = 8.dp, bottom = 4.dp)) }
                            )
                        }
                        if (fullScreen && !selecting) {
                            FullScreenControls(
                                visible = controls.visible || !scroll.grid.canScrollForward,
                                canGoUp = state.currentPath.isNotEmpty(),
                                onUp = { controller.navigateUp() },
                                onMix = if (state.subfolders != null) mix else null,
                                onGridLayout = { showGridLayout = true },
                                onExit = { controller.setGridFullScreen(false) },
                                modifier = Modifier.align(Alignment.BottomCenter)
                            )
                        }
                    }
                    else -> FileList(state, visible, scroll, thumbnailCache, controller, actions, bottomPadding = FAB_SPACE) {
                        banners(bannerPadding)
                    }
                }
                if (state.isLoadingFiles && visible.isNotEmpty()) LoadingBar()
            }
        }
    }

    if (showMediaCache) {
        MediaCacheSettingsDialog(
            initialConfig = state.mediaCacheConfig,
            currentFolderStatus = state.folderCacheStatus,
            backgroundStatus = state.backgroundCacheStatus,
            currentRemote = state.currentRemote,
            currentPath = state.currentPath,
            isOnThisDevice = state.isOnThisDevice,
            onlineRemotes = state.onlineRemotes,
            onDismiss = { showMediaCache = false },
            onSave = { config ->
                showMediaCache = false
                controller.updateMediaCacheConfig(config)
            },
            onSyncNow = {
                showMediaCache = false
                controller.syncCurrentFolderCacheNow()
            },
            onRefreshAll = {
                showMediaCache = false
                controller.refreshFolderCache(state.currentPath)
            },
            onClearCurrentFolder = { controller.clearCurrentFolderCache() }
        )
    }

    tagTargets?.let { TagDialog(it, state.tags, controller, onDismiss = { tagTargets = null }) }

    if (showTagFilter) {
        val hasSubfolders = state.subfolders != null || state.entries.any { it.isDir && !RcloneConfigHelper.isHiddenAppEntry(it) }
        TagFilterDialog(
            state.tags,
            inSubfolders = if (hasSubfolders) state.subfolders != null else null,
            onDismiss = { showTagFilter = false },
            onApply = { filter, inSubfolders ->
                showTagFilter = false
                controller.filterByTags(filter, inSubfolders)
            }
        )
    }

    if (showGridLayout) {
        GridLayoutDialog(
            initialConfig = state.gridConfig,
            initialFullScreen = state.isGridFullScreen,
            onDismiss = { showGridLayout = false },
            onConfirm = { config, fullScreenWanted ->
                showGridLayout = false
                controller.updateGridConfig(config)
                controller.setGridFullScreen(fullScreenWanted)
            }
        )
    }

    if (showDeviceUpload) {
        DeviceUploadDialog(
            controller = controller,
            destination = "${state.currentRemote}:/${state.currentPath}",
            needsStoragePermission = needsStoragePermission,
            onRequestStoragePermission = onRequestStoragePermission,
            onDismiss = { showDeviceUpload = false },
            onUpload = { entries ->
                showDeviceUpload = false
                controller.uploadLocalEntries(entries)
            }
        )
    }

    if (showNewFolder) {
        NameDialog(
            title = "New folder",
            label = "Folder name",
            initialValue = "",
            confirmLabel = "Create",
            onDismiss = { showNewFolder = false },
            onConfirm = {
                showNewFolder = false
                controller.createFolder(it)
            }
        )
    }

    if (showNewFile) {
        NameDialog(
            title = "New note or text file",
            label = "File name",
            initialValue = "note.md",
            confirmLabel = "Create and edit",
            help = "For example notes.md. It opens in the editor.",
            onDismiss = { showNewFile = false },
            onConfirm = {
                showNewFile = false
                controller.createNewTextFile(it)
            }
        )
    }

    renameTarget?.let { target ->
        NameDialog(
            title = if (target.isDir) "Rename folder" else "Rename file",
            label = "New name",
            initialValue = target.name,
            confirmLabel = "Rename",
            onDismiss = { renameTarget = null },
            onConfirm = { newName ->
                renameTarget = null
                controller.renameEntry(target, newName)
            }
        )
    }

    deleteTargets?.let { targets ->
        DeleteDialog(
            targets = targets,
            remote = state.currentRemote,
            onDismiss = { deleteTargets = null },
            onConfirm = {
                deleteTargets = null
                controller.deleteEntries(targets)
            }
        )
    }
}

/** Free space below the last entry: the floating button with its margins. */
private val FAB_SPACE = 88.dp
private val FULL_SCREEN_CONTROLS_SPACE = 80.dp

@Composable
private fun AddButton(
    onUploadFiles: () -> Unit,
    onUploadFolder: () -> Unit,
    onUpdateFiles: () -> Unit,
    onUpdateFolder: () -> Unit,
    onUploadFromDevice: () -> Unit,
    onNewFolder: () -> Unit,
    onNewFile: () -> Unit,
    modifier: Modifier
) {
    var open by remember { mutableStateOf(false) }
    Box(modifier) {
        FloatingActionButton(
            onClick = { open = true },
            shape = MaterialTheme.shapes.large,
            containerColor = appColors.accentFill,
            contentColor = appColors.onAccentFill
        ) {
            Icon(Icons.Outlined.Add, contentDescription = "Create or upload")
        }
        AppMenu(expanded = open, onDismissRequest = { open = false }) {
            AppMenuItem("Upload files…", { open = false; onUploadFiles() }, icon = Icons.Outlined.FileUpload)
            AppMenuItem("Upload folder…", { open = false; onUploadFolder() }, icon = Icons.Outlined.DriveFolderUpload)
            AppMenuItem(
                "Update files…", { open = false; onUpdateFiles() },
                icon = Icons.Outlined.Sync, supporting = "Only new and changed files"
            )
            AppMenuItem(
                "Update folder…", { open = false; onUpdateFolder() },
                icon = Icons.Outlined.Sync, supporting = "Only new and changed files"
            )
            AppMenuItem("Upload from this device…", { open = false; onUploadFromDevice() }, icon = AppIcons.Device)
            HorizontalDivider(Modifier.padding(vertical = 4.dp))
            AppMenuItem("New folder", { open = false; onNewFolder() }, icon = Icons.Outlined.CreateNewFolder)
            AppMenuItem("New note or text file", { open = false; onNewFile() }, icon = Icons.Outlined.EditNote)
        }
    }
}

/** Hides controls while the content scrolls towards its end and brings them back on the way up. */
private class ScrollHidden : NestedScrollConnection {
    var visible by mutableStateOf(true)
        private set

    override fun onPreScroll(available: Offset, source: NestedScrollSource): Offset {
        if (available.y < -1f) visible = false else if (available.y > 1f) visible = true
        return Offset.Zero
    }
}

/** Floating toolbar of the full-screen grid. */
@Composable
private fun FullScreenControls(
    visible: Boolean,
    canGoUp: Boolean,
    onUp: () -> Unit,
    onMix: (() -> Unit)?,
    onGridLayout: () -> Unit,
    onExit: () -> Unit,
    modifier: Modifier
) {
    AnimatedVisibility(visible, modifier.padding(16.dp), enter = fadeIn(), exit = fadeOut()) {
        Surface(
            shape = CircleShape,
            color = MaterialTheme.colorScheme.surfaceContainerHigh,
            shadowElevation = 6.dp
        ) {
            Row(Modifier.padding(horizontal = 4.dp)) {
                if (canGoUp) AppIconButton(Icons.AutoMirrored.Outlined.ArrowBack, "Up", onUp)
                if (onMix != null) AppIconButton(Icons.Outlined.Shuffle, "Random order", onMix)
                AppIconButton(Icons.Outlined.Tune, "Grid layout", onGridLayout)
                AppIconButton(Icons.Outlined.FullscreenExit, "Exit full screen", onExit)
            }
        }
    }
}
