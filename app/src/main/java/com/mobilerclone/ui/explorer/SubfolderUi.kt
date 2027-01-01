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
import com.mobilerclone.ui.components.AppChip
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.AppProgressBar
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.components.color
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.tabular
import java.util.Locale

/** What the search below the open folder has found, and in which order it is shown. */
@Composable
internal fun SubfolderBanner(state: MainUiState, controller: MainController, onMix: () -> Unit, padding: PaddingValues) {
    val view = state.subfolders ?: return
    val files = state.entries.size
    val what = if (files == 1) "1 picture or video" else String.format(Locale.ENGLISH, "%,d pictures and videos", files)
    val notes = listOfNotNull(
        if (view.isFull) String.format(Locale.ENGLISH, "There are more. Only the first %,d are shown.", MAX_SUBFOLDER_FILES) else null,
        if (view.wasStopped) "The search was stopped, so some may be missing." else null,
        if (view.failed.isNotEmpty()) "${counted(view.failed.size, "folder")} could not be read: ${view.failed.values.first()}" else null
    )
    AppCard(Modifier.padding(padding), contentPadding = PaddingValues(start = 12.dp)) {
        Row(Modifier.heightIn(min = Dimens.touchTarget), verticalAlignment = Alignment.CenterVertically) {
            Icon(Icons.Outlined.FolderCopy, null, Modifier.size(Dimens.iconSmall), tint = MaterialTheme.colorScheme.primary)
            Text(
                "$what in ${counted(view.folders.size, "folder")}",
                style = MaterialTheme.typography.labelLarge.tabular(),
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).padding(start = 12.dp)
            )
            if (view.isRunning) GhostButton("Stop", controller::stopSubfolderSearch)
            AppIconButton(Icons.Outlined.Close, "Show only this folder", { controller.showSubfolders(false) })
        }
        if (view.isRunning) AppProgressBar(null, Modifier.padding(end = 12.dp, bottom = 4.dp))
        notes.forEach {
            Text(
                it, style = MaterialTheme.typography.bodySmall, color = Tone.WARN.color(), maxLines = 3, overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(end = 12.dp, bottom = 4.dp)
            )
        }
        Row(
            Modifier.padding(bottom = 4.dp).heightIn(min = Dimens.touchTarget),
            horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically
        ) {
            AppChip("By folder", !state.isMixed, { if (state.isMixed) controller.setSortOrder(SortOrder.NAME_ASC) })
            AppChip("Random", state.isMixed, { if (!state.isMixed) onMix() })
            if (state.isMixed) AppIconButton(Icons.Outlined.Shuffle, "Mix again", onMix)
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
