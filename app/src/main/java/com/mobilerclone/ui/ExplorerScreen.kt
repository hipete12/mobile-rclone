package com.mobilerclone.ui

import android.graphics.Bitmap
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.staggeredgrid.LazyVerticalStaggeredGrid
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridCells
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridItemSpan
import androidx.compose.foundation.lazy.staggeredgrid.items as staggeredItems
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import com.mobilerclone.upload.UploadBatchStatus
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.automirrored.filled.NoteAdd
import androidx.compose.material.icons.automirrored.filled.OpenInNew
import androidx.compose.material.icons.automirrored.filled.Sort
import androidx.compose.material.icons.automirrored.filled.ViewList
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.AudioFile
import androidx.compose.material.icons.filled.Cached
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CloudDownload
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.ContentCut
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.CreateNewFolder
import androidx.compose.material.icons.filled.DarkMode
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Description
import androidx.compose.material.icons.filled.DriveFileRenameOutline
import androidx.compose.material.icons.filled.DriveFolderUpload
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Fullscreen
import androidx.compose.material.icons.filled.FullscreenExit
import androidx.compose.material.icons.filled.GridView
import androidx.compose.material.icons.filled.Image
import androidx.compose.material.icons.filled.LightMode
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.PhoneAndroid
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.SelectAll
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.filled.Tune
import androidx.compose.material.icons.filled.UploadFile
import androidx.compose.material.icons.filled.VideoFile
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.cache.MediaCacheManifest
import com.mobilerclone.rclone.ClipboardMode
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.OpenStrategy
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.theme.AppThemeMode
import kotlin.math.roundToInt

