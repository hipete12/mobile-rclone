package com.mobilerclone.ui.explorer

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material3.Checkbox
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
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
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.tags.isTagsFile
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.DialogAction
import com.mobilerclone.ui.components.EmptyState
import com.mobilerclone.ui.components.FullScreenDialog
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.IconTile
import com.mobilerclone.ui.components.entryIcon
import com.mobilerclone.ui.theme.Dimens

/** Browses the device storage and uploads the ticked files and folders, also from several folders. */
@Composable
internal fun DeviceUploadDialog(
    controller: MainController,
    destination: String,
    needsStoragePermission: Boolean,
    onRequestStoragePermission: () -> Unit,
    onDismiss: () -> Unit,
    onUpload: (List<FileEntry>) -> Unit
) {
    var localPath by remember { mutableStateOf("") }
    var entries by remember { mutableStateOf<List<FileEntry>>(emptyList()) }
    var isLoading by remember { mutableStateOf(true) }
    var loadError by remember { mutableStateOf<String?>(null) }
    var picked by remember { mutableStateOf<Map<String, FileEntry>>(emptyMap()) }

    LaunchedEffect(localPath) {
        isLoading = true
        loadError = null
        runCatching { controller.backend.list("local", localPath) }
            .onSuccess { list ->
                // Their tags go along without being ticked.
                entries = list.filterNot(::isTagsFile)
                isLoading = false
            }
            .onFailure { err ->
                entries = emptyList()
                loadError = err.message ?: "Unable to read local storage"
                isLoading = false
            }
    }

    val allPicked = entries.isNotEmpty() && entries.all { it.path in picked }

    FullScreenDialog(
        title = "Upload from this device",
        subtitle = "To $destination",
        onDismissRequest = onDismiss,
        confirmLabel = if (picked.isEmpty()) "Upload" else "Upload ${counted(picked.size, "item")}",
        confirmEnabled = picked.isNotEmpty(),
        onConfirm = { onUpload(picked.values.toList()) },
        extraAction = if (picked.isEmpty()) null else DialogAction("Clear", { picked = emptyMap() }),
        scrollable = false
    ) {
        if (needsStoragePermission) {
            PermissionBanner(onRequestStoragePermission, PaddingValues(start = Dimens.gutter, end = Dimens.gutter, top = 8.dp))
        }
        Row(
            Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(
                start = if (localPath.isEmpty()) Dimens.gutter else Dimens.gutterForIconButton, end = 4.dp
            ),
            verticalAlignment = Alignment.CenterVertically
        ) {
            if (localPath.isEmpty()) {
                Icon(AppIcons.Device, null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
            } else {
                AppIconButton(Icons.AutoMirrored.Outlined.ArrowBack, "Up", { localPath = RcloneConfigHelper.parentPath(localPath) })
            }
            Column(Modifier.weight(1f).padding(start = if (localPath.isEmpty()) 16.dp else 4.dp, end = 8.dp)) {
                Text(
                    if (localPath.isEmpty()) "This device" else localPath.substringAfterLast('/'),
                    style = MaterialTheme.typography.titleSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                val parent = RcloneConfigHelper.parentPath(localPath)
                if (parent.isNotEmpty()) {
                    Text(
                        "in $parent",
                        style = MaterialTheme.typography.labelMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
            GhostButton(
                if (allPicked) "Deselect all" else "Select all",
                {
                    picked = LinkedHashMap(picked).apply {
                        entries.forEach { if (allPicked) remove(it.path) else put(it.path, it) }
                    }
                },
                enabled = entries.isNotEmpty()
            )
        }
        HorizontalDivider()
        Box(Modifier.weight(1f).fillMaxWidth()) {
            when {
                loadError != null -> EmptyState(Icons.Outlined.ErrorOutline, "Cannot open this folder", loadError.orEmpty())
                isLoading && entries.isEmpty() -> LoadingFolder()
                entries.isEmpty() -> EmptyState(Icons.Outlined.FolderOpen, "This folder is empty", "There is nothing to upload here.")
                else -> LazyColumn(Modifier.fillMaxSize()) {
                    items(entries, key = { it.path }) { entry ->
                        val toggle = { on: Boolean ->
                            picked = LinkedHashMap(picked).apply { if (on) put(entry.path, entry) else remove(entry.path) }
                        }
                        UploadRow(
                            entry = entry,
                            checked = entry.path in picked,
                            onCheckedChange = toggle,
                            onClick = { if (entry.isDir) localPath = entry.path else toggle(entry.path !in picked) }
                        )
                    }
                }
            }
            if (isLoading && entries.isNotEmpty()) LoadingBar()
        }
    }
}

@Composable
private fun UploadRow(entry: FileEntry, checked: Boolean, onCheckedChange: (Boolean) -> Unit, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    Row(
        Modifier
            .fillMaxWidth()
            .clickable(onClickLabel = if (entry.isDir) "Open folder" else null, onClick = onClick)
            .heightIn(min = 60.dp)
            // The 20dp box of the 48dp check box sits on the gutter.
            .padding(start = 2.dp, end = Dimens.gutter),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Checkbox(checked, onCheckedChange, Modifier.semantics { contentDescription = "Select ${entry.name}" })
        IconTile(entryIcon(entry))
        Column(Modifier.weight(1f).padding(start = 16.dp)) {
            Text(
                entry.name,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
            Text(entrySize(entry), style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
        }
        if (entry.isDir) Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, tint = scheme.onSurfaceVariant)
    }
}
