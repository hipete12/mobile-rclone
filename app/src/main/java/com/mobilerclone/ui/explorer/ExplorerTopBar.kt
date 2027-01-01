package com.mobilerclone.ui.explorer

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.automirrored.outlined.ViewList
import androidx.compose.material.icons.outlined.ArrowDropDown
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.ContentCut
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.FileDownload
import androidx.compose.material.icons.outlined.FilterAlt
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.FolderCopy
import androidx.compose.material.icons.outlined.Fullscreen
import androidx.compose.material.icons.outlined.GridView
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.SelectAll
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.ClipboardMode
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.tags.FAVORITE
import com.mobilerclone.tags.sameTag
import com.mobilerclone.ui.ExplorerViewMode
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.SortOrder
import com.mobilerclone.ui.TagShare
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppMenu
import com.mobilerclone.ui.components.AppMenuItem
import com.mobilerclone.ui.components.AppTextField
import com.mobilerclone.ui.components.AppTopBar
import com.mobilerclone.ui.components.BackButton
import com.mobilerclone.ui.components.BarAction
import com.mobilerclone.ui.components.CloseButton
import com.mobilerclone.ui.components.remoteIcon
import com.mobilerclone.ui.theme.Dimens

/**
 * Storage name (opens the switcher), the actions of the folder and, below them, the path and the name
 * filter. On [wide] windows the path or the filter sits in the bar itself, which saves a row.
 */
@Composable
internal fun ExplorerTopBar(
    state: MainUiState,
    controller: MainController,
    wide: Boolean,
    showSearch: Boolean,
    onToggleSearch: () -> Unit,
    onOpenTagFilter: () -> Unit,
    onOpenGridLayout: () -> Unit,
    onOpenMediaCache: () -> Unit
) {
    val isGrid = state.viewMode == ExplorerViewMode.GRID
    val inFolder = state.currentPath.isNotEmpty()
    val actions = buildList {
        add(BarAction(Icons.Outlined.Search, "Search", onToggleSearch, selected = showSearch))
        if (isGrid) {
            add(BarAction(Icons.AutoMirrored.Outlined.ViewList, "Switch to list view", { controller.exitGridView() }))
        } else {
            add(
                BarAction(
                    Icons.Outlined.GridView, "Open grid view",
                    { controller.enterGridView(state.gridConfig, fullScreen = false) }
                )
            )
        }
        add(BarAction(Icons.Outlined.FilterAlt, "Filter by tags", onOpenTagFilter, selected = state.tags.filter != null))
        if (isGrid) {
            val isOn = state.subfolders != null
            add(BarAction(Icons.Outlined.FolderCopy, "Include subfolders", { controller.showSubfolders(!isOn) }, selected = isOn))
        }
        if (isGrid && wide) add(BarAction(Icons.Outlined.Tune, "Grid layout", onOpenGridLayout))
    }

    Surface(color = MaterialTheme.colorScheme.surface) {
        Column {
            AppTopBar(
                title = state.currentRemote,
                navigationIcon = if (inFolder) {
                    { BackButton({ controller.navigateUp() }, contentDescription = "Up") }
                } else {
                    null
                },
                actions = actions,
                menuContent = { close ->
                    FolderMenu(state, controller, isGrid, wide, onOpenGridLayout, onOpenMediaCache, close)
                },
                titleContent = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        StorageSwitcher(
                            state, controller,
                            if (wide) Modifier.widthIn(max = 240.dp) else Modifier
                        )
                        if (wide && showSearch) {
                            FilterField(state, controller, Modifier.weight(1f).padding(start = 12.dp, end = 8.dp))
                        } else if (wide && inFolder) {
                            PathCrumbs(state, controller, Modifier.weight(1f).padding(start = 8.dp), PaddingValues(end = 8.dp))
                        }
                    }
                }
            )
            if (!wide) {
                if (inFolder) PathRow(state, controller)
                if (showSearch) FilterRow(state, controller)
            }
        }
    }
}