@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
fun ExplorerScreen(
    state: MainUiState,
    controller: MainController,
    thumbnailCache: ImageThumbnailCache,
    needsStoragePermission: Boolean,
    onRequestStoragePermission: () -> Unit,
    onPickUploadFiles: () -> Unit,
    onPickUploadFolder: () -> Unit,
    onPickDownloadFolder: (List<FileEntry>) -> Unit = {}
) {
    var showNewFolderDialog by remember { mutableStateOf(false) }
    var showNewFileDialog by remember { mutableStateOf(false) }
    var showLocalUploadPicker by remember { mutableStateOf(false) }
    var showGridConfigDialog by remember { mutableStateOf(false) }
    var isEnteringGridDialog by remember { mutableStateOf(true) }
    var showMediaCacheDialog by remember { mutableStateOf(false) }
    var renameTarget by remember { mutableStateOf<FileEntry?>(null) }
    var deleteTargets by remember { mutableStateOf<List<FileEntry>?>(null) }
    var showFabMenu by remember { mutableStateOf(false) }
    var showSortMenu by remember { mutableStateOf(false) }
    var showRemoteMenu by remember { mutableStateOf(false) }
    var showSearch by remember { mutableStateOf(false) }

    val inSelectionMode = state.selectedPaths.isNotEmpty()
    val isGridMode = state.viewMode == ExplorerViewMode.GRID
    val isFullScreenGrid = isGridMode && state.isGridFullScreen

    Scaffold(
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        topBar = {
            if (inSelectionMode) {
                Surface(
                    color = MaterialTheme.colorScheme.surfaceContainer,
                    tonalElevation = 2.dp
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .statusBarsPadding()
                            .height(48.dp)
                            .padding(horizontal = 4.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        IconButton(onClick = { controller.clearSelection() }, modifier = Modifier.size(40.dp)) {
                            Icon(Icons.Default.Close, contentDescription = "Clear selection", modifier = Modifier.size(20.dp))
                        }
                        Text(
                            text = "${state.selectedPaths.size} selected",
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier
                                .weight(1f)
                                .padding(horizontal = 4.dp)
                        )
                        IconButton(onClick = { controller.selectAllVisible() }, modifier = Modifier.size(40.dp)) {
                            Icon(Icons.Default.SelectAll, contentDescription = "Select all", modifier = Modifier.size(20.dp))
                        }
                        IconButton(
                            onClick = {
                                val targets = state.entries.filter { it.path in state.selectedPaths }
                                if (targets.isNotEmpty()) {
                                    onPickDownloadFolder(targets)
                                }
                            },
                            modifier = Modifier.size(40.dp)
                        ) {
                            Icon(Icons.Default.CloudDownload, contentDescription = "Download selected", modifier = Modifier.size(20.dp))
                        }
                        IconButton(onClick = { controller.copySelectionToClipboard(ClipboardMode.COPY) }, modifier = Modifier.size(40.dp)) {
                            Icon(Icons.Default.ContentCopy, contentDescription = "Copy", modifier = Modifier.size(20.dp))
                        }
                        IconButton(onClick = { controller.copySelectionToClipboard(ClipboardMode.CUT) }, modifier = Modifier.size(40.dp)) {
                            Icon(Icons.Default.ContentCut, contentDescription = "Cut", modifier = Modifier.size(20.dp))
                        }
                        IconButton(
                            onClick = { deleteTargets = state.entries.filter { it.path in state.selectedPaths } },
                            modifier = Modifier.size(40.dp)
                        ) {
                            Icon(Icons.Default.Delete, contentDescription = "Delete", modifier = Modifier.size(20.dp))
                        }
                    }
                }
            } else if (!isFullScreenGrid) {
                Surface(
                    color = MaterialTheme.colorScheme.surfaceContainerLow,
                    tonalElevation = 1.dp
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .statusBarsPadding()
                            .height(48.dp)
                            .padding(horizontal = 4.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        if (state.currentPath.isNotEmpty()) {
                            IconButton(
                                onClick = { controller.navigateUp() },
                                modifier = Modifier.size(38.dp)
                            ) {
                                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Up", modifier = Modifier.size(20.dp))
                            }
                        } else {
                            Spacer(Modifier.width(8.dp))
                        }

                        // Compact clickable remote switcher + current folder path
                        Box(modifier = Modifier.weight(1f)) {
                            Row(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(6.dp))
                                    .clickable { showRemoteMenu = true }
                                    .padding(horizontal = 4.dp, vertical = 2.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Column(modifier = Modifier.weight(1f, fill = false)) {
                                    Row(verticalAlignment = Alignment.CenterVertically) {
                                        Text(
                                            text = state.currentRemote,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                            style = MaterialTheme.typography.titleMedium,
                                            fontWeight = FontWeight.SemiBold,
                                            modifier = Modifier.weight(1f, fill = false)
                                        )
                                        Icon(
                                            imageVector = Icons.Default.ArrowDropDown,
                                            contentDescription = "Switch remote",
                                            modifier = Modifier.size(18.dp),
                                            tint = MaterialTheme.colorScheme.onSurfaceVariant
                                        )
                                    }
                                    if (state.currentPath.isNotEmpty()) {
                                        Text(
                                            text = "/${state.currentPath}",
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant
                                        )
                                    }
                                }
                            }
                            DropdownMenu(expanded = showRemoteMenu, onDismissRequest = { showRemoteMenu = false }) {
                                state.remotes.forEach { remote ->
                                    DropdownMenuItem(
                                        leadingIcon = {
                                            when {
                                                remote.isDefaultLocal -> Icon(Icons.Default.PhoneAndroid, null, Modifier.size(18.dp))
                                                remote.isCrypt -> Icon(Icons.Default.Lock, null, Modifier.size(18.dp))
                                                else -> Icon(Icons.Default.Folder, null, Modifier.size(18.dp))
                                            }
                                        },
                                        text = {
                                            Text(
                                                text = remote.name,
                                                style = MaterialTheme.typography.bodyMedium,
                                                maxLines = 1,
                                                overflow = TextOverflow.Ellipsis,
                                                fontWeight = if (remote.name == state.currentRemote) FontWeight.Bold else FontWeight.Normal
                                            )
                                        },
                                        onClick = {
                                            showRemoteMenu = false
                                            controller.openRemote(remote.name, "")
                                        }
                                    )
                                }
                            }
                        }

                        if (isGridMode) {
                            IconButton(
                                onClick = { controller.setGridFullScreen(true) },
                                modifier = Modifier.size(38.dp)
                            ) {
                                Icon(Icons.Default.Fullscreen, contentDescription = "Fullscreen grid", modifier = Modifier.size(20.dp))
                            }
                            IconButton(
                                onClick = {
                                    isEnteringGridDialog = false
                                    showGridConfigDialog = true
                                },
                                modifier = Modifier.size(38.dp)
                            ) {
                                Icon(Icons.Default.Tune, contentDescription = "Grid settings", modifier = Modifier.size(20.dp))
                            }
                            IconButton(
                                onClick = { controller.exitGridView() },
                                modifier = Modifier.size(38.dp)
                            ) {
                                Icon(Icons.AutoMirrored.Filled.ViewList, contentDescription = "Switch to list view", modifier = Modifier.size(20.dp))
                            }
                        } else {
                            IconButton(
                                onClick = { controller.enterGridView(state.gridConfig, fullScreen = false) },
                                modifier = Modifier.size(38.dp)
                            ) {
                                Icon(Icons.Default.GridView, contentDescription = "Open grid view", modifier = Modifier.size(20.dp))
                            }
                            IconButton(
                                onClick = { showMediaCacheDialog = true },
                                modifier = Modifier.size(38.dp)
                            ) {
                                Icon(
                                    imageVector = Icons.Default.Cached,
                                    contentDescription = "Folder media cache (.img) settings",
                                    modifier = Modifier.size(20.dp),
                                    tint = if (state.mediaCacheConfig.enabled) {
                                        MaterialTheme.colorScheme.primary
                                    } else {
                                        MaterialTheme.colorScheme.onSurfaceVariant
                                    }
                                )
                            }
                            IconButton(
                                onClick = {
                                    showSearch = !showSearch
                                    if (!showSearch) controller.setSearchQuery("")
                                },
                                modifier = Modifier.size(38.dp)
                            ) {
                                Icon(Icons.Default.Search, contentDescription = "Search", modifier = Modifier.size(20.dp))
                            }
                        }

                        Box {
                            IconButton(
                                onClick = { showSortMenu = true },
                                modifier = Modifier.size(38.dp)
                            ) {
                                Icon(
                                    imageVector = if (isGridMode) Icons.Default.MoreVert else Icons.AutoMirrored.Filled.Sort,
                                    contentDescription = "More options",
                                    modifier = Modifier.size(20.dp)
                                )
                            }
                            DropdownMenu(expanded = showSortMenu, onDismissRequest = { showSortMenu = false }) {
                                if (isGridMode) {
                                    DropdownMenuItem(
                                        leadingIcon = { Icon(Icons.Default.Search, null) },
                                        text = { Text(if (showSearch) "Hide Search" else "Search Folder") },
                                        onClick = {
                                            showSortMenu = false
                                            showSearch = !showSearch
                                            if (!showSearch) controller.setSearchQuery("")
                                        }
                                    )
                                }
                                DropdownMenuItem(
                                    leadingIcon = { Icon(Icons.Default.Refresh, null) },
                                    text = { Text("Refresh Folder") },
                                    onClick = {
                                        showSortMenu = false
                                        controller.refreshCurrentDirectory()
                                    }
                                )
                                DropdownMenuItem(
                                    leadingIcon = {
                                        Icon(
                                            imageVector = Icons.Default.Cached,
                                            contentDescription = null,
                                            tint = if (state.mediaCacheConfig.enabled) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
                                        )
                                    },
                                    text = {
                                        Text(
                                            if (state.mediaCacheConfig.enabled) {
                                                "Media Cache (.img): ON"
                                            } else {
                                                "Media Cache (.img): OFF"
                                            }
                                        )
                                    },
                                    onClick = {
                                        showSortMenu = false
                                        showMediaCacheDialog = true
                                    }
                                )
                                DropdownMenuItem(
                                    leadingIcon = {
                                        Icon(
                                            imageVector = Icons.Default.Image,
                                            contentDescription = null,
                                            tint = if (state.useBuiltinImageViewer) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
                                        )
                                    },
                                    text = {
                                        Text(
                                            if (state.useBuiltinImageViewer) {
                                                "Built-in Image Viewer: ON"
                                            } else {
                                                "Built-in Image Viewer: OFF"
                                            }
                                        )
                                    },
                                    onClick = {
                                        controller.setUseBuiltinImageViewer(!state.useBuiltinImageViewer)
                                        showSortMenu = false
                                    }
                                )
                                DropdownMenuItem(
                                    leadingIcon = {
                                        Icon(
                                            imageVector = if (state.themeMode == AppThemeMode.LIGHT) Icons.Default.LightMode else Icons.Default.DarkMode,
                                            contentDescription = null,
                                            tint = if (state.themeMode == AppThemeMode.DARK) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
                                        )
                                    },
                                    text = { Text("Theme: ${state.themeMode.displayName}") },
                                    onClick = {
                                        controller.cycleThemeMode()
                                        showSortMenu = false
                                    }
                                )
                                HorizontalDivider()
                                SortOrder.entries.forEach { order ->
                                    DropdownMenuItem(
                                        text = {
                                            Text(
                                                when (order) {
                                                    SortOrder.NAME_ASC -> "Name (A → Z)"
                                                    SortOrder.NAME_DESC -> "Name (Z → A)"
                                                    SortOrder.SIZE_DESC -> "Largest first"
                                                    SortOrder.MODIFIED_DESC -> "Newest first"
                                                }
                                            )
                                        },
                                        onClick = {
                                            controller.setSortOrder(order)
                                            showSortMenu = false
                                        }
                                    )
                                }
                            }
                        }
                    }
                }
            }
        },
        floatingActionButton = {
            if (!isFullScreenGrid) {
                Box {
                    FloatingActionButton(onClick = { showFabMenu = true }) {
                        Icon(Icons.Default.Add, contentDescription = "Create or upload")
                    }
                    DropdownMenu(expanded = showFabMenu, onDismissRequest = { showFabMenu = false }) {
                        DropdownMenuItem(
                            leadingIcon = { Icon(Icons.AutoMirrored.Filled.NoteAdd, null) },
                            text = { Text("New Note / Text File") },
                            onClick = {
                                showFabMenu = false
                                showNewFileDialog = true
                            }
                        )
                        DropdownMenuItem(
                            leadingIcon = { Icon(Icons.Default.CreateNewFolder, null) },
                            text = { Text("New Folder") },
                            onClick = {
                                showFabMenu = false
                                showNewFolderDialog = true
                            }
                        )
                        HorizontalDivider()
                        DropdownMenuItem(
                            leadingIcon = { Icon(Icons.Default.SelectAll, null) },
                            text = { Text("Upload from Device (Select All)") },
                            onClick = {
                                showFabMenu = false
                                showLocalUploadPicker = true
                            }
                        )
                        DropdownMenuItem(
                            leadingIcon = { Icon(Icons.Default.UploadFile, null) },
                            text = { Text("Upload Files (System Picker)") },
                            onClick = {
                                showFabMenu = false
                                onPickUploadFiles()
                            }
                        )
                        DropdownMenuItem(
                            leadingIcon = { Icon(Icons.Default.DriveFolderUpload, null) },
                            text = { Text("Upload Folder (System Picker)") },
                            onClick = {
                                showFabMenu = false
                                onPickUploadFolder()
                            }
                        )
                    }
                }
            }
        }
    ) { innerPadding ->
        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
        ) {
            Column(modifier = Modifier.fillMaxSize()) {
                if (!isFullScreenGrid) {
                    // Remote quick switcher chips (List View only — in Grid View tap the header title to switch remotes)
                    if (!isGridMode && state.remotes.size > 1) {
                        LazyRow(
                            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 2.dp),
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            items(state.remotes, key = { it.name }) { remote ->
                                FilterChip(
                                    selected = remote.name == state.currentRemote,
                                    onClick = { controller.openRemote(remote.name, "") },
                                    label = { Text(remote.name, style = MaterialTheme.typography.labelMedium) },
                                    leadingIcon = {
                                        when {
                                            remote.isDefaultLocal -> Icon(Icons.Default.PhoneAndroid, null, Modifier.size(14.dp))
                                            remote.isCrypt -> Icon(Icons.Default.Lock, null, Modifier.size(14.dp))
                                        }
                                    },
                                    modifier = Modifier.height(30.dp)
                                )
                            }
                        }
                    }

                    // Slim clickable breadcrumb bar (only shown inside subfolders to avoid wasting space at root)
                    if (state.currentPath.isNotEmpty()) {
                        val crumbs = remember(state.currentRemote, state.currentPath) {
                            RcloneConfigHelper.breadcrumbs(state.currentRemote, state.currentPath)
                        }
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .horizontalScroll(rememberScrollState())
                                .padding(horizontal = 10.dp, vertical = 3.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            crumbs.forEachIndexed { idx, (label, path) ->
                                if (idx > 0) {
                                    Text(
                                        text = " / ",
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        style = MaterialTheme.typography.labelSmall
                                    )
                                }
                                Text(
                                    text = label,
                                    style = MaterialTheme.typography.labelMedium,
                                    color = if (idx == crumbs.lastIndex) {
                                        MaterialTheme.colorScheme.primary
                                    } else {
                                        MaterialTheme.colorScheme.onSurfaceVariant
                                    },
                                    fontWeight = if (idx == crumbs.lastIndex) FontWeight.SemiBold else FontWeight.Normal,
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(4.dp))
                                        .clickable { controller.navigateToPath(path) }
                                        .padding(horizontal = 4.dp, vertical = 2.dp)
                                )
                            }
                        }
                    }

                    if (showSearch) {
                        OutlinedTextField(
                            value = state.searchQuery,
                            onValueChange = { controller.setSearchQuery(it) },
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 10.dp, vertical = 4.dp),
                            placeholder = { Text("Filter current folder…") },
                            singleLine = true,
                            trailingIcon = {
                                if (state.searchQuery.isNotEmpty()) {
                                    IconButton(onClick = { controller.setSearchQuery("") }) {
                                        Icon(Icons.Default.Close, contentDescription = "Clear search")
                                    }
                                }
                            }
                        )
                    }

                    // Local storage All Files Access prompt if needed
                    if (needsStoragePermission && state.currentRemote == "local") {
                        Card(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 10.dp, vertical = 4.dp),
                            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer)
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(10.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Column(modifier = Modifier.weight(1f)) {
                                    Text("All Files Access Needed", fontWeight = FontWeight.SemiBold, style = MaterialTheme.typography.labelLarge)
                                    Text(
                                        "Grant storage access to browse and transfer files on local storage.",
                                        style = MaterialTheme.typography.bodySmall
                                    )
                                }
                                TextButton(onClick = onRequestStoragePermission) {
                                    Text("Grant")
                                }
                            }
                        }
                    }

                    // Active HTTP Range stream banner
                    state.activeStream?.let { stream ->
                        Surface(
                            color = MaterialTheme.colorScheme.secondaryContainer,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 10.dp, vertical = 2.dp),
                            shape = MaterialTheme.shapes.small
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 10.dp, vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Icon(Icons.Default.PlayArrow, null, tint = MaterialTheme.colorScheme.onSecondaryContainer, modifier = Modifier.size(16.dp))
                                Spacer(Modifier.width(6.dp))
                                Text(
                                    text = "Streaming: ${stream.fileName}",
                                    modifier = Modifier.weight(1f),
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    style = MaterialTheme.typography.labelMedium
                                )
                                IconButton(onClick = { controller.stopActiveStream() }, modifier = Modifier.size(28.dp)) {
                                    Icon(Icons.Default.Stop, contentDescription = "Stop stream", modifier = Modifier.size(16.dp))
                                }
                            }
                        }
                    }

                    // Persistent cross-remote clipboard bar
                    state.clipboard?.let { cb ->
                        Surface(
                            color = MaterialTheme.colorScheme.tertiaryContainer,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 10.dp, vertical = 2.dp),
                            shape = MaterialTheme.shapes.small
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 10.dp, vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Icon(Icons.Default.ContentPaste, null, modifier = Modifier.size(16.dp))
                                Spacer(Modifier.width(6.dp))
                                Text(
                                    text = "${cb.items.size} item(s) to ${if (cb.mode == ClipboardMode.COPY) "copy" else "move"}",
                                    modifier = Modifier.weight(1f),
                                    style = MaterialTheme.typography.labelMedium
                                )
                                TextButton(
                                    onClick = { controller.pasteClipboardHere() },
                                    contentPadding = PaddingValues(horizontal = 8.dp, vertical = 0.dp)
                                ) {
                                    Text("Paste here", style = MaterialTheme.typography.labelMedium)
                                }
                                IconButton(onClick = { controller.clearClipboard() }, modifier = Modifier.size(28.dp)) {
                                    Icon(Icons.Default.Close, contentDescription = "Clear clipboard", modifier = Modifier.size(16.dp))
                                }
                            }
                        }
                    }

                    // Compact .img media cache status / progress bar
                    state.folderCacheStatus?.let { cacheStatus ->
                        if (state.mediaCacheConfig.enabled && (cacheStatus.isSyncing || cacheStatus.cachedItemCount > 0 || cacheStatus.readOnlySkipped)) {
                            Surface(
                                color = if (cacheStatus.readOnlySkipped) {
                                    MaterialTheme.colorScheme.errorContainer.copy(alpha = 0.7f)
                                } else {
                                    MaterialTheme.colorScheme.surfaceContainerHigh
                                },
                                shape = MaterialTheme.shapes.small,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 10.dp, vertical = 2.dp)
                                    .clip(MaterialTheme.shapes.small)
                                    .clickable { controller.openProgressDetail(ProgressDetailTarget.MediaCache) }
                            ) {
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(horizontal = 8.dp, vertical = 4.dp),
                                    verticalAlignment = Alignment.CenterVertically
                                ) {
                                    if (cacheStatus.isSyncing) {
                                        CircularProgressIndicator(
                                            strokeWidth = 2.dp,
                                            modifier = Modifier.size(14.dp)
                                        )
                                    } else {
                                        Icon(
                                            imageVector = Icons.Default.Cached,
                                            contentDescription = null,
                                            tint = MaterialTheme.colorScheme.primary,
                                            modifier = Modifier.size(14.dp)
                                        )
                                    }
                                    Spacer(Modifier.width(6.dp))
                                    Text(
                                        text = when {
                                            cacheStatus.isSyncing -> {
                                                val suffix = if (cacheStatus.currentFileName.isNotBlank()) " • ${cacheStatus.currentFileName}" else ""
                                                "Caching .img (${cacheStatus.processedCount}/${cacheStatus.totalToProcess})$suffix"
                                            }
                                            cacheStatus.readOnlySkipped -> ".img cache skipped (read-only remote)"
                                            else -> ".img: ${cacheStatus.cachedItemCount} item(s) • ${RcloneConfigHelper.formatBytes(cacheStatus.totalCachedBytes)} cache (~${RcloneConfigHelper.formatBytes(cacheStatus.savedBytes)}/view saved)"
                                        },
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        style = MaterialTheme.typography.labelSmall,
                                        modifier = Modifier.weight(1f)
                                    )
                                    if (cacheStatus.isSyncing) {
                                        IconButton(
                                            onClick = { controller.cancelCurrentFolderCacheSync() },
                                            modifier = Modifier.size(24.dp)
                                        ) {
                                            Icon(Icons.Default.Stop, contentDescription = "Stop caching", modifier = Modifier.size(14.dp))
                                        }
                                    } else {
                                        Text(
                                            text = "Options",
                                            style = MaterialTheme.typography.labelSmall,
                                            color = MaterialTheme.colorScheme.primary,
                                            fontWeight = FontWeight.Medium,
                                            modifier = Modifier
                                                .clip(RoundedCornerShape(4.dp))
                                                .clickable { showMediaCacheDialog = true }
                                                .padding(horizontal = 6.dp, vertical = 2.dp)
                                        )
                                    }
                                }
                            }
                        }
                    }
                    val bgStatus = state.backgroundCacheStatus
                    val openSyncing = state.folderCacheStatus?.isSyncing == true
                    val showOpenCard = state.folderCacheStatus != null &&
                        (openSyncing || (state.folderCacheStatus?.cachedItemCount ?: 0) > 0 || state.folderCacheStatus?.readOnlySkipped == true)
                    if (!openSyncing && state.mediaCacheConfig.enabled && bgStatus.isRunning && !showOpenCard) {
                        Surface(
                            color = MaterialTheme.colorScheme.surfaceContainerHigh,
                            shape = RoundedCornerShape(8.dp),
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 10.dp, vertical = 2.dp)
                                .clip(RoundedCornerShape(8.dp))
                                .clickable { controller.openProgressDetail(ProgressDetailTarget.MediaCache) }
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 8.dp, vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                CircularProgressIndicator(
                                    strokeWidth = 2.dp,
                                    modifier = Modifier.size(14.dp)
                                )
                                Spacer(Modifier.width(6.dp))
                                val target = if (bgStatus.activePath.isBlank()) {
                                    "${bgStatus.activeRemote}:/"
                                } else {
                                    "${bgStatus.activeRemote}:/${bgStatus.activePath}"
                                }
                                val fileSuffix = if (bgStatus.activeFileName.isNotBlank()) " • ${bgStatus.activeFileName}" else ""
                                Text(
                                    text = "BG .img: $target$fileSuffix (${bgStatus.queuedFolders} queued)",
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    style = MaterialTheme.typography.labelSmall,
                                    modifier = Modifier.weight(1f)
                                )
                                IconButton(
                                    onClick = { controller.cancelCurrentFolderCacheSync() },
                                    modifier = Modifier.size(24.dp)
                                ) {
                                    Icon(Icons.Default.Stop, contentDescription = "Stop background caching", modifier = Modifier.size(14.dp))
                                }
                            }
                        }
                    }

                    val activeOrResumableBatch = state.uploadBatches.firstOrNull { it.isActive || it.canResume }
                    if (activeOrResumableBatch != null) {
                        Surface(
                            color = if (activeOrResumableBatch.canResume) {
                                MaterialTheme.colorScheme.errorContainer.copy(alpha = 0.75f)
                            } else {
                                MaterialTheme.colorScheme.surfaceContainerHigh
                            },
                            shape = RoundedCornerShape(8.dp),
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 10.dp, vertical = 2.dp)
                                .clip(RoundedCornerShape(8.dp))
                                .clickable {
                                    controller.openProgressDetail(ProgressDetailTarget.Batch(activeOrResumableBatch.id))
                                }
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 8.dp, vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                if (activeOrResumableBatch.isActive) {
                                    CircularProgressIndicator(
                                        strokeWidth = 2.dp,
                                        modifier = Modifier.size(14.dp)
                                    )
                                    Spacer(Modifier.width(6.dp))
                                }
                                val msg = when (activeOrResumableBatch.status) {
                                    UploadBatchStatus.PREPARING ->
                                        if (activeOrResumableBatch.totalFiles > 0) {
                                            "Preparing ${activeOrResumableBatch.title} (${activeOrResumableBatch.stagedFiles}/${activeOrResumableBatch.totalFiles})…"
                                        } else {
                                            "Preparing ${activeOrResumableBatch.title}…"
                                        }
                                    UploadBatchStatus.PAUSED,
                                    UploadBatchStatus.INTERRUPTED,
                                    UploadBatchStatus.FAILED ->
                                        "${if (activeOrResumableBatch.isDownload) "Download" else "Upload"} paused: ${activeOrResumableBatch.completedFiles}/${activeOrResumableBatch.totalFiles} files"
                                    else -> {
                                        val suffix = if (activeOrResumableBatch.activeFileName.isNotBlank()) {
                                            " • ${activeOrResumableBatch.activeFileName}"
                                        } else ""
                                        "${activeOrResumableBatch.verbPresent} ${activeOrResumableBatch.title} (${activeOrResumableBatch.completedFiles}/${activeOrResumableBatch.totalFiles})$suffix"
                                    }
                                }
                                Text(
                                    text = msg,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    style = MaterialTheme.typography.labelSmall,
                                    modifier = Modifier.weight(1f)
                                )
                                if (activeOrResumableBatch.canResume) {
                                    Text(
                                        text = "Resume",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.primary,
                                        fontWeight = FontWeight.Medium,
                                        modifier = Modifier
                                            .clip(RoundedCornerShape(4.dp))
                                            .clickable { controller.resumeUploadBatch(activeOrResumableBatch.id) }
                                            .padding(horizontal = 6.dp, vertical = 2.dp)
                                    )
                                }
                                Text(
                                    text = "Details",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.primary,
                                    fontWeight = FontWeight.Medium,
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(4.dp))
                                        .clickable {
                                            controller.openProgressDetail(ProgressDetailTarget.Batch(activeOrResumableBatch.id))
                                        }
                                        .padding(horizontal = 6.dp, vertical = 2.dp)
                                )
                            }
                        }
                    }
                }

                if (state.isLoadingFiles) {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }

                val visible = remember(
                    state.entries,
                    state.searchQuery,
                    state.sortOrder,
                    state.viewMode,
                    state.mediaCacheConfig.showHiddenCacheFolders
                ) {
                    state.visibleEntries
                }
                if (!state.isLoadingFiles && visible.isEmpty()) {
                    Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                        Text(
                            text = if (state.searchQuery.isNotBlank()) "No matching files" else "Folder is empty",
                            style = MaterialTheme.typography.bodyMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                } else if (isGridMode) {
                    ExplorerGridView(
                        remote = state.currentRemote,
                        currentPath = state.currentPath,
                        entries = visible,
                        gridConfig = state.gridConfig,
                        isFullScreen = isFullScreenGrid,
                        mediaCacheEnabled = state.mediaCacheConfig.enabled,
                        cacheManifest = state.currentFolderCacheManifest,
                        selectedPaths = state.selectedPaths,
                        inSelectionMode = inSelectionMode,
                        thumbnailCache = thumbnailCache,
                        controller = controller,
                        onRename = { renameTarget = it },
                        onDelete = { deleteTargets = listOf(it) },
                        onDownload = { onPickDownloadFolder(listOf(it)) }
                    )
                } else {
                    LazyColumn(modifier = Modifier.fillMaxSize()) {
                        items(
                            items = visible,
                            key = { "${state.currentRemote}:${it.path}" },
                            contentType = { if (it.isDir) "dir" else "file" }
                        ) { entry ->
                            val isSelected = entry.path in state.selectedPaths
                            val cachedRec = state.currentFolderCacheManifest.entries[entry.name]
                            val cachedThumbPath = cachedRec?.preferredThumbnailFileName()
                                ?.takeIf { it.isNotBlank() }
                                ?.let { thumbFile ->
                                    RcloneConfigHelper.joinPath(RcloneConfigHelper.mediaCacheDirPath(state.currentPath), thumbFile)
                                }
                            val hasCachedVersion = cachedRec?.cachedFileName?.isNotBlank() == true
                            var showMenu by remember { mutableStateOf(false) }

                            val canListThumb = !entry.isDir && (RcloneConfigHelper.isImageEntry(entry) || !cachedThumbPath.isNullOrBlank())
                            val listThumbBmp by produceState<Bitmap?>(
                                initialValue = if (canListThumb) {
                                    thumbnailCache.peekMemory(state.currentRemote, entry, 128, cachedThumbPath)
                                        ?: thumbnailCache.peekMemory(state.currentRemote, entry, 128, null)
                                } else {
                                    null
                                },
                                key1 = state.currentRemote,
                                key2 = "${entry.path}|${entry.modTimeMillis}|${entry.size}",
                                key3 = cachedThumbPath
                            ) {
                                if (!canListThumb) {
                                    value = null
                                    return@produceState
                                }
                                val hit = thumbnailCache.peekMemory(state.currentRemote, entry, 128, cachedThumbPath)
                                if (hit != null) {
                                    value = hit
                                    return@produceState
                                }
                                val loaded = thumbnailCache.loadThumbnail(state.currentRemote, entry, 128, cachedThumbPath)
                                if (loaded != null) {
                                    value = loaded
                                }
                            }

                            ListItem(
                                modifier = Modifier.combinedClickable(
                                    onClick = {
                                        if (inSelectionMode) {
                                            controller.toggleSelection(entry)
                                        } else {
                                            controller.openFile(entry)
                                        }
                                    },
                                    onLongClick = { controller.toggleSelection(entry) }
                                ),
                                colors = ListItemDefaults.colors(
                                    containerColor = if (isSelected) {
                                        MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.45f)
                                    } else {
                                        MaterialTheme.colorScheme.surface
                                    }
                                ),
                                leadingContent = {
                                    if (isSelected) {
                                        Icon(Icons.Default.CheckCircle, null, tint = MaterialTheme.colorScheme.primary)
                                    } else if (listThumbBmp != null) {
                                        Image(
                                            bitmap = listThumbBmp!!.asImageBitmap(),
                                            contentDescription = entry.name,
                                            contentScale = ContentScale.Crop,
                                            modifier = Modifier
                                                .size(38.dp)
                                                .clip(RoundedCornerShape(6.dp))
                                        )
                                    } else {
                                        Icon(
                                            imageVector = fileIconFor(entry),
                                            contentDescription = null,
                                            tint = if (entry.isDir) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant
                                        )
                                    }
                                },
                                headlineContent = {
                                    Text(
                                        text = entry.name,
                                        style = MaterialTheme.typography.titleSmall,
                                        fontWeight = FontWeight.Medium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                },
                                supportingContent = {
                                    Text(
                                        text = if (entry.isDir) {
                                            "Folder"
                                        } else {
                                            val cachedTag = if (hasCachedVersion) " • .img" else ""
                                            "${RcloneConfigHelper.formatBytes(entry.size)} • ${entry.mimeType}$cachedTag"
                                        },
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                },
                                trailingContent = {
                                    Box {
                                        IconButton(onClick = { showMenu = true }) {
                                            Icon(Icons.Default.MoreVert, contentDescription = "Actions")
                                        }
                                        FileEntryActionsDropdown(
                                            expanded = showMenu,
                                            entry = entry,
                                            hasCachedVersion = hasCachedVersion,
                                            controller = controller,
                                            onDismiss = { showMenu = false },
                                            onRename = { renameTarget = entry },
                                            onDelete = { deleteTargets = listOf(entry) },
                                            onDownload = { onPickDownloadFolder(listOf(entry)) }
                                        )
                                    }
                                }
                            )
                            HorizontalDivider(thickness = 0.5.dp, color = MaterialTheme.colorScheme.surfaceVariant)
                        }
                        item { Spacer(Modifier.height(80.dp)) }
                    }
                }
            }

            // Minimal translucent floating controls overlay when in Fullscreen Grid Mode
            if (isFullScreenGrid && !inSelectionMode) {
                Surface(
                    shape = CircleShape,
                    color = Color.Black.copy(alpha = 0.55f),
                    modifier = Modifier
                        .align(Alignment.TopEnd)
                        .padding(top = 12.dp, end = 12.dp)
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier.padding(horizontal = 4.dp, vertical = 2.dp)
                    ) {
                        if (state.currentPath.isNotEmpty()) {
                            IconButton(
                                onClick = { controller.navigateUp() },
                                modifier = Modifier.size(34.dp)
                            ) {
                                Icon(
                                    imageVector = Icons.AutoMirrored.Filled.ArrowBack,
                                    contentDescription = "Up",
                                    tint = Color.White,
                                    modifier = Modifier.size(18.dp)
                                )
                            }
                        }
                        IconButton(
                            onClick = {
                                isEnteringGridDialog = false
                                showGridConfigDialog = true
                            },
                            modifier = Modifier.size(34.dp)
                        ) {
                            Icon(
                                imageVector = Icons.Default.Tune,
                                contentDescription = "Grid options",
                                tint = Color.White,
                                modifier = Modifier.size(18.dp)
                            )
                        }
                        IconButton(
                            onClick = { controller.setGridFullScreen(false) },
                            modifier = Modifier.size(34.dp)
                        ) {
                            Icon(
                                imageVector = Icons.Default.FullscreenExit,
                                contentDescription = "Exit fullscreen",
                                tint = Color.White,
                                modifier = Modifier.size(18.dp)
                            )
                        }
                    }
                }
            }
        }
    }

    if (showMediaCacheDialog) {
        MediaCacheSettingsDialog(
            initialConfig = state.mediaCacheConfig,
            currentFolderStatus = state.folderCacheStatus,
            backgroundStatus = state.backgroundCacheStatus,
            currentFolderLabel = "${state.currentRemote}:/${state.currentPath}",
            onDismiss = { showMediaCacheDialog = false },
            onSave = { newCfg ->
                showMediaCacheDialog = false
                controller.updateMediaCacheConfig(newCfg)
            },
            onSyncNow = {
                showMediaCacheDialog = false
                controller.syncCurrentFolderCacheNow()
            },
            onClearCurrentFolder = {
                controller.clearCurrentFolderCache()
            }
        )
    }

    if (showGridConfigDialog) {
        GridConfigDialog(
            initialConfig = state.gridConfig,
            initialFullScreen = state.isGridFullScreen,
            isEntering = isEnteringGridDialog,
            onDismiss = { showGridConfigDialog = false },
            onConfirm = { newConfig, fullScreen ->
                showGridConfigDialog = false
                if (isEnteringGridDialog) {
                    controller.enterGridView(newConfig, fullScreen = fullScreen)
                } else {
                    controller.updateGridConfig(newConfig)
                    controller.setGridFullScreen(fullScreen)
                }
            }
        )
    }

    if (showLocalUploadPicker) {
        LocalUploadPickerDialog(
            controller = controller,
            destinationLabel = "${state.currentRemote}:/${state.currentPath}",
            needsStoragePermission = needsStoragePermission,
            onRequestStoragePermission = onRequestStoragePermission,
            onDismiss = { showLocalUploadPicker = false },
            onUploadSelected = { selectedEntries ->
                showLocalUploadPicker = false
                controller.uploadLocalEntries(selectedEntries)
            }
        )
    }

    if (showNewFolderDialog) {
        SimpleTextPromptDialog(
            title = "New Folder",
            label = "Folder name",
            initialValue = "",
            confirmLabel = "Create",
            onDismiss = { showNewFolderDialog = false },
            onConfirm = {
                showNewFolderDialog = false
                controller.createFolder(it)
            }
        )
    }

    if (showNewFileDialog) {
        SimpleTextPromptDialog(
            title = "New File / Note",
            label = "File name (e.g. notes.md)",
            initialValue = "note.md",
            confirmLabel = "Create & Edit",
            onDismiss = { showNewFileDialog = false },
            onConfirm = {
                showNewFileDialog = false
                controller.createNewTextFile(it)
            }
        )
    }

    renameTarget?.let { target ->
        SimpleTextPromptDialog(
            title = "Rename",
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
        AlertDialog(
            onDismissRequest = { deleteTargets = null },
            title = { Text("Delete ${targets.size} item(s)?") },
            text = {
                val preview = targets.take(3).joinToString("\n") { "• ${it.name}" }
                val extra = if (targets.size > 3) "\n…and ${targets.size - 3} more" else ""
                Text("This permanently deletes the selected item(s) from ${state.currentRemote}:\n\n$preview$extra")
            },
            confirmButton = {
                TextButton(onClick = {
                    deleteTargets = null
                    controller.deleteEntries(targets)
                }) {
                    Text("Delete", color = MaterialTheme.colorScheme.error)
                }
            },
            dismissButton = {
                TextButton(onClick = { deleteTargets = null }) { Text("Cancel") }
            }
        )
    }
}

