package com.mobilerclone.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Inventory2
import androidx.compose.material.icons.outlined.Pause
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material.icons.outlined.Stop
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.TransferJob
import com.mobilerclone.ui.components.AppCard
import com.mobilerclone.ui.components.AppDialog
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.AppProgressBar
import com.mobilerclone.ui.components.BackButton
import com.mobilerclone.ui.components.DetailRow
import com.mobilerclone.ui.components.DialogText
import com.mobilerclone.ui.components.EmptyState
import com.mobilerclone.ui.components.EqualGrid
import com.mobilerclone.ui.components.FullScreenDialog
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.IconTile
import com.mobilerclone.ui.components.PrimaryButton
import com.mobilerclone.ui.components.ProgressRow
import com.mobilerclone.ui.components.SectionHeader
import com.mobilerclone.ui.components.StatusBadge
import com.mobilerclone.ui.components.TonalButton
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.components.color
import com.mobilerclone.ui.components.entryGlyph
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors
import com.mobilerclone.ui.theme.tabular
import com.mobilerclone.ui.transfers.ErrorText
import com.mobilerclone.ui.transfers.StatusBadge
import com.mobilerclone.ui.transfers.StatusSpec
import com.mobilerclone.ui.transfers.TransferView
import com.mobilerclone.ui.transfers.toView
import com.mobilerclone.upload.UploadBatch
import com.mobilerclone.upload.UploadBatchItem
import com.mobilerclone.upload.UploadBatchStatus
import com.mobilerclone.upload.UploadItemStatus
import java.text.DateFormat
import java.util.Date
import kotlin.math.roundToInt
import kotlinx.coroutines.delay

@Composable
fun ProgressDetailDialog(
    target: ProgressDetailTarget,
    state: MainUiState,
    controller: MainController,
    onOpenCacheSettings: () -> Unit,
    onDismiss: () -> Unit
) {
    val hasActiveTransfer = state.transfers.any { it.status == "running" || it.status == "pending" } ||
        state.uploadBatches.any { it.isActive }
    LaunchedEffect(hasActiveTransfer) {
        while (hasActiveTransfer) {
            controller.refreshTransfers()
            delay(600)
        }
    }

    when (target) {
        is ProgressDetailTarget.Batch -> {
            val batch = state.uploadBatches.firstOrNull { it.id == target.batchId }
            if (batch == null) GoneDetail(onDismiss) else BatchDetail(batch, controller, onDismiss)
        }
        is ProgressDetailTarget.Job -> {
            val job = state.transfers.firstOrNull { it.id == target.jobId }
            if (job == null) GoneDetail(onDismiss) else JobDetail(job, { controller.cancelTransfer(job.id) }, onDismiss)
        }
        is ProgressDetailTarget.MediaCache -> MediaCacheDetail(
            state = state,
            onStop = { controller.cancelCurrentFolderCacheSync() },
            onSyncNow = { controller.syncCurrentFolderCacheNow() },
            onOpenSettings = {
                onDismiss()
                onOpenCacheSettings()
            },
            onDismiss = onDismiss
        )
    }
}

@Composable
private fun DetailScreen(
    title: String,
    onDismiss: () -> Unit,
    scrollable: Boolean = true,
    footer: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit
) = FullScreenDialog(
    title = title,
    onDismissRequest = onDismiss,
    navigationIcon = { BackButton(onDismiss) },
    scrollable = scrollable,
    footer = footer,
    content = content
)

@Composable
private fun isWide() = LocalConfiguration.current.screenWidthDp >= Dimens.wideLayout.value

@Composable
private fun GoneDetail(onDismiss: () -> Unit) {
    val title = "No longer in the list"
    val message = "This transfer was cleared or removed."
    if (isWide()) {
        AppDialog(title, onDismiss, confirmLabel = null, dismissLabel = "Close") { DialogText(message) }
    } else {
        DetailScreen("Transfer details", onDismiss, scrollable = false) {
            EmptyState(Icons.Outlined.Inventory2, title, message, Modifier.weight(1f), actionLabel = "Close", onAction = onDismiss)
        }
    }
}

/** Quiet button at the left end, the main one at the right end. */
@Composable
private fun DetailFooter(start: @Composable () -> Unit, end: @Composable RowScope.() -> Unit = {}) {
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        start()
        Spacer(Modifier.weight(1f))
        end()
    }
}

private val quietAtStart = Modifier.offset(x = (-12).dp)

// ---------------------------------------------------------------------------------------------
// Pieces
// ---------------------------------------------------------------------------------------------

