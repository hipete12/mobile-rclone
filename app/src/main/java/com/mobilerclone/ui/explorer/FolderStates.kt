package com.mobilerclone.ui.explorer

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.FileUpload
import androidx.compose.material.icons.outlined.FilterAlt
import androidx.compose.material.icons.outlined.FolderCopy
import androidx.compose.material.icons.outlined.FolderOff
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.SearchOff
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.components.EmptyState

/** First load of a folder, when there is nothing to show yet. */
@Composable
internal fun LoadingFolder(text: String = "Loading folder…") {
    Column(
        Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.spacedBy(16.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally
    ) {
        CircularProgressIndicator(Modifier.size(32.dp), strokeWidth = 3.dp)
        Text(text, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

/** Thin line over the top edge of a list that stays visible while it is loaded again. */
@Composable
internal fun LoadingBar() = LinearProgressIndicator(Modifier.fillMaxWidth().height(3.dp), trackColor = Color.Transparent)

@Composable
internal fun EmptyFolder(onUpload: () -> Unit) = EmptyState(
    Icons.Outlined.FolderOpen,
    "This folder is empty",
    "Upload files, or paste items you copied or cut elsewhere.",
    actionLabel = "Upload files…",
    actionIcon = Icons.Outlined.FileUpload,
    onAction = onUpload
)

@Composable
internal fun NoMatches(query: String, onClear: () -> Unit) = EmptyState(
    Icons.Outlined.SearchOff,
    "No matching files",
    "No name in this folder contains “${query.trim()}”.",
    actionLabel = "Clear filter",
    onAction = onClear
)

@Composable
internal fun NoTaggedFiles(inSubfolders: Boolean, onClear: () -> Unit) = EmptyState(
    Icons.Outlined.FilterAlt,
    "No matching files",
    if (inSubfolders) "No picture or video in this folder and the folders below it has these tags." else "No file here has these tags.",
    actionLabel = if (inSubfolders) "Show this folder" else "Show all files",
    onAction = onClear
)

@Composable
internal fun NoPictures(onClose: () -> Unit) = EmptyState(
    Icons.Outlined.FolderCopy,
    "No pictures or videos",
    "There are none in this folder and the folders below it.",
    actionLabel = "Show this folder",
    onAction = onClose
)

@Composable
internal fun FolderError(message: String, onRetry: () -> Unit) = EmptyState(
    Icons.Outlined.ErrorOutline,
    "Cannot open this folder",
    message,
    actionLabel = "Try again",
    actionIcon = Icons.Outlined.Refresh,
    onAction = onRetry
)

@Composable
internal fun PermissionNeeded(onRequest: () -> Unit) = EmptyState(
    Icons.Outlined.FolderOff,
    "Storage access needed",
    "Allow access to browse and move files on this device.",
    actionLabel = "Allow access",
    onAction = onRequest
)

/**
 * Why the open folder could not be listed, or null. The message itself disappears with the snackbar, so
 * it is kept here until the next attempt. An error after a successful listing is not about the folder.
 */
@Composable
internal fun rememberLoadError(state: MainUiState): String? {
    var error by remember { mutableStateOf(state.errorMessage.takeIf { !state.isLoadingFiles && state.entries.isEmpty() }) }
    var wasLoading by remember { mutableStateOf(state.isLoadingFiles) }
    var listed by remember { mutableStateOf<Pair<String, String>?>(null) }
    LaunchedEffect(state.isLoadingFiles) {
        if (state.isLoadingFiles) {
            error = null
        } else if (wasLoading) {
            error = state.errorMessage
            if (state.errorMessage == null) listed = state.currentRemote to state.currentPath
        }
        wasLoading = state.isLoadingFiles
    }
    return error?.takeIf { state.entries.isEmpty() || listed != state.currentRemote to state.currentPath }
}