/**
 * In-app local device file & folder upload picker with one-tap "Select All" and
 * checkbox selection for both individual files and entire folders.
 */
@Composable
private fun LocalUploadPickerDialog(
    controller: MainController,
    destinationLabel: String,
    needsStoragePermission: Boolean,
    onRequestStoragePermission: () -> Unit,
    onDismiss: () -> Unit,
    onUploadSelected: (List<FileEntry>) -> Unit
) {
    var localPath by remember { mutableStateOf("") }
    var entries by remember { mutableStateOf<List<FileEntry>>(emptyList()) }
    var isLoading by remember { mutableStateOf(true) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var selectedMap by remember { mutableStateOf<Map<String, FileEntry>>(emptyMap()) }

    LaunchedEffect(localPath) {
        isLoading = true
        loadError = null
        runCatching { controller.backend.list("local", localPath) }
            .onSuccess { list ->
                entries = list
                isLoading = false
            }
            .onFailure { err ->
                entries = emptyList()
                loadError = err.message ?: "Unable to read local storage"
                isLoading = false
            }
    }

    val allCurrentSelected = entries.isNotEmpty() && entries.all { it.path in selectedMap }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Column {
                Text("Upload from Device")
                Text(
                    text = "To: $destinationLabel",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        },
        text = {
            Column(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(6.dp)
            ) {
                if (needsStoragePermission) {
                    Card(
                        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Row(
                            modifier = Modifier.padding(10.dp),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Text(
                                "All Files Access is needed to list device folders.",
                                style = MaterialTheme.typography.bodySmall,
                                modifier = Modifier.weight(1f)
                            )
                            TextButton(onClick = onRequestStoragePermission) { Text("Grant") }
                        }
                    }
                }

                // Navigation + Select All toolbar
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    if (localPath.isNotEmpty()) {
                        IconButton(onClick = { localPath = RcloneConfigHelper.parentPath(localPath) }) {
                            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Up")
                        }
                    }
                    Text(
                        text = if (localPath.isEmpty()) "/local" else "/$localPath",
                        style = MaterialTheme.typography.labelMedium,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f)
                    )
                    TextButton(
                        enabled = entries.isNotEmpty(),
                        onClick = {
                            selectedMap = if (allCurrentSelected) {
                                val next = LinkedHashMap(selectedMap)
                                entries.forEach { next.remove(it.path) }
                                next
                            } else {
                                val next = LinkedHashMap(selectedMap)
                                entries.forEach { next[it.path] = it }
                                next
                            }
                        }
                    ) {
                        Text(if (allCurrentSelected) "Deselect All" else "Select All")
                    }
                }

                if (isLoading) {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }

                loadError?.let { err ->
                    Text(err, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
                }

                LazyColumn(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(max = 340.dp)
                ) {
                    if (!isLoading && entries.isEmpty() && loadError == null) {
                        item {
                            Text(
                                "Folder is empty",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(vertical = 16.dp)
                            )
                        }
                    } else {
                        items(entries, key = { it.path }) { entry ->
                            val checked = entry.path in selectedMap
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable {
                                        if (entry.isDir) {
                                            localPath = entry.path
                                        } else {
                                            selectedMap = LinkedHashMap(selectedMap).apply {
                                                if (checked) remove(entry.path) else put(entry.path, entry)
                                            }
                                        }
                                    }
                                    .padding(vertical = 4.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Checkbox(
                                    checked = checked,
                                    onCheckedChange = { isChecked ->
                                        selectedMap = LinkedHashMap(selectedMap).apply {
                                            if (isChecked) put(entry.path, entry) else remove(entry.path)
                                        }
                                    }
                                )
                                Icon(
                                    imageVector = fileIconFor(entry),
                                    contentDescription = null,
                                    tint = if (entry.isDir) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                                    modifier = Modifier.size(20.dp)
                                )
                                Spacer(Modifier.width(8.dp))
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = entry.name,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        style = MaterialTheme.typography.bodyMedium
                                    )
                                    Text(
                                        text = if (entry.isDir) "Folder (tap name to open, check to upload)" else RcloneConfigHelper.formatBytes(entry.size),
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant
                                    )
                                }
                            }
                            HorizontalDivider(thickness = 0.5.dp)
                        }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = selectedMap.isNotEmpty(),
                onClick = { onUploadSelected(selectedMap.values.toList()) }
            ) {
                Text("Upload (${selectedMap.size})")
            }
        },
        dismissButton = {
            Row {
                if (selectedMap.isNotEmpty()) {
                    TextButton(onClick = { selectedMap = emptyMap() }) { Text("Clear") }
                }
                TextButton(onClick = onDismiss) { Text("Cancel") }
            }
        }
    )
}

