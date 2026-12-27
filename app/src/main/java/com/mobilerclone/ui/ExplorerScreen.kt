package com.mobilerclone.ui

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.InsertDriveFile
import androidx.compose.material.icons.automirrored.filled.NoteAdd
import androidx.compose.material.icons.automirrored.filled.Sort
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.AudioFile
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.ContentCut
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.CreateNewFolder
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Description
import androidx.compose.material.icons.filled.DriveFileRenameOutline
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Image
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.PhoneAndroid
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.SelectAll
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.filled.UploadFile
import androidx.compose.material.icons.filled.VideoFile
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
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
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.ClipboardMode
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.OpenStrategy
import com.mobilerclone.rclone.RcloneConfigHelper

@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
fun ExplorerScreen(
    state: MainUiState,
    controller: MainController,
    needsStoragePermission: Boolean,
    onRequestStoragePermission: () -> Unit,
    onPickUploadFile: () -> Unit
) {
    var showNewFolderDialog by remember { mutableStateOf(false) }
    var showNewFileDialog by remember { mutableStateOf(false) }
    var renameTarget by remember { mutableStateOf<FileEntry?>(null) }
    var deleteTargets by remember { mutableStateOf<List<FileEntry>?>(null) }
    var showFabMenu by remember { mutableStateOf(false) }
    var showSortMenu by remember { mutableStateOf(false) }
    var showSearch by remember { mutableStateOf(false) }

    val inSelectionMode = state.selectedPaths.isNotEmpty()

    Scaffold(
        topBar = {
            if (inSelectionMode) {
                TopAppBar(
                    navigationIcon = {
                        IconButton(onClick = { controller.clearSelection() }) {
                            Icon(Icons.Default.Close, contentDescription = "Clear selection")
                        }
                    },
                    title = { Text("${state.selectedPaths.size} selected") },
                    actions = {
                        IconButton(onClick = { controller.selectAllVisible() }) {
                            Icon(Icons.Default.SelectAll, contentDescription = "Select all")
                        }
                        IconButton(onClick = { controller.copySelectionToClipboard(ClipboardMode.COPY) }) {
                            Icon(Icons.Default.ContentCopy, contentDescription = "Copy")
                        }
                        IconButton(onClick = { controller.copySelectionToClipboard(ClipboardMode.CUT) }) {
                            Icon(Icons.Default.ContentCut, contentDescription = "Cut")
                        }
                        IconButton(onClick = {
                            deleteTargets = state.entries.filter { it.path in state.selectedPaths }
                        }) {
                            Icon(Icons.Default.Delete, contentDescription = "Delete")
                        }
                    }
                )
            } else {
                TopAppBar(
                    navigationIcon = {
                        if (state.currentPath.isNotEmpty()) {
                            IconButton(onClick = { controller.navigateUp() }) {
                                Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Up")
                            }
                        }
                    },
                    title = {
                        Column {
                            Text(
                                text = state.currentRemote,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.SemiBold
                            )
                            Text(
                                text = if (state.currentPath.isEmpty()) "/" else "/${state.currentPath}",
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                    },
                    actions = {
                        IconButton(onClick = {
                            showSearch = !showSearch
                            if (!showSearch) controller.setSearchQuery("")
                        }) {
                            Icon(Icons.Default.Search, contentDescription = "Search")
                        }
                        Box {
                            IconButton(onClick = { showSortMenu = true }) {
                                Icon(Icons.AutoMirrored.Filled.Sort, contentDescription = "Sort")
                            }
                            DropdownMenu(expanded = showSortMenu, onDismissRequest = { showSortMenu = false }) {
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
                        IconButton(onClick = { controller.refreshCurrentDirectory() }) {
                            Icon(Icons.Default.Refresh, contentDescription = "Refresh")
                        }
                    }
                )
            }
        },
        floatingActionButton = {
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
                    DropdownMenuItem(
                        leadingIcon = { Icon(Icons.Default.UploadFile, null) },
                        text = { Text("Upload File Here") },
                        onClick = {
                            showFabMenu = false
                            onPickUploadFile()
                        }
                    )
                }
            }
        }
    ) { innerPadding ->
        Column(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
        ) {
            // Remote quick switcher chips
            LazyRow(
                contentPadding = PaddingValues(horizontal = 12.dp, vertical = 6.dp),
                horizontalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                items(state.remotes, key = { it.name }) { remote ->
                    FilterChip(
                        selected = remote.name == state.currentRemote,
                        onClick = { controller.openRemote(remote.name, "") },
                        label = { Text(remote.name) },
                        leadingIcon = {
                            when {
                                remote.isDefaultLocal -> Icon(Icons.Default.PhoneAndroid, null, Modifier.size(16.dp))
                                remote.isCrypt -> Icon(Icons.Default.Lock, null, Modifier.size(16.dp))
                            }
                        }
                    )
                }
            }

            // Clickable breadcrumb bar
            val crumbs = remember(state.currentRemote, state.currentPath) {
                RcloneConfigHelper.breadcrumbs(state.currentRemote, state.currentPath)
            }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 12.dp, vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                crumbs.forEachIndexed { idx, (label, path) ->
                    if (idx > 0) {
                        Text(
                            text = " / ",
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            style = MaterialTheme.typography.bodySmall
                        )
                    }
                    TextButton(
                        onClick = { controller.navigateToPath(path) },
                        contentPadding = PaddingValues(horizontal = 6.dp, vertical = 2.dp)
                    ) {
                        Text(
                            text = label,
                            style = MaterialTheme.typography.labelLarge,
                            fontWeight = if (idx == crumbs.lastIndex) FontWeight.Bold else FontWeight.Normal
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
                        .padding(horizontal = 12.dp, vertical = 4.dp),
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
                        .padding(horizontal = 12.dp, vertical = 6.dp),
                    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer)
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(12.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text("All Files Access Needed", fontWeight = FontWeight.SemiBold)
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
                        .padding(horizontal = 12.dp, vertical = 4.dp),
                    shape = MaterialTheme.shapes.medium
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 12.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Icon(Icons.Default.PlayArrow, null, tint = MaterialTheme.colorScheme.onSecondaryContainer)
                        Spacer(Modifier.width(8.dp))
                        Text(
                            text = "Streaming: ${stream.fileName}",
                            modifier = Modifier.weight(1f),
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            style = MaterialTheme.typography.bodyMedium
                        )
                        IconButton(onClick = { controller.stopActiveStream() }) {
                            Icon(Icons.Default.Stop, contentDescription = "Stop stream")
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
                        .padding(horizontal = 12.dp, vertical = 4.dp),
                    shape = MaterialTheme.shapes.medium
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 12.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Icon(Icons.Default.ContentPaste, null)
                        Spacer(Modifier.width(8.dp))
                        Text(
                            text = "${cb.items.size} item(s) to ${if (cb.mode == ClipboardMode.COPY) "copy" else "move"}",
                            modifier = Modifier.weight(1f),
                            style = MaterialTheme.typography.bodyMedium
                        )
                        AssistChip(
                            onClick = { controller.pasteClipboardHere() },
                            label = { Text("Paste here") }
                        )
                        IconButton(onClick = { controller.clearClipboard() }) {
                            Icon(Icons.Default.Close, contentDescription = "Clear clipboard")
                        }
                    }
                }
            }

            if (state.isLoadingFiles) {
                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
            }

            val visible = state.visibleEntries
            if (!state.isLoadingFiles && visible.isEmpty()) {
                Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    Text(
                        text = if (state.searchQuery.isNotBlank()) "No matching files" else "Folder is empty",
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            } else {
                LazyColumn(modifier = Modifier.fillMaxSize()) {
                    items(visible, key = { "${state.currentRemote}:${it.path}" }) { entry ->
                        val isSelected = entry.path in state.selectedPaths
                        var showMenu by remember { mutableStateOf(false) }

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
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            },
                            supportingContent = {
                                Text(
                                    text = if (entry.isDir) "Folder" else "${RcloneConfigHelper.formatBytes(entry.size)} • ${entry.mimeType}",
                                    style = MaterialTheme.typography.bodySmall,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            },
                            trailingContent = {
                                Box {
                                    IconButton(onClick = { showMenu = true }) {
                                        Icon(Icons.Default.MoreVert, contentDescription = "Actions")
                                    }
                                    DropdownMenu(expanded = showMenu, onDismissRequest = { showMenu = false }) {
                                        if (!entry.isDir) {
                                            DropdownMenuItem(
                                                text = { Text("Stream via HTTP (VLC / Player)") },
                                                onClick = {
                                                    showMenu = false
                                                    controller.openFile(entry, OpenStrategy.HTTP_STREAM)
                                                }
                                            )
                                            DropdownMenuItem(
                                                text = { Text("Open via Seekable Content Proxy") },
                                                onClick = {
                                                    showMenu = false
                                                    controller.openFile(entry, OpenStrategy.PROXY_CONTENT_URI)
                                                }
                                            )
                                            DropdownMenuItem(
                                                text = { Text("Download & Open with App") },
                                                onClick = {
                                                    showMenu = false
                                                    controller.openFile(entry, OpenStrategy.DOWNLOAD_CACHE)
                                                }
                                            )
                                            DropdownMenuItem(
                                                text = { Text("Edit as Text / Note") },
                                                onClick = {
                                                    showMenu = false
                                                    controller.openFile(entry, OpenStrategy.IN_APP_TEXT_EDITOR)
                                                }
                                            )
                                            HorizontalDivider()
                                        }
                                        DropdownMenuItem(
                                            leadingIcon = { Icon(Icons.Default.ContentCopy, null) },
                                            text = { Text("Copy") },
                                            onClick = {
                                                showMenu = false
                                                controller.copySelectionToClipboard(ClipboardMode.COPY, entry)
                                            }
                                        )
                                        DropdownMenuItem(
                                            leadingIcon = { Icon(Icons.Default.ContentCut, null) },
                                            text = { Text("Cut / Move") },
                                            onClick = {
                                                showMenu = false
                                                controller.copySelectionToClipboard(ClipboardMode.CUT, entry)
                                            }
                                        )
                                        DropdownMenuItem(
                                            leadingIcon = { Icon(Icons.Default.DriveFileRenameOutline, null) },
                                            text = { Text("Rename") },
                                            onClick = {
                                                showMenu = false
                                                renameTarget = entry
                                            }
                                        )
                                        DropdownMenuItem(
                                            leadingIcon = { Icon(Icons.Default.Delete, null) },
                                            text = { Text("Delete") },
                                            onClick = {
                                                showMenu = false
                                                deleteTargets = listOf(entry)
                                            }
                                        )
                                    }
                                }
                            }
                        )
                        HorizontalDivider(thickness = 0.5.dp, color = MaterialTheme.colorScheme.surfaceVariant)
                    }
                    item { Spacer(Modifier.height(80.dp)) }
                }
            }
        }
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

private fun fileIconFor(entry: FileEntry) = when {
    entry.isDir -> Icons.Default.Folder
    entry.mimeType.startsWith("video/") -> Icons.Default.VideoFile
    entry.mimeType.startsWith("audio/") -> Icons.Default.AudioFile
    entry.mimeType.startsWith("image/") -> Icons.Default.Image
    entry.mimeType.startsWith("text/") || entry.mimeType == "application/json" -> Icons.Default.Description
    else -> Icons.AutoMirrored.Filled.InsertDriveFile
}
