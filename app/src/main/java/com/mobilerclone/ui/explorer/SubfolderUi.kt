package com.mobilerclone.ui.explorer

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.outlined.FilterAlt
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.FolderCopy
import androidx.compose.material.icons.outlined.Shuffle
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.ui.MAX_SUBFOLDER_FILES
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.SortOrder
import com.mobilerclone.ui.components.AppCard
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.LowRow
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.components.softColor
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.tabular
import java.util.Locale

/**
 * What the search below the open folder has found, and in which order it is shown. With a filter for
 * tags it also says so, like [TagFilterBanner].
 */
@Composable
internal fun SubfolderBanner(
    state: MainUiState,
    shown: Int,
    controller: MainController,
    onMix: () -> Unit,
    onChangeFilter: () -> Unit,
    modifier: Modifier = Modifier
) {
    val view = state.subfolders ?: return
    val filter = state.tags.filter
    val files = if (filter != null) shown else state.entries.size
    val what = if (files == 1) "1 picture or video" else String.format(Locale.ENGLISH, "%,d pictures and videos", files)
    val where = counted(view.folderCount, "folder") + if (view.isRunning) " so far" else ""
    val notes = listOfNotNull(
        if (view.isFull) String.format(Locale.ENGLISH, "Only the first %,d are shown.", MAX_SUBFOLDER_FILES) else null,
        if (view.wasStopped) "Stopped, so some may be missing." else null,
        if (view.failed.isNotEmpty()) "${counted(view.failed.size, "folder")} could not be read: ${view.failed.values.first()}" else null
    )
    val small = Modifier.size(Dimens.lowRowHeight)
    AppCard(
        modifier,
        containerColor = if (filter != null) Tone.WARN.softColor() else MaterialTheme.colorScheme.surfaceContainer,
        contentPadding = PaddingValues()
    ) {
        LowRow(
            icon = if (filter != null) Icons.Outlined.FilterAlt else Icons.Outlined.FolderCopy,
            title = if (filter != null) "Filtered by ${filter.label}" else what,
            detail = (listOf(if (filter != null) "$what, $where" else "In $where") + notes).joinToString("\n"),
            tone = if (filter != null) Tone.WARN else Tone.INFO,
            titleMaxLines = 2,
            progress = if (view.isRunning) -1f else null,
            onClick = if (filter != null) onChangeFilter else null
        ) {
            if (state.isMixed) {
                AppIconButton(Icons.Outlined.Folder, "By folder", { controller.setSortOrder(SortOrder.NAME_ASC) }, small)
            }
            AppIconButton(Icons.Outlined.Shuffle, if (state.isMixed) "Mix again" else "Random order", onMix, small, selected = state.isMixed)
            if (view.isRunning) {
                AppIconButton(Icons.Filled.Stop, "Stop searching", controller::stopSubfolderSearch, small)
            } else {
                AppIconButton(Icons.Outlined.Close, "Show only this folder", { controller.showSubfolders(false) }, small)
            }
        }
    }
}

/** The folder that the next pictures are in. A tap opens it. */
@Composable
internal fun FolderHeading(state: MainUiState, folder: String, count: Int, controller: MainController, modifier: Modifier = Modifier) {
    val open = state.currentPath
    val name = when {
        folder == open -> open.substringAfterLast('/').ifEmpty { state.currentRemote }
        open.isEmpty() -> folder
        else -> folder.removePrefix("$open/")
    }
    Row(
        modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.small)
            .then(if (folder == open) Modifier else Modifier.clickable(onClickLabel = "Open folder") { controller.navigateToPath(folder) })
            .heightIn(min = 40.dp)
            .padding(horizontal = 4.dp)
            .semantics { heading() },
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Icon(AppIcons.Folder, null, Modifier.size(Dimens.iconSmall), tint = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(
            name, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false)
        )
        Text("$count", style = MaterialTheme.typography.labelMedium.tabular(), color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}