@Composable
private fun SimpleTextPromptDialog(
    title: String,
    label: String,
    initialValue: String,
    confirmLabel: String,
    onDismiss: () -> Unit,
    onConfirm: (String) -> Unit
) {
    var value by remember(initialValue) { mutableStateOf(initialValue) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            OutlinedTextField(
                value = value,
                onValueChange = { value = it },
                label = { Text(label) },
                singleLine = true,
                modifier = Modifier.fillMaxWidth()
            )
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(value) }, enabled = value.isNotBlank()) {
                Text(confirmLabel)
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        }
    )
}

@Composable
private fun FileEntryActionsDropdown(
    expanded: Boolean,
    entry: FileEntry,
    hasCachedVersion: Boolean,
    controller: MainController,
    onDismiss: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
    onDownload: () -> Unit
) {
    DropdownMenu(expanded = expanded, onDismissRequest = onDismiss) {
        if (!entry.isDir) {
            if (RcloneConfigHelper.isImageEntry(entry)) {
                DropdownMenuItem(
                    leadingIcon = { Icon(Icons.Default.Image, null) },
                    text = { Text("Open in Built-in Image Viewer") },
                    onClick = {
                        onDismiss()
                        controller.openImageViewer(entry)
                    }
                )
            }
            if (hasCachedVersion) {
                DropdownMenuItem(
                    leadingIcon = { Icon(Icons.AutoMirrored.Filled.OpenInNew, null) },
                    text = { Text("Open Original (Full Quality)") },
                    onClick = {
                        onDismiss()
                        controller.openFile(entry, forceOriginal = true)
                    }
                )
            }
            DropdownMenuItem(
                leadingIcon = { Icon(Icons.AutoMirrored.Filled.OpenInNew, null) },
                text = { Text("Open with… (choose app)") },
                onClick = {
                    onDismiss()
                    controller.openFile(entry, alwaysChoose = true)
                }
            )
            DropdownMenuItem(
                text = { Text("Stream via HTTP (VLC / Player)") },
                onClick = {
                    onDismiss()
                    controller.openFile(entry, OpenStrategy.HTTP_STREAM)
                }
            )
            DropdownMenuItem(
                text = { Text("Open via Seekable Content Proxy") },
                onClick = {
                    onDismiss()
                    controller.openFile(entry, OpenStrategy.PROXY_CONTENT_URI)
                }
            )
            DropdownMenuItem(
                text = { Text("Download & Open with App") },
                onClick = {
                    onDismiss()
                    controller.openFile(entry, OpenStrategy.DOWNLOAD_CACHE)
                }
            )
            DropdownMenuItem(
                text = { Text("Edit as Text / Note") },
                onClick = {
                    onDismiss()
                    controller.openFile(entry, OpenStrategy.IN_APP_TEXT_EDITOR)
                }
            )
            HorizontalDivider()
        }
        DropdownMenuItem(
            leadingIcon = { Icon(Icons.Default.CloudDownload, null) },
            text = { Text(if (entry.isDir) "Download Folder to Device" else "Download to Device") },
            onClick = {
                onDismiss()
                onDownload()
            }
        )
        DropdownMenuItem(
            leadingIcon = { Icon(Icons.Default.ContentCopy, null) },
            text = { Text("Copy") },
            onClick = {
                onDismiss()
                controller.copySelectionToClipboard(ClipboardMode.COPY, entry)
            }
        )
        DropdownMenuItem(
            leadingIcon = { Icon(Icons.Default.ContentCut, null) },
            text = { Text("Cut / Move") },
            onClick = {
                onDismiss()
                controller.copySelectionToClipboard(ClipboardMode.CUT, entry)
            }
        )
        DropdownMenuItem(
            leadingIcon = { Icon(Icons.Default.DriveFileRenameOutline, null) },
            text = { Text("Rename") },
            onClick = {
                onDismiss()
                onRename()
            }
        )
        DropdownMenuItem(
            leadingIcon = { Icon(Icons.Default.Delete, null) },
            text = { Text("Delete") },
            onClick = {
                onDismiss()
                onDelete()
            }
        )
    }
}