/** Replaces the top bar while entries are selected; the path stays where it was. */
@Composable
internal fun SelectionTopBar(
    state: MainUiState,
    controller: MainController,
    wide: Boolean,
    showPath: Boolean,
    showSearch: Boolean,
    selected: List<FileEntry>,
    onDownload: () -> Unit,
    onTags: () -> Unit,
    onDelete: () -> Unit
) {
    val files = selected.filterNot { it.isDir }
    val tagActions = if (files.isEmpty()) {
        emptyList()
    } else {
        listOf(
            favoriteAction(state.tags.share(files, FAVORITE) == TagShare.ALL) { controller.tagging.toggleFavorite(files) },
            BarAction(TagIcon, "Tags…", onTags)
        )
    }
    Surface(color = MaterialTheme.colorScheme.surface) {
        Column {
            AppTopBar(
                title = "${selected.size} selected",
                navigationIcon = { CloseButton({ controller.clearSelection() }, contentDescription = "Clear selection") },
                actions = listOf(
                    BarAction(Icons.Outlined.ContentCopy, "Copy", { controller.copySelectionToClipboard(ClipboardMode.COPY) }),
                    BarAction(Icons.Outlined.Delete, "Delete", onDelete, danger = true)
                ) + tagActions + listOf(
                    BarAction(Icons.Outlined.ContentCut, "Cut", { controller.copySelectionToClipboard(ClipboardMode.CUT) }),
                    BarAction(Icons.Outlined.FileDownload, "Download…", onDownload),
                    BarAction(Icons.Outlined.SelectAll, "Select all", { controller.selectAllVisible() })
                )
            )
            if (!wide && showPath) {
                if (state.currentPath.isNotEmpty()) PathRow(state, controller)
                if (showSearch) FilterRow(state, controller)
            }
        }
    }
}

/** Lets a long name wrap after its separators instead of in the middle of a word. */
private fun breakable(name: String) = name.replace(Regex("[-_.]"), "$0\u200B")

@Composable
private fun StorageSwitcher(state: MainUiState, controller: MainController, modifier: Modifier) {
    var open by remember { mutableStateOf(false) }
    // A name that is too long for one line continues on a second one, in smaller type.
    var long by remember(state.currentRemote) { mutableStateOf(false) }
    Box(modifier) {
        Row(
            modifier = Modifier
                .clip(MaterialTheme.shapes.small)
                .clickable(onClickLabel = "Switch storage") { open = true }
                .heightIn(min = Dimens.touchTarget),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                if (long) breakable(state.currentRemote) else state.currentRemote,
                style = if (long) MaterialTheme.typography.titleSmall else MaterialTheme.typography.titleLarge,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = if (long) 2 else 1,
                onTextLayout = { if (it.hasVisualOverflow) long = true },
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f, fill = false).semantics { heading() }
            )
            Icon(Icons.Outlined.ArrowDropDown, "Switch storage", tint = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        AppMenu(expanded = open, onDismissRequest = { open = false }) {
            state.remotes.forEach { remote ->
                AppMenuItem(
                    text = breakable(remote.name),
                    icon = remoteIcon(remote).icon,
                    selected = remote.name == state.currentRemote,
                    onClick = {
                        open = false
                        controller.openRemote(remote.name, "")
                    }
                )
            }
        }
    }
}

@Composable
private fun ColumnScope.FolderMenu(
    state: MainUiState,
    controller: MainController,
    isGrid: Boolean,
    wide: Boolean,
    onOpenGridLayout: () -> Unit,
    onOpenMediaCache: () -> Unit,
    close: () -> Unit
) {
    if (isGrid) {
        if (!wide) AppMenuItem("Grid layout", { close(); onOpenGridLayout() }, icon = Icons.Outlined.Tune)
        AppMenuItem("Full screen", { close(); controller.setGridFullScreen(true) }, icon = Icons.Outlined.Fullscreen)
    }
    AppMenuItem("Refresh", { close(); controller.refreshCurrentDirectory() }, icon = Icons.Outlined.Refresh)
    AppMenuItem(
        "Media cache",
        { close(); onOpenMediaCache() },
        icon = Icons.Outlined.PhotoLibrary,
        supporting = when {
            state.isOnThisDevice -> "Never on this device"
            !state.mediaCacheConfig.enabled -> "Off"
            state.cachesCurrentFolder -> "On"
            else -> "Not for this folder"
        }
    )
    HorizontalDivider(Modifier.padding(vertical = 4.dp))
    Text(
        "Sort by",
        style = MaterialTheme.typography.labelMedium,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp).semantics { heading() }
    )
    SortOrder.entries.forEach { order ->
        AppMenuItem(
            when (order) {
                SortOrder.NAME_ASC -> "Name (A to Z)"
                SortOrder.NAME_DESC -> "Name (Z to A)"
                SortOrder.SIZE_DESC -> "Largest first"
                SortOrder.MODIFIED_DESC -> "Newest first"
                SortOrder.RANDOM -> "Random"
            },
            { close(); controller.setSortOrder(order) },
            selected = state.sortOrder == order && state.tags.sortBy == null
        )
    }
    state.tags.listed.forEach { tag ->
        AppMenuItem(
            "Tag: ${tagLabel(tag)}",
            { close(); controller.tagging.sortBy(tag) },
            selected = state.tags.sortBy?.let { sameTag(it, tag) } == true
        )
    }
}

