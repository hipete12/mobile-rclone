package com.mobilerclone.ui.explorer

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.FileDownload
import androidx.compose.material.icons.outlined.FileUpload
import androidx.compose.material.icons.outlined.PauseCircle
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Podcasts
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.cache.FolderCacheStatus
import com.mobilerclone.rclone.ClipboardMode
import com.mobilerclone.rclone.ClipboardState
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.ProgressDetailTarget
import com.mobilerclone.ui.components.AppCard
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppProgressBar
import com.mobilerclone.ui.components.Banner
import com.mobilerclone.ui.components.EqualGrid
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.components.color
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.tabular
import com.mobilerclone.upload.UploadBatch
import com.mobilerclone.upload.UploadBatchStatus

private class Activity(
    val icon: ImageVector,
    val text: String,
    val tone: Tone = Tone.NEUTRAL,
    val onClick: (() -> Unit)? = null,
    val button: Pair<String, () -> Unit>? = null,
    val iconButton: Triple<ImageVector, String, () -> Unit>? = null,
    val progress: Float? = null
)

/** What is going on right now, one line each: transfer, stream, media cache. Side by side on wide windows. */
@Composable
internal fun ActivityBanners(
    state: MainUiState,
    controller: MainController,
    onOpenMediaCache: () -> Unit,
    padding: PaddingValues
) {
    val activities = listOfNotNull(
        state.uploadBatches.run { firstOrNull { it.isActive || it.canResume } ?: firstOrNull { it.isCaching } }?.let { transferActivity(it, controller) },
        state.activeStream?.let { stream ->
            Activity(
                Icons.Outlined.Podcasts, "Streaming ${stream.fileName}",
                iconButton = Triple(Icons.Filled.Stop, "Stop stream") { controller.stopActiveStream() }
            )
        },
        cacheActivity(state, controller, onOpenMediaCache)
    )
    if (activities.isEmpty()) return
    EqualGrid(
        items = activities,
        minCellWidth = 200.dp,
        modifier = Modifier.padding(padding)
    ) { activity, modifier -> ActivityBanner(activity, modifier) }
}

private fun transferActivity(batch: UploadBatch, controller: MainController): Activity {
    val done = "${batch.completedFiles} of ${counted(batch.totalFiles, "file")}"
    val open = { controller.openProgressDetail(ProgressDetailTarget.Batch(batch.id)) }
    val noun = if (batch.isDownload) "Download" else "Upload"
    if (batch.isCaching) {
        return Activity(
            Icons.Outlined.PhotoLibrary,
            "Uploaded, ${batch.cachedCount} cached – ${batch.title}",
            onClick = open,
            progress = batch.picturesCached.toFloat() / batch.picturesToCache
        )
    }
    if (batch.canResume) {
        val failed = batch.status == UploadBatchStatus.FAILED
        return Activity(
            Icons.Outlined.PauseCircle,
            "$noun ${if (failed) "failed" else "paused"}, $done",
            tone = if (failed) Tone.DANGER else Tone.WARN,
            onClick = open,
            button = "Resume" to { controller.resumeUploadBatch(batch.id) }
        )
    }
    // Both numbers have to fit on a phone.
    val short = batch.cachedCount?.let { "${batch.completedFiles}/${batch.totalFiles}, $it cached" } ?: done
    val text = if (batch.status == UploadBatchStatus.PREPARING) {
        val count = if (batch.totalFiles > 0) "${batch.stagedFiles} of ${counted(batch.totalFiles, "file")}" else "files"
        "Preparing $count – ${batch.title}"
    } else {
        "${batch.verbPresent} $short – ${batch.activeFileName.ifBlank { batch.title }}"
    }
    return Activity(
        if (batch.isDownload) Icons.Outlined.FileDownload else Icons.Outlined.FileUpload,
        text,
        onClick = open,
        iconButton = Triple(Icons.AutoMirrored.Outlined.KeyboardArrowRight, "Transfer details", open)
    )
}