private sealed class ThumbnailLoadState {
    data object Loading : ThumbnailLoadState()
    data class Loaded(val bitmap: Bitmap) : ThumbnailLoadState()
    data object Fallback : ThumbnailLoadState()
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ExplorerGridView(
    remote: String,
    currentPath: String,
    entries: List<FileEntry>,
    gridConfig: GridViewConfig,
    isFullScreen: Boolean,
    mediaCacheEnabled: Boolean,
    cacheManifest: MediaCacheManifest,
    selectedPaths: Set<String>,
    inSelectionMode: Boolean,
    thumbnailCache: ImageThumbnailCache,
    controller: MainController,
    onRename: (FileEntry) -> Unit,
    onDelete: (FileEntry) -> Unit,
    onDownload: (FileEntry) -> Unit
) {
    val spacing = gridConfig.spacingDp.dp
    val targetThumbPx = remember(gridConfig.columns) {
        when (gridConfig.columns) {
            1 -> 1280
            2 -> 720
            3 -> 520
            4 -> 380
            else -> 280
        }
    }

    val pictureEntries = remember(entries) {
        entries.filter { !it.isDir && RcloneConfigHelper.isImageEntry(it) }
    }
    val otherEntries = remember(entries) {
        entries.filter { it.isDir || !RcloneConfigHelper.isImageEntry(it) }
    }

    LazyVerticalStaggeredGrid(
        columns = StaggeredGridCells.Fixed(gridConfig.columns),
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(
            start = spacing,
            end = spacing,
            top = spacing,
            bottom = if (isFullScreen) spacing else 84.dp
        ),
        horizontalArrangement = Arrangement.spacedBy(spacing),
        verticalItemSpacing = spacing
    ) {
        if (pictureEntries.isNotEmpty()) {
            staggeredItems(
                items = pictureEntries,
                key = { "$remote:${it.path}" },
                contentType = { "grid_img" }
            ) { entry ->
                val cachedRecord = cacheManifest.entries[entry.name]
                val cachedThumbPath = cachedRecord?.preferredThumbnailFileName()
                    ?.takeIf { it.isNotBlank() }
                    ?.let { thumbFile ->
                        RcloneConfigHelper.joinPath(RcloneConfigHelper.mediaCacheDirPath(currentPath), thumbFile)
                    }
                val hasCachedVersion = mediaCacheEnabled && cachedRecord?.cachedFileName?.isNotBlank() == true

                ExplorerGridTile(
                    remote = remote,
                    entry = entry,
                    cachedThumbPath = cachedThumbPath,
                    hasCachedVersion = hasCachedVersion,
                    gridConfig = gridConfig,
                    targetThumbPx = targetThumbPx,
                    isSelected = entry.path in selectedPaths,
                    inSelectionMode = inSelectionMode,
                    thumbnailCache = thumbnailCache,
                    controller = controller,
                    onRename = { onRename(entry) },
                    onDelete = { onDelete(entry) },
                    onDownload = { onDownload(entry) }
                )
            }
        }
        if (pictureEntries.isNotEmpty() && otherEntries.isNotEmpty()) {
            item(span = StaggeredGridItemSpan.FullLine, key = "grid_other_files_header") {
                Column(modifier = Modifier.fillMaxWidth().padding(top = 4.dp, bottom = 2.dp)) {
                    HorizontalDivider(color = MaterialTheme.colorScheme.outlineVariant.copy(alpha = 0.5f))
                    Spacer(Modifier.height(6.dp))
                    Text(
                        text = "Folders & Other Files",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
        }
        if (otherEntries.isNotEmpty()) {
            staggeredItems(
                items = otherEntries,
                key = { "$remote:${it.path}" },
                contentType = { if (it.isDir) "grid_dir" else "grid_other" }
            ) { entry ->
                val cachedRecord = cacheManifest.entries[entry.name]
                val cachedThumbPath = cachedRecord?.preferredThumbnailFileName()
                    ?.takeIf { it.isNotBlank() }
                    ?.let { thumbFile ->
                        RcloneConfigHelper.joinPath(RcloneConfigHelper.mediaCacheDirPath(currentPath), thumbFile)
                    }
                val hasCachedVersion = mediaCacheEnabled && cachedRecord?.cachedFileName?.isNotBlank() == true

                ExplorerGridTile(
                    remote = remote,
                    entry = entry,
                    cachedThumbPath = cachedThumbPath,
                    hasCachedVersion = hasCachedVersion,
                    gridConfig = gridConfig,
                    targetThumbPx = targetThumbPx,
                    isSelected = entry.path in selectedPaths,
                    inSelectionMode = inSelectionMode,
                    thumbnailCache = thumbnailCache,
                    controller = controller,
                    onRename = { onRename(entry) },
                    onDelete = { onDelete(entry) },
                    onDownload = { onDownload(entry) }
                )
            }
        }
        if (!isFullScreen) {
            item(span = StaggeredGridItemSpan.FullLine) {
                Spacer(Modifier.height(12.dp))
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun ExplorerGridTile(
    remote: String,
    entry: FileEntry,
    cachedThumbPath: String?,
    hasCachedVersion: Boolean,
    gridConfig: GridViewConfig,
    targetThumbPx: Int,
    isSelected: Boolean,
    inSelectionMode: Boolean,
    thumbnailCache: ImageThumbnailCache,
    controller: MainController,
    onRename: () -> Unit,
    onDelete: () -> Unit,
    onDownload: () -> Unit
) {
    val isImage = remember(entry.name, entry.mimeType, entry.isDir) {
        RcloneConfigHelper.isImageEntry(entry)
    }
    val isVideo = remember(entry.name, entry.mimeType, entry.isDir) {
        RcloneConfigHelper.isVideoEntry(entry)
    }
    val canLoadThumb = isImage || (isVideo && !cachedThumbPath.isNullOrBlank())
    var showMenu by remember { mutableStateOf(false) }

    val thumbState by produceState<ThumbnailLoadState>(
        initialValue = if (canLoadThumb) {
            (thumbnailCache.peekMemory(remote, entry, targetThumbPx, cachedThumbPath)
                ?: thumbnailCache.peekMemory(remote, entry, targetThumbPx, null))
                ?.let { ThumbnailLoadState.Loaded(it) }
                ?: ThumbnailLoadState.Loading
        } else {
            ThumbnailLoadState.Fallback
        },
        key1 = remote,
        key2 = "${entry.path}|${entry.modTimeMillis}|${entry.size}|${if (isVideo) cachedThumbPath.orEmpty() else ""}",
        key3 = targetThumbPx
    ) {
        if (!canLoadThumb) {
            value = ThumbnailLoadState.Fallback
            return@produceState
        }
        // Never overwrite or reload an already-rendered image tile in the grid view (prevents blink when `.img` finishes caching).
        if (value is ThumbnailLoadState.Loaded) {
            return@produceState
        }
        val memHit = thumbnailCache.peekMemory(remote, entry, targetThumbPx, cachedThumbPath)
            ?: thumbnailCache.peekMemory(remote, entry, targetThumbPx, null)
        if (memHit != null) {
            value = ThumbnailLoadState.Loaded(memHit)
            return@produceState
        }
        value = ThumbnailLoadState.Loading
        val loaded = thumbnailCache.loadThumbnail(remote, entry, targetThumbPx, cachedThumbPath)
        value = if (loaded != null) ThumbnailLoadState.Loaded(loaded) else ThumbnailLoadState.Fallback
    }

    val tileShape = if (gridConfig.spacingDp == 0) RoundedCornerShape(0.dp) else RoundedCornerShape(10.dp)
    val tileContainerColor = when {
        entry.isDir -> MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.55f)
        isVideo -> MaterialTheme.colorScheme.secondaryContainer.copy(alpha = 0.65f)
        entry.mimeType.startsWith("audio/") -> MaterialTheme.colorScheme.tertiaryContainer.copy(alpha = 0.65f)
        else -> MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.65f)
    }
    val iconTint = when {
        entry.isDir -> MaterialTheme.colorScheme.primary
        isVideo -> MaterialTheme.colorScheme.onSecondaryContainer
        entry.mimeType.startsWith("audio/") -> MaterialTheme.colorScheme.onTertiaryContainer
        else -> MaterialTheme.colorScheme.onSurfaceVariant
    }
    val iconSize = when {
        gridConfig.columns <= 2 -> 52.dp
        gridConfig.columns == 3 -> 42.dp
        gridConfig.columns == 4 -> 34.dp
        else -> 26.dp
    }

    // Preserve the full image's natural aspect ratio (uncropped) once loaded; use 1:1 for icons/loading placeholders.
    val mediaAspectRatio = when (val s = thumbState) {
        is ThumbnailLoadState.Loaded -> {
            val w = s.bitmap.width.coerceAtLeast(1).toFloat()
            val h = s.bitmap.height.coerceAtLeast(1).toFloat()
            (w / h).coerceIn(0.25f, 4.0f)
        }
        else -> 1f
    }

    Card(
        shape = tileShape,
        border = if (isSelected) BorderStroke(2.dp, MaterialTheme.colorScheme.primary) else null,
        colors = CardDefaults.cardColors(
            containerColor = if (isSelected) {
                MaterialTheme.colorScheme.primaryContainer.copy(alpha = 0.45f)
            } else {
                MaterialTheme.colorScheme.surfaceContainerLow
            }
        ),
        modifier = Modifier
            .fillMaxWidth()
            .combinedClickable(
                onClick = {
                    if (inSelectionMode) {
                        controller.toggleSelection(entry)
                    } else {
                        controller.openFile(entry)
                    }
                },
                onLongClick = { controller.toggleSelection(entry) }
            )
    ) {
        Column(modifier = Modifier.fillMaxWidth()) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .aspectRatio(mediaAspectRatio)
                    .background(tileContainerColor),
                contentAlignment = Alignment.Center
            ) {
                when (val s = thumbState) {
                    is ThumbnailLoadState.Loaded -> {
                        Image(
                            bitmap = s.bitmap.asImageBitmap(),
                            contentDescription = entry.name,
                            contentScale = ContentScale.FillWidth,
                            modifier = Modifier.fillMaxSize()
                        )
                        if (isVideo) {
                            Surface(
                                shape = CircleShape,
                                color = Color.Black.copy(alpha = 0.55f),
                                modifier = Modifier.size(if (gridConfig.columns >= 4) 26.dp else 34.dp)
                            ) {
                                Box(contentAlignment = Alignment.Center) {
                                    Icon(
                                        imageVector = Icons.Default.PlayArrow,
                                        contentDescription = "Video",
                                        tint = Color.White,
                                        modifier = Modifier.size(if (gridConfig.columns >= 4) 15.dp else 20.dp)
                                    )
                                }
                            }
                        }
                    }
                    ThumbnailLoadState.Loading -> {
                        Icon(
                            imageVector = if (isVideo) Icons.Default.VideoFile else Icons.Default.Image,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.35f),
                            modifier = Modifier.size(iconSize)
                        )
                        if (gridConfig.columns <= 4) {
                            CircularProgressIndicator(
                                strokeWidth = 2.dp,
                                modifier = Modifier.size(20.dp)
                            )
                        }
                    }
                    ThumbnailLoadState.Fallback -> {
                        Column(
                            horizontalAlignment = Alignment.CenterHorizontally,
                            verticalArrangement = Arrangement.Center,
                            modifier = Modifier.padding(6.dp)
                        ) {
                            Icon(
                                imageVector = fileIconFor(entry),
                                contentDescription = null,
                                tint = iconTint,
                                modifier = Modifier.size(iconSize)
                            )
                            if (!entry.isDir && gridConfig.columns <= 4) {
                                val ext = entry.name.substringAfterLast('.', "").uppercase().take(5)
                                if (ext.isNotEmpty() && ext != entry.name.uppercase()) {
                                    Spacer(Modifier.height(4.dp))
                                    Surface(
                                        shape = RoundedCornerShape(4.dp),
                                        color = MaterialTheme.colorScheme.surface.copy(alpha = 0.8f)
                                    ) {
                                        Text(
                                            text = ext,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            modifier = Modifier.padding(horizontal = 5.dp, vertical = 1.dp)
                                        )
                                    }
                                }
                            }
                        }
                    }
                }

                // Selected scrim + check badge
                if (isSelected) {
                    Box(
                        modifier = Modifier
                            .fillMaxSize()
                            .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.22f))
                    )
                    Surface(
                        shape = CircleShape,
                        color = MaterialTheme.colorScheme.surface,
                        modifier = Modifier
                            .align(Alignment.TopStart)
                            .padding(6.dp)
                    ) {
                        Icon(
                            imageVector = Icons.Default.CheckCircle,
                            contentDescription = "Selected",
                            tint = MaterialTheme.colorScheme.primary,
                            modifier = Modifier
                                .padding(1.dp)
                                .size(20.dp)
                        )
                    }
                }

                // Compact per-tile overflow action button (hidden on dense 5-6 col photo walls or during selection to prevent overlap)
                if (!inSelectionMode && gridConfig.columns <= 4) {
                    Box(
                        modifier = Modifier
                            .align(Alignment.TopEnd)
                            .padding(4.dp)
                    ) {
                        Surface(
                            shape = CircleShape,
                            color = Color.Black.copy(alpha = if (thumbState is ThumbnailLoadState.Loaded) 0.45f else 0.16f),
                            modifier = Modifier
                                .size(24.dp)
                                .clip(CircleShape)
                                .clickable { showMenu = true }
                        ) {
                            Box(contentAlignment = Alignment.Center) {
                                Icon(
                                    imageVector = Icons.Default.MoreVert,
                                    contentDescription = "Actions",
                                    tint = if (thumbState is ThumbnailLoadState.Loaded) Color.White else MaterialTheme.colorScheme.onSurface,
                                    modifier = Modifier.size(15.dp)
                                )
                            }
                        }
                        FileEntryActionsDropdown(
                            expanded = showMenu,
                            entry = entry,
                            hasCachedVersion = hasCachedVersion,
                            controller = controller,
                            onDismiss = { showMenu = false },
                            onRename = onRename,
                            onDelete = onDelete,
                            onDownload = onDownload
                        )
                    }
                }

                // Keep folders identifiable even when file labels are toggled off
                if (!gridConfig.showLabels && entry.isDir) {
                    Box(
                        modifier = Modifier
                            .align(Alignment.BottomCenter)
                            .fillMaxWidth()
                            .background(Color.Black.copy(alpha = 0.55f))
                            .padding(horizontal = 6.dp, vertical = 3.dp)
                    ) {
                        Text(
                            text = entry.name,
                            color = Color.White,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.labelSmall
                        )
                    }
                }
            }

            if (gridConfig.showLabels) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(
                            horizontal = if (gridConfig.columns >= 5) 4.dp else 6.dp,
                            vertical = if (gridConfig.columns >= 5) 3.dp else 5.dp
                        )
                ) {
                    Text(
                        text = entry.name,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        style = if (gridConfig.columns >= 4) {
                            MaterialTheme.typography.labelSmall
                        } else {
                            MaterialTheme.typography.bodySmall
                        },
                        fontWeight = if (entry.isDir) FontWeight.Medium else FontWeight.Normal
                    )
                    if (gridConfig.columns <= 3) {
                        Text(
                            text = if (entry.isDir) "Folder" else RcloneConfigHelper.formatBytes(entry.size),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun GridConfigDialog(
    initialConfig: GridViewConfig,
    initialFullScreen: Boolean,
    isEntering: Boolean,
    onDismiss: () -> Unit,
    onConfirm: (GridViewConfig, Boolean) -> Unit
) {
    var columns by remember(initialConfig) { mutableIntStateOf(initialConfig.columns) }
    var spacingDp by remember(initialConfig) { mutableIntStateOf(initialConfig.spacingDp) }
    var showLabels by remember(initialConfig) { mutableStateOf(initialConfig.showLabels) }
    var fullScreen by remember(initialFullScreen) { mutableStateOf(initialFullScreen) }

    val columnChoices = (GridViewConfig.MIN_COLUMNS..GridViewConfig.MAX_COLUMNS).toList()
    val spacingPresets = listOf(0, 4, 8, 12, 16)

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (isEntering) "Grid View Options" else "Adjust Grid Layout") },
        text = {
            Column(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                GridLayoutPreview(columns = columns, spacingDp = spacingDp)

                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        text = "Images / icons side by side: $columns",
                        style = MaterialTheme.typography.labelLarge,
                        fontWeight = FontWeight.Medium
                    )
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        columnChoices.forEach { count ->
                            FilterChip(
                                selected = columns == count,
                                onClick = { columns = count },
                                label = { Text("$count") }
                            )
                        }
                    }
                }

                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        text = "Margin between items: $spacingDp dp",
                        style = MaterialTheme.typography.labelLarge,
                        fontWeight = FontWeight.Medium
                    )
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        spacingPresets.forEach { preset ->
                            FilterChip(
                                selected = spacingDp == preset,
                                onClick = { spacingDp = preset },
                                label = { Text(if (preset == 0) "None" else "${preset}dp") }
                            )
                        }
                    }
                    Slider(
                        value = spacingDp.toFloat(),
                        onValueChange = { spacingDp = it.roundToInt() },
                        valueRange = GridViewConfig.MIN_SPACING_DP.toFloat()..GridViewConfig.MAX_SPACING_DP.toFloat(),
                        steps = GridViewConfig.MAX_SPACING_DP - GridViewConfig.MIN_SPACING_DP - 1
                    )
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text("Show file names", style = MaterialTheme.typography.bodyMedium)
                        Text(
                            "Display names beneath grid tiles",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Switch(
                        checked = showLabels,
                        onCheckedChange = { showLabels = it }
                    )
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text("Full screen mode", style = MaterialTheme.typography.bodyMedium)
                        Text(
                            "Hide top, bottom, and system bars for edge-to-edge viewing",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Switch(
                        checked = fullScreen,
                        onCheckedChange = { fullScreen = it }
                    )
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    onConfirm(
                        GridViewConfig(
                            columns = columns,
                            spacingDp = spacingDp,
                            showLabels = showLabels
                        ).normalized(),
                        fullScreen
                    )
                }
            ) {
                Text(if (isEntering) "Open Grid View" else "Apply")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        }
    )
}