@Composable
private fun PathRow(state: MainUiState, controller: MainController) =
    PathCrumbs(state, controller, Modifier.fillMaxWidth().padding(bottom = 4.dp), PaddingValues(start = 6.dp, end = 10.dp))

/** The folders above the open one. Long paths scroll, show their end first and fade out at a cut edge. */
@Composable
private fun PathCrumbs(state: MainUiState, controller: MainController, modifier: Modifier, contentPadding: PaddingValues) {
    val crumbs = remember(state.currentRemote, state.currentPath) {
        RcloneConfigHelper.breadcrumbs(state.currentRemote, state.currentPath)
    }
    val scroll = rememberScrollState()
    LaunchedEffect(state.currentPath, scroll.maxValue) { scroll.scrollTo(scroll.maxValue) }
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier = modifier
            .graphicsLayer { compositingStrategy = CompositingStrategy.Offscreen }
            .drawWithContent {
                drawContent()
                val fade = 40.dp.toPx()
                if (scroll.value > 0) {
                    drawRect(
                        Brush.horizontalGradient(listOf(Color.Transparent, Color.Black), 0f, fade),
                        size = Size(fade, size.height), blendMode = BlendMode.DstIn
                    )
                }
                if (scroll.value < scroll.maxValue) {
                    drawRect(
                        Brush.horizontalGradient(listOf(Color.Black, Color.Transparent), size.width - fade, size.width),
                        topLeft = Offset(size.width - fade, 0f), size = Size(fade, size.height), blendMode = BlendMode.DstIn
                    )
                }
            }
            .horizontalScroll(scroll)
            .padding(contentPadding),
        verticalAlignment = Alignment.CenterVertically
    ) {
        crumbs.forEachIndexed { index, (label, path) ->
            val last = index == crumbs.lastIndex
            val crumb = Modifier.clip(MaterialTheme.shapes.small).clickable { controller.navigateToPath(path) }
            if (index == 0) {
                Box(crumb.size(Dimens.controlHeight), contentAlignment = Alignment.Center) {
                    Icon(Icons.Outlined.Folder, "Top folder of $label", Modifier.size(Dimens.iconSmall), tint = scheme.onSurfaceVariant)
                }
            } else {
                Icon(
                    Icons.AutoMirrored.Outlined.KeyboardArrowRight, null,
                    Modifier.size(16.dp), tint = scheme.onSurfaceVariant
                )
                Box(crumb.heightIn(min = Dimens.controlHeight).padding(horizontal = 6.dp), contentAlignment = Alignment.Center) {
                    Text(
                        label,
                        style = MaterialTheme.typography.labelLarge,
                        color = if (last) scheme.onSurface else scheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.widthIn(max = 220.dp)
                    )
                }
            }
        }
    }
}

@Composable
private fun FilterRow(state: MainUiState, controller: MainController) =
    FilterField(state, controller, Modifier.padding(start = Dimens.gutter, end = Dimens.gutter, bottom = 12.dp))

@Composable
private fun FilterField(state: MainUiState, controller: MainController, modifier: Modifier) {
    AppTextField(
        value = state.searchQuery,
        onValueChange = { controller.setSearchQuery(it) },
        contentDescription = "Filter this folder",
        modifier = modifier,
        placeholder = "Filter this folder",
        leadingIcon = Icons.Outlined.Search,
        trailing = if (state.searchQuery.isNotEmpty()) {
            { AppIconButton(Icons.Outlined.Close, "Clear search", { controller.setSearchQuery("") }) }
        } else {
            null
        }
    )
}