private fun cacheActivity(state: MainUiState, controller: MainController, onOpenMediaCache: () -> Unit): Activity? {
    if (!state.mediaCacheConfig.enabled) return null
    val open = { controller.openProgressDetail(ProgressDetailTarget.MediaCache) }
    val background = state.backgroundCacheStatus
    if (background.isVisible) {
        val paused = background.paused
        return Activity(
            if (paused == null) Icons.Outlined.PhotoLibrary else Icons.Outlined.PauseCircle,
            when {
                paused != null -> "Previews paused, ${background.summary}"
                background.elsewhere -> "Other folders: ${background.summary}"
                else -> "Previews: ${background.summary}"
            },
            onClick = open,
            iconButton = Triple(Icons.Filled.Stop, "Stop caching") { controller.cancelCurrentFolderCacheSync() },
            progress = background.fraction
        )
    }
    // Nothing is being done, so the line tells what the open folder has.
    val status = state.folderCacheStatus?.takeIf { !it.isSyncing && (it.cachedItemCount > 0 || it.refusal != null) }
        ?: return null
    return Activity(
        Icons.Outlined.PhotoLibrary,
        folderCacheText(status),
        tone = if (status.refusal != null) Tone.WARN else Tone.NEUTRAL,
        onClick = open,
        button = "Options" to onOpenMediaCache
    )
}

private fun folderCacheText(status: FolderCacheStatus): String = when {
    status.refusal != null -> "No new copies, ${status.refusal.label}"
    else -> "${counted(status.cachedItemCount, "file")} cached (${RcloneConfigHelper.formatBytes(status.totalCachedBytes)}), " +
        "saves about ${RcloneConfigHelper.formatBytes(status.savedBytes)} per view"
}

@Composable
private fun ActivityBanner(activity: Activity, modifier: Modifier) {
    AppCard(modifier, onClick = activity.onClick, contentPadding = PaddingValues(start = 12.dp)) {
        Row(Modifier.heightIn(min = Dimens.touchTarget), verticalAlignment = Alignment.CenterVertically) {
            Icon(activity.icon, null, Modifier.size(Dimens.iconSmall), tint = activity.tone.color())
            Text(
                activity.text,
                style = MaterialTheme.typography.labelLarge.tabular(),
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = if (LocalDensity.current.fontScale >= 1.2f) 2 else 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f).padding(start = 12.dp)
            )
            activity.button?.let { (label, action) -> GhostButton(label, action) }
            activity.iconButton?.let { (icon, label, action) -> AppIconButton(icon, label, action) }
            if (activity.iconButton == null && activity.button == null) Spacer(Modifier.width(12.dp))
        }
        activity.progress?.let { AppProgressBar(it, Modifier.padding(end = 12.dp, bottom = 8.dp)) }
    }
}

/** Shown on the device storage as long as the app may not read it. */
@Composable
internal fun PermissionBanner(onRequest: () -> Unit, padding: PaddingValues) {
    Banner(
        title = "Storage access needed",
        message = "Allow access to browse and move files on this device.",
        tone = Tone.WARN,
        actionLabel = "Allow",
        onAction = onRequest,
        modifier = Modifier.padding(padding)
    )
}

/** Stays at the bottom of every folder until the copied or cut items are pasted or dropped. */
@Composable
internal fun ClipboardBar(clipboard: ClipboardState, controller: MainController, modifier: Modifier = Modifier) {
    val verb = if (clipboard.mode == ClipboardMode.COPY) "copy" else "move"
    Banner(
        title = "${counted(clipboard.items.size, "item")} to $verb",
        tone = Tone.INFO,
        icon = Icons.Outlined.ContentPaste,
        actionLabel = "Paste here",
        onAction = { controller.pasteClipboardHere() },
        trailing = { AppIconButton(Icons.Outlined.Close, "Clear clipboard", { controller.clearClipboard() }) },
        modifier = modifier.padding(horizontal = Dimens.gutter, vertical = 8.dp)
    )
}
