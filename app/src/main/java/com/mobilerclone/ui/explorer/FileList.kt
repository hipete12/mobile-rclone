package com.mobilerclone.ui.explorer

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.ui.ImageThumbnailCache
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppMenu
import com.mobilerclone.ui.components.ListRow
import com.mobilerclone.ui.theme.tabular

/** The folder as rows below [header], which scrolls with them. [bottomPadding] keeps the last row clear of the floating button. */
@Composable
internal fun FileList(
    state: MainUiState,
    entries: List<FileEntry>,
    scroll: FolderScroll,
    thumbnailCache: ImageThumbnailCache,
    controller: MainController,
    actions: FileActions,
    bottomPadding: Dp,
    header: @Composable () -> Unit
) {
    val columns = LocalConfiguration.current.screenWidthDp >= 840
    // Before it is drawn for the first time. The header is the first item.
    DisposableEffect(scroll) {
        scroll.showViewedInList(entries, first = 1)
        onDispose {}
    }
    val keys = remember(entries) { uniqueKeys(entries) }
    LazyColumn(Modifier.fillMaxSize(), scroll.list, contentPadding = PaddingValues(bottom = bottomPadding)) {
        // Always there, even without banners: a new one then appears in view instead of above the first row.
        item(key = "header", contentType = "header") { Column(Modifier.heightIn(min = 1.dp)) { header() } }
        itemsIndexed(
            items = entries,
            key = { i, _ -> "${state.currentRemote}:${keys[i]}" },
            contentType = { _, it -> if (it.isDir) "dir" else "file" }
        ) { _, entry ->
            FileRow(state, entry, columns, thumbnailCache, controller, actions)
        }
    }
}

@Composable
private fun FileRow(
    state: MainUiState,
    entry: FileEntry,
    columns: Boolean,
    thumbnailCache: ImageThumbnailCache,
    controller: MainController,
    actions: FileActions
) {
    val selected = entry.path in state.selectedPaths
    val cached = hasCachedVersion(state.manifestOf(entry), entry)
    val tags = if (entry.isDir) emptyList() else state.tags.otherTags(entry)
    val date = entryDate(entry)
    var menu by remember { mutableStateOf(false) }
    val density = LocalDensity.current

    ListRow(
        headline = entry.name,
        headlineMaxLines = if (density.fontScale >= 1.2f) 2 else 1,
        supporting = when {
            columns -> (listOfNotNull(if (cached) "Cached copy" else null) + tags).joinToString(", ")
            else -> (listOfNotNull(entrySize(entry), date.ifEmpty { null }, if (cached) "cached" else null) + tags).joinToString(", ")
        },
        supportingStyle = MaterialTheme.typography.bodySmall.tabular(),
        selected = selected,
        onClick = {
            if (state.selectedPaths.isNotEmpty()) controller.toggleSelection(entry) else controller.openFile(entry)
        },
        onLongClick = { controller.toggleSelection(entry) },
        leading = {
            EntryTile(entry, selected, thumbnailCache, state.currentRemote, state.thumbPath(entry))
        },
        trailing = {
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (columns) {
                    ValueColumn(entrySize(entry), with(density) { 80.sp.toDp() })
                    ValueColumn(date, with(density) { 120.sp.toDp() })
                }
                if (!entry.isDir) {
                    val isFavorite = state.tags.isFavorite(entry)
                    if (state.selectedPaths.isEmpty()) {
                        FavoriteButton(isFavorite) { controller.tagging.toggleFavorite(entry) }
                    } else if (isFavorite) {
                        FavoriteMark()
                    }
                }
                Box {
                    AppIconButton(Icons.Outlined.MoreVert, "Actions", { menu = true })
                    AppMenu(expanded = menu, onDismissRequest = { menu = false }) {
                        FileMenuItems(entry, cached, controller, actions) { menu = false }
                    }
                }
            }
        }
    )
}

@Composable
private fun ValueColumn(text: String, width: Dp) = Text(
    text,
    style = MaterialTheme.typography.bodyMedium.tabular(),
    color = MaterialTheme.colorScheme.onSurfaceVariant,
    textAlign = TextAlign.End,
    maxLines = 1,
    modifier = Modifier.width(width)
)