/** Icon and full title, the status, and the bar. */
@Composable
private fun Heading(view: TransferView) {
    Row {
        IconTile(view.icon)
        Column(Modifier.weight(1f).padding(start = 12.dp)) {
            Text(
                view.title,
                style = MaterialTheme.typography.titleMedium,
                maxLines = 3,
                overflow = TextOverflow.Ellipsis
            )
            StatusBadge(view.status, Modifier.padding(top = 6.dp))
        }
    }
    AppProgressBar(
        progress = view.fraction ?: if (view.active) null else 0f,
        modifier = Modifier.padding(top = 16.dp, bottom = 12.dp),
        color = view.status.tone.color()
    )
}

/** Tiles of equal size in full rows, each with a label over its value. */
@Composable
private fun Metrics(cells: List<Pair<String, String?>>) {
    // In the dialog of a wide window the surface is already raised, so the tiles are sunk into it.
    val tile = if (isWide()) MaterialTheme.colorScheme.background else MaterialTheme.colorScheme.surfaceContainer
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val total = maxWidth
        val spacing = 8.dp
        fun cellWidth(columns: Int) = (total - spacing * (columns - 1)) / columns
        val columns = listOf(6, 4, 3, 2).firstOrNull { cells.size % it == 0 && cellWidth(it) >= 128.dp } ?: 1
        EqualGrid(cells, minCellWidth = cellWidth(columns) - 1.dp, spacing = spacing) { (label, value), modifier ->
            AppCard(modifier, containerColor = tile, contentPadding = PaddingValues(horizontal = 12.dp, vertical = 8.dp)) {
                Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2)
                Text(
                    value.orEmpty().ifEmpty { "–" },
                    style = MaterialTheme.typography.titleMedium.tabular(),
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

/** The numbers of a transfer; one that is over or rests has no speed and time left to show. */
private fun transferMetrics(view: TransferView, elapsedSeconds: Long, last: Pair<String, String>) = buildList {
    add("Progress" to view.percent)
    add(
        (if (view.total > 0L) "Done of ${RcloneConfigHelper.formatBytes(view.total)}" else "Transferred") to
            RcloneConfigHelper.formatBytes(view.transferred)
    )
    if (view.active) {
        add("Speed" to view.speed)
        add("Time left" to view.timeLeft)
    }
    add("Elapsed" to RcloneConfigHelper.formatDuration(elapsedSeconds))
    add(last)
}

/** Each label over its full value, as quiet facts below the numbers. */
@Composable
private fun Facts(vararg rows: Pair<String, String>) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        rows.forEach { (label, value) -> DetailRow(label, value) }
    }
}

// ---------------------------------------------------------------------------------------------
// Batch
// ---------------------------------------------------------------------------------------------

@Composable
private fun BatchDetail(batch: UploadBatch, controller: MainController, onDismiss: () -> Unit) {
    val view = batch.toView()
    val elapsed = ((batch.updatedAtMillis - batch.createdAtMillis) / 1000L).coerceAtLeast(0L)
    DetailScreen(
        title = "${view.verb} details",
        onDismiss = onDismiss,
        scrollable = false,
        footer = {
            when {
                batch.isActive -> DetailFooter(
                    { GhostButton("Cancel transfer", { controller.cancelUploadBatch(batch.id) }, quietAtStart, danger = true) }
                ) { TonalButton("Pause", { controller.pauseUploadBatch(batch.id) }, icon = Icons.Outlined.Pause) }
                batch.canResume -> DetailFooter(
                    { GhostButton("Cancel transfer", { controller.cancelUploadBatch(batch.id) }, quietAtStart, danger = true) }
                ) { PrimaryButton("Resume", { controller.resumeUploadBatch(batch.id) }, icon = Icons.Outlined.PlayArrow) }
                else -> DetailFooter({
                    GhostButton("Remove from list", {
                        controller.removeUploadBatch(batch.id)
                        onDismiss()
                    }, quietAtStart)
                })
            }
        }
    ) {
        LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(horizontal = Dimens.gutter, vertical = 16.dp)) {
            item(key = "summary") {
                Column {
                    Heading(view)
                    Metrics(transferMetrics(view, elapsed, "Files done" to "${batch.completedFiles} of ${batch.totalFiles}"))
                    if (batch.activeFileName.isNotBlank() && batch.status == UploadBatchStatus.UPLOADING) {
                        Text(
                            "Current file",
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(top = 16.dp)
                        )
                        Text(
                            batch.activeFileName,
                            style = MaterialTheme.typography.bodyMedium,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.padding(bottom = 8.dp)
                        )
                        if (batch.activeFileTotalBytes > 0L) {
                            val fraction = batch.activeFileTransferredBytes.toFloat() / batch.activeFileTotalBytes.toFloat()
                            ProgressRow(
                                progress = fraction,
                                label = RcloneConfigHelper.formatBytes(batch.activeFileTransferredBytes) +
                                    " of " + RcloneConfigHelper.formatBytes(batch.activeFileTotalBytes),
                                value = "${(fraction.coerceIn(0f, 1f) * 100f).roundToInt()}%"
                            )
                        }
                    }
                    if (batch.statusDetail.isNotBlank()) DialogText(batch.statusDetail, Modifier.padding(top = 12.dp))
                    if (batch.lastError.isNotBlank()) ErrorText(batch.lastError, Modifier.padding(top = 12.dp))
                    Spacer(Modifier.padding(top = 16.dp))
                    Facts("From" to view.from, "To" to view.to)
                }
            }
            if (batch.items.isNotEmpty()) {
                item(key = "files_header") {
                    SectionHeader(
                        "Files (${batch.items.size})",
                        contentPadding = PaddingValues(top = 24.dp, bottom = 4.dp),
                        trailing = if (batch.failedFiles == 0) null else {
                            { StatusBadge("${batch.failedFiles} failed", Tone.DANGER, icon = Icons.Outlined.ErrorOutline) }
                        }
                    )
                }
                itemsIndexed(batch.items, key = { _, item -> item.index }, contentType = { _, _ -> "file" }) { i, item ->
                    if (i > 0) HorizontalDivider()
                    FileRow(item, batch.isDownload)
                }
            }
        }
    }
}