@Composable
private fun GridLayoutPreview(columns: Int, spacingDp: Int) {
    val scaledGap = (spacingDp / 2f).dp
    val corner = if (spacingDp == 0) 0.dp else 4.dp
    Surface(
        shape = RoundedCornerShape(10.dp),
        color = MaterialTheme.colorScheme.surfaceVariant.copy(alpha = 0.5f),
        modifier = Modifier.fillMaxWidth()
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(8.dp),
            horizontalArrangement = Arrangement.spacedBy(scaledGap)
        ) {
            repeat(columns) { colIdx ->
                val topHeight = if (colIdx % 2 == 0) 32.dp else 20.dp
                val bottomHeight = if (colIdx % 2 == 0) 20.dp else 32.dp
                Column(
                    modifier = Modifier.weight(1f),
                    verticalArrangement = Arrangement.spacedBy(scaledGap)
                ) {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(topHeight)
                            .clip(RoundedCornerShape(corner))
                            .background(MaterialTheme.colorScheme.primary.copy(alpha = 0.48f))
                    )
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(bottomHeight)
                            .clip(RoundedCornerShape(corner))
                            .background(MaterialTheme.colorScheme.secondary.copy(alpha = 0.45f))
                    )
                }
            }
        }
    }
}

private fun fileIconFor(entry: FileEntry) = when {
    entry.isDir -> Icons.Default.Folder
    entry.mimeType.startsWith("video/") -> Icons.Default.VideoFile
    entry.mimeType.startsWith("audio/") -> Icons.Default.AudioFile
    RcloneConfigHelper.isImageEntry(entry) -> Icons.Default.Image
    entry.mimeType.startsWith("text/") || entry.mimeType == "application/json" -> Icons.Default.Description
    else -> Icons.AutoMirrored.Filled.InsertDriveFile
}
