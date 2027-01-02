package com.mobilerclone.ui.explorer

import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.FileDownload
import androidx.compose.material.icons.outlined.FileUpload
import androidx.compose.material.icons.outlined.PauseCircle
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.WifiOff
import androidx.compose.material.icons.outlined.Podcasts
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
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
import com.mobilerclone.ui.components.Banner
import com.mobilerclone.ui.components.EqualGrid
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.LowRow
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.components.color
import com.mobilerclone.ui.components.softColor
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.JobHold
import com.mobilerclone.ui.AppTab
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

/** What is going on right now, one low line each: transfer, stream, media cache. Side by side on wide windows. */
@Composable
internal fun ActivityBanners(
    state: MainUiState,
    controller: MainController,
    onOpenMediaCache: () -> Unit,
    padding: PaddingValues
) {
    val activities = listOfNotNull(
        holdActivity(state, controller),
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
    if (LocalConfiguration.current.screenWidthDp >= Dimens.wideLayout.value) {
        EqualGrid(activities, minCellWidth = 200.dp, modifier = Modifier.padding(padding)) { activity, modifier ->
            AppCard(modifier, contentPadding = PaddingValues()) { ActivityRow(activity) }
        }
        return
    }
    AppCard(Modifier.padding(padding), contentPadding = PaddingValues()) {
        activities.forEachIndexed { i, activity ->
            // A progress line separates as well.
            if (i > 0 && activities[i - 1].progress == null) {
                HorizontalDivider(Modifier.padding(start = 44.dp), thickness = 1.dp, color = MaterialTheme.colorScheme.outlineVariant)
            }
            ActivityRow(activity)
        }
    }
}

/** Why nothing goes on, if there is something to do or the user may have forgotten it. */
private fun holdActivity(state: MainUiState, controller: MainController): Activity? = when {
    state.jobHold == JobHold.SUSPENDED -> Activity(
        Icons.Outlined.PauseCircle, "Background jobs are suspended",
        tone = Tone.WARN,
        button = "Resume" to { controller.suspendJobs(false) }
    )
    state.isSomethingHeld -> Activity(
        Icons.Outlined.WifiOff, "On mobile data, waiting for Wi-Fi",
        tone = Tone.WARN,
        button = "Settings" to { controller.selectTab(AppTab.SETTINGS) }
    )
    else -> null
}

/** The line of [holdActivity] alone, for other pages. */
@Composable
internal fun JobHoldBanner(state: MainUiState, controller: MainController, modifier: Modifier = Modifier) {
    val activity = holdActivity(state, controller) ?: return
    AppCard(modifier, contentPadding = PaddingValues()) { ActivityRow(activity) }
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
    } else if (batch.status == UploadBatchStatus.QUEUED) {
        "$noun waiting, $short – ${batch.title}"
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
        // The line above says it for all jobs.
        if (state.jobHold != null) return null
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
private fun ActivityRow(activity: Activity) = LowRow(
    activity.icon,
    activity.text,
    tone = activity.tone,
    progress = activity.progress,
    onClick = activity.onClick,
    trailing = {
        activity.button?.let { (label, action) -> GhostButton(label, action) }
        activity.iconButton?.let { (icon, label, action) -> AppIconButton(icon, label, action, Modifier.size(Dimens.lowRowHeight)) }
    }
)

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
    AppCard(
        modifier.padding(horizontal = Dimens.gutter, vertical = 8.dp),
        containerColor = Tone.INFO.softColor(),
        contentPadding = PaddingValues(vertical = 4.dp)
    ) {
        LowRow(Icons.Outlined.ContentPaste, "${counted(clipboard.items.size, "item")} to $verb", tone = Tone.INFO) {
            GhostButton("Paste here", { controller.pasteClipboardHere() })
            AppIconButton(Icons.Outlined.Close, "Clear clipboard", { controller.clearClipboard() }, Modifier.size(Dimens.lowRowHeight))
        }
    }
}