private fun UploadItemStatus.spec(download: Boolean) = when (this) {
    UploadItemStatus.COMPLETED -> StatusSpec("Done", Tone.SECURE, Icons.Outlined.CheckCircle)
    UploadItemStatus.UPLOADING -> StatusSpec(if (download) "Downloading" else "Uploading", Tone.INFO, AppIcons.Transfers)
    UploadItemStatus.FAILED -> StatusSpec("Failed", Tone.DANGER, Icons.Outlined.ErrorOutline)
    UploadItemStatus.STAGED -> StatusSpec("Ready", Tone.NEUTRAL, Icons.Outlined.Schedule)
    UploadItemStatus.PENDING -> StatusSpec("Waiting", Tone.NEUTRAL, Icons.Outlined.Schedule)
}

/** File type and name, below it the status, and the size at the right edge. */
@Composable
private fun FileRow(item: UploadBatchItem, download: Boolean) {
    val scheme = MaterialTheme.colorScheme
    val path = item.relativePath.ifBlank { item.displayName }
    val folder = path.substringBeforeLast('/', "")
    val status = item.status.spec(download)
    Row(Modifier.fillMaxWidth().padding(vertical = 10.dp)) {
        Icon(
            entryGlyph(FileEntry(name = item.displayName, path = path)), null,
            Modifier.size(Dimens.icon), tint = scheme.onSurfaceVariant
        )
        Column(Modifier.weight(1f).padding(start = 12.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    item.displayName.ifBlank { path.substringAfterLast('/') },
                    style = MaterialTheme.typography.bodyMedium,
                    fontWeight = FontWeight.Medium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                if (item.sizeBytes > 0L) {
                    Text(
                        RcloneConfigHelper.formatBytes(item.sizeBytes),
                        style = MaterialTheme.typography.bodySmall.tabular(),
                        color = scheme.onSurfaceVariant,
                        maxLines = 1,
                        modifier = Modifier.padding(start = 12.dp)
                    )
                }
            }
            Row(Modifier.padding(top = 2.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(status.icon, null, Modifier.size(16.dp), tint = status.tone.color())
                Text(
                    status.word,
                    style = MaterialTheme.typography.bodySmall,
                    color = status.tone.color(),
                    maxLines = 1,
                    modifier = Modifier.padding(start = 6.dp)
                )
                val extra = listOfNotNull(
                    "attempt ${item.attempts}".takeIf { item.attempts > 1 },
                    "in $folder".takeIf { folder.isNotEmpty() }
                )
                if (extra.isNotEmpty()) {
                    Text(
                        extra.joinToString(prefix = " · ", separator = " · "),
                        style = MaterialTheme.typography.bodySmall,
                        color = appColors.textTertiary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f)
                    )
                }
            }
            if (item.error.isNotBlank()) {
                Text(
                    item.error,
                    style = MaterialTheme.typography.bodySmall,
                    color = scheme.error,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 2.dp)
                )
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Single transfer
// ---------------------------------------------------------------------------------------------

@Composable
private fun JobDetail(job: TransferJob, onCancel: () -> Unit, onDismiss: () -> Unit) {
    val view = job.toView()
    val endMs = if (job.finishedAtMillis > 0L) job.finishedAtMillis else System.currentTimeMillis()
    val elapsed = ((endMs - job.startedAtMillis) / 1000L).coerceAtLeast(0L)
    val started = DateFormat.getDateTimeInstance(DateFormat.MEDIUM, DateFormat.MEDIUM).format(Date(job.startedAtMillis))
    val type = if (job.isDir) "Folder" else "File"
    DetailScreen(
        title = "${view.verb} details",
        onDismiss = onDismiss,
        footer = if (!view.active) null else {
            { DetailFooter({ GhostButton("Cancel transfer", onCancel, quietAtStart, danger = true) }) }
        }
    ) {
        Column {
            Heading(view)
            val average = !view.active && view.speed.isNotEmpty()
            Metrics(transferMetrics(view, elapsed, if (average) "Average speed" to view.speed else "Type" to type))
            if (view.error.isNotBlank()) ErrorText(view.error, Modifier.padding(top = 16.dp))
            Spacer(Modifier.padding(top = 16.dp))
            Facts("From" to view.from, "To" to view.to, *(if (average) arrayOf("Type" to type) else emptyArray()), "Started" to started, "Job ID" to job.id)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Preview cache
// ---------------------------------------------------------------------------------------------

@Composable
private fun MediaCacheDetail(
    state: MainUiState,
    onStop: () -> Unit,
    onSyncNow: () -> Unit,
    onOpenSettings: () -> Unit,
    onDismiss: () -> Unit
) {
    val folder = state.folderCacheStatus
    val background = state.backgroundCacheStatus
    val header = PaddingValues(bottom = 4.dp)
    DetailScreen(
        title = "Preview cache",
        onDismiss = onDismiss,
        footer = {
            DetailFooter({ GhostButton("Settings", onOpenSettings, quietAtStart) }) {
                if (folder?.isSyncing == true || background.isRunning) {
                    TonalButton("Stop", onStop, icon = Icons.Outlined.Stop)
                } else {
                    PrimaryButton("Sync now", onSyncNow, icon = Icons.Outlined.Refresh)
                }
            }
        }
    ) {
        Column {
            SectionHeader("This folder", contentPadding = header) {
                if (folder != null) RunBadge(folder.isSyncing, "Up to date")
            }
            Text(
                "${state.currentRemote}:/${state.currentPath}",
                style = MaterialTheme.typography.bodyMedium,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis
            )
            if (folder == null) {
                DialogText(
                    "Small copies of pictures and videos in a hidden .img folder make a folder open faster. This folder has not been synced yet.",
                    Modifier.padding(top = 4.dp)
                )
            } else {
                if (folder.isSyncing) {
                    ProgressRow(
                        progress = if (folder.totalToProcess > 0) {
                            folder.processedCount.toFloat() / folder.totalToProcess.toFloat()
                        } else {
                            null
                        },
                        label = folder.currentFileName,
                        value = "${folder.processedCount} of ${folder.totalToProcess}",
                        modifier = Modifier.padding(top = 12.dp)
                    )
                }
                Spacer(Modifier.padding(top = 12.dp))
                Metrics(
                    listOf(
                        "Previews" to "${folder.cachedItemCount}",
                        "Added in .img" to RcloneConfigHelper.formatBytes(folder.totalCachedBytes),
                        "Originals" to RcloneConfigHelper.formatBytes(folder.totalOriginalBytes),
                        "Saved per view" to RcloneConfigHelper.formatBytes(folder.savedBytes)
                    )
                )
                folder.lastError?.takeIf { it.isNotBlank() }?.let { ErrorText(it, Modifier.padding(top = 12.dp)) }
            }

            Spacer(Modifier.padding(top = 24.dp))
            SectionHeader("Other folders, in the background", contentPadding = header) {
                RunBadge(background.isRunning, "Idle")
            }
            if (background.isRunning) {
                Text(
                    "${background.activeRemote}:/${background.activePath}",
                    style = MaterialTheme.typography.bodyMedium,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis
                )
                if (background.activeFileName.isNotBlank()) {
                    Text(
                        background.activeFileName,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
            Spacer(Modifier.padding(top = 8.dp))
            Metrics(
                listOf(
                    "Folders waiting" to "${background.queuedFolders}",
                    "Done this session" to "${background.completedFolders}"
                )
            )
        }
    }
}

@Composable
private fun RunBadge(running: Boolean, atRest: String) = if (running) {
    StatusBadge("Running", Tone.INFO, icon = Icons.Outlined.Refresh)
} else {
    StatusBadge(atRest, Tone.NEUTRAL, icon = if (atRest == "Idle") Icons.Outlined.Schedule else Icons.Outlined.CheckCircle)
}
