package com.mobilerclone.ui

import androidx.compose.foundation.layout.Arrangement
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
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Cached
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material.icons.filled.CheckCircle
import androidx.compose.material.icons.filled.ErrorOutline
import androidx.compose.material.icons.filled.HourglassEmpty
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Schedule
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.filled.Sync
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.TransferJob
import com.mobilerclone.upload.UploadBatch
import com.mobilerclone.upload.UploadBatchStatus
import com.mobilerclone.upload.UploadItemStatus
import kotlinx.coroutines.delay
import java.text.DateFormat
import java.util.Date
import kotlin.math.roundToInt

@OptIn(ExperimentalMaterial3Api::class)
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

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(usePlatformDefaultWidth = false)
    ) {
        Scaffold(
            topBar = {
                TopAppBar(
                    navigationIcon = {
                        IconButton(onClick = onDismiss) {
                            Icon(Icons.AutoMirrored.Filled.ArrowBack, contentDescription = "Back")
                        }
                    },
                    title = {
                        Text(
                            text = when (target) {
                                is ProgressDetailTarget.Batch -> "Batch Progress"
                                is ProgressDetailTarget.Job -> "Transfer Progress"
                                is ProgressDetailTarget.MediaCache -> "Media Cache Progress"
                            },
                            style = MaterialTheme.typography.titleMedium,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                )
            }
        ) { padding ->
            when (target) {
                is ProgressDetailTarget.Batch -> {
                    val batch = state.uploadBatches.firstOrNull { it.id == target.batchId }
                    if (batch == null) {
                        EmptyProgressDetail("This transfer batch is no longer available.", padding)
                    } else {
                        BatchProgressDetailBody(
                            batch = batch,
                            padding = padding,
                            controller = controller,
                            onDismiss = onDismiss
                        )
                    }
                }
                is ProgressDetailTarget.Job -> {
                    val job = state.transfers.firstOrNull { it.id == target.jobId }
                    if (job == null) {
                        EmptyProgressDetail("This transfer job was cleared.", padding)
                    } else {
                        JobProgressDetailBody(
                            job = job,
                            padding = padding,
                            onCancel = { controller.cancelTransfer(job.id) }
                        )
                    }
                }
                is ProgressDetailTarget.MediaCache -> {
                    MediaCacheProgressDetailBody(
                        state = state,
                        padding = padding,
                        onStop = { controller.cancelCurrentFolderCacheSync() },
                        onSyncNow = { controller.syncCurrentFolderCacheNow() },
                        onOpenSettings = {
                            onDismiss()
                            onOpenCacheSettings()
                        }
                    )
                }
            }
        }
    }
}

@Composable
private fun EmptyProgressDetail(message: String, padding: PaddingValues) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(padding)
            .padding(24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.Center
    ) {
        Text(message, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

@Composable
private fun BatchProgressDetailBody(
    batch: UploadBatch,
    padding: PaddingValues,
    controller: MainController,
    onDismiss: () -> Unit
) {
    val frac = batch.progressFraction
    val pct = frac?.let { (it * 100f).roundToInt() }
    val speedText = RcloneConfigHelper.formatSpeed(batch.speedBytesPerSec)
    val etaText = batch.etaSeconds?.let { RcloneConfigHelper.formatDuration(it) }
    val elapsedSec = ((batch.updatedAtMillis - batch.createdAtMillis) / 1000L).coerceAtLeast(0L)

    LazyColumn(
        modifier = Modifier
            .fillMaxSize()
            .padding(padding),
        contentPadding = PaddingValues(14.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp)
    ) {
        item {
            Card(
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
                modifier = Modifier.fillMaxWidth()
            ) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "${if (batch.isDownload) "DOWNLOAD" else "UPLOAD"} • ${batch.title}",
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                text = if (batch.isDownload) {
                                    "From ${batch.srcRemote}:/${batch.srcDir} → ${batch.dstDir}"
                                } else {
                                    "To ${batch.dstRemote}:/${batch.remoteRoot}"
                                },
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                        Spacer(Modifier.width(8.dp))
                        AssistChip(onClick = {}, label = { Text(batch.status.name) })
                    }

                    if (frac != null && (batch.status != UploadBatchStatus.PREPARING || batch.totalFiles > 0)) {
                        LinearProgressIndicator(progress = { frac }, modifier = Modifier.fillMaxWidth().height(8.dp))
                    } else if (batch.isActive) {
                        LinearProgressIndicator(modifier = Modifier.fillMaxWidth().height(8.dp))
                    }

                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween
                    ) {
                        Text(
                            text = "${batch.completedFiles}/${batch.totalFiles} files ${batch.verbPast}" +
                                if (batch.failedFiles > 0) " • ${batch.failedFiles} failed" else "",
                            style = MaterialTheme.typography.labelLarge,
                            color = MaterialTheme.colorScheme.primary
                        )
                        if (pct != null) {
                            Text("$pct%", style = MaterialTheme.typography.labelLarge, fontWeight = FontWeight.Bold)
                        }
                    }

                    HorizontalDivider()

                    MetricGrid(
                        items = listOf(
                            "Data" to if (batch.totalBytes > 0L) {
                                "${RcloneConfigHelper.formatBytes(batch.aggregateTransferredBytes)} / ${RcloneConfigHelper.formatBytes(batch.totalBytes)}"
                            } else {
                                RcloneConfigHelper.formatBytes(batch.aggregateTransferredBytes)
                            },
                            "Live Speed" to speedText.ifBlank { "—" },
                            "ETA" to (etaText ?: "—"),
                            "Elapsed" to RcloneConfigHelper.formatDuration(elapsedSec)
                        )
                    )

                    if (batch.activeFileName.isNotBlank() && batch.status == UploadBatchStatus.UPLOADING) {
                        Surface(
                            color = MaterialTheme.colorScheme.surfaceContainerHigh,
                            shape = RoundedCornerShape(8.dp),
                            modifier = Modifier.fillMaxWidth()
                        ) {
                            Column(modifier = Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                                Text(
                                    text = "Current file: ${batch.activeFileName}",
                                    style = MaterialTheme.typography.labelMedium,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis
                                )
                                val itemFrac = if (batch.activeFileTotalBytes > 0L) {
                                    (batch.activeFileTransferredBytes.toFloat() / batch.activeFileTotalBytes.toFloat()).coerceIn(0f, 1f)
                                } else null
                                if (itemFrac != null) {
                                    LinearProgressIndicator(progress = { itemFrac }, modifier = Modifier.fillMaxWidth())
                                    Text(
                                        text = "${RcloneConfigHelper.formatBytes(batch.activeFileTransferredBytes)} / ${RcloneConfigHelper.formatBytes(batch.activeFileTotalBytes)} (${(itemFrac * 100f).roundToInt()}%)",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant
                                    )
                                }
                            }
                        }
                    }

                    if (batch.statusDetail.isNotBlank()) {
                        Text(
                            text = batch.statusDetail,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }

                    if (batch.lastError.isNotBlank()) {
                        Text(
                            text = batch.lastError,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error
                        )
                    }

                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (batch.isActive) {
                            OutlinedButton(
                                onClick = { controller.pauseUploadBatch(batch.id) },
                                modifier = Modifier.weight(1f)
                            ) {
                                Icon(Icons.Default.Pause, null, Modifier.size(16.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Pause")
                            }
                            Button(
                                onClick = { controller.cancelUploadBatch(batch.id) },
                                colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error),
                                modifier = Modifier.weight(1f)
                            ) {
                                Icon(Icons.Default.Cancel, null, Modifier.size(16.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Cancel")
                            }
                        } else if (batch.canResume) {
                            Button(
                                onClick = { controller.resumeUploadBatch(batch.id) },
                                modifier = Modifier.weight(1f)
                            ) {
                                Icon(Icons.Default.PlayArrow, null, Modifier.size(16.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Resume")
                            }
                            OutlinedButton(
                                onClick = { controller.cancelUploadBatch(batch.id) },
                                modifier = Modifier.weight(1f)
                            ) {
                                Text("Cancel", color = MaterialTheme.colorScheme.error)
                            }
                        } else {
                            OutlinedButton(
                                onClick = {
                                    controller.removeUploadBatch(batch.id)
                                    onDismiss()
                                },
                                modifier = Modifier.fillMaxWidth()
                            ) {
                                Text("Dismiss from Queue")
                            }
                        }
                    }
                }
            }
        }

        if (batch.items.isNotEmpty()) {
            item {
                Text(
                    text = "Files (${batch.items.size})",
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.padding(top = 4.dp)
                )
            }
            items(batch.items, key = { it.index }) { item ->
                Surface(
                    color = MaterialTheme.colorScheme.surfaceContainerLow,
                    shape = RoundedCornerShape(10.dp),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Row(
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        val (icon, tint) = when (item.status) {
                            UploadItemStatus.COMPLETED -> Icons.Default.CheckCircle to MaterialTheme.colorScheme.secondary
                            UploadItemStatus.UPLOADING -> Icons.Default.Sync to MaterialTheme.colorScheme.primary
                            UploadItemStatus.FAILED -> Icons.Default.ErrorOutline to MaterialTheme.colorScheme.error
                            UploadItemStatus.STAGED -> Icons.Default.Schedule to MaterialTheme.colorScheme.tertiary
                            UploadItemStatus.PENDING -> Icons.Default.HourglassEmpty to MaterialTheme.colorScheme.onSurfaceVariant
                        }
                        Icon(icon, contentDescription = item.status.name, tint = tint, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(10.dp))
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = item.relativePath.ifBlank { item.displayName },
                                style = MaterialTheme.typography.bodySmall,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                text = buildString {
                                    append(item.status.name.lowercase().replaceFirstChar { it.uppercase() })
                                    if (item.sizeBytes > 0L) append(" • ${RcloneConfigHelper.formatBytes(item.sizeBytes)}")
                                    if (item.attempts > 1) append(" • attempt ${item.attempts}")
                                },
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                            if (item.error.isNotBlank()) {
                                Text(
                                    text = item.error,
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.error,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

@Composable
private fun JobProgressDetailBody(
    job: TransferJob,
    padding: PaddingValues,
    onCancel: () -> Unit
) {
    val frac = job.progressFraction
    val pct = frac?.let { (it * 100f).roundToInt() } ?: if (job.status == "completed") 100 else null
    val speedText = RcloneConfigHelper.formatSpeed(job.speedBytesPerSec)
    val etaText = job.etaSeconds?.let { RcloneConfigHelper.formatDuration(it) }
    val endMs = if (job.finishedAtMillis > 0L) job.finishedAtMillis else System.currentTimeMillis()
    val elapsedSec = ((endMs - job.startedAtMillis) / 1000L).coerceAtLeast(0L)
    val fmt = DateFormat.getDateTimeInstance(DateFormat.SHORT, DateFormat.MEDIUM)

    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(padding)
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        Card(
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
            modifier = Modifier.fillMaxWidth()
        ) {
            Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        text = "${job.operation.uppercase()} • ${if (job.isDir) "Folder" else "File"}",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.weight(1f)
                    )
                    AssistChip(onClick = {}, label = { Text(job.status.uppercase()) })
                }

                if (job.status == "running" || job.status == "pending") {
                    if (frac != null && job.status == "running") {
                        LinearProgressIndicator(progress = { frac }, modifier = Modifier.fillMaxWidth().height(8.dp))
                    } else {
                        LinearProgressIndicator(modifier = Modifier.fillMaxWidth().height(8.dp))
                    }
                } else if (job.status == "completed") {
                    LinearProgressIndicator(progress = { 1f }, modifier = Modifier.fillMaxWidth().height(8.dp))
                }

                MetricGrid(
                    items = listOf(
                        "Progress" to (pct?.let { "$it%" } ?: "—"),
                        "Transferred" to if (job.totalBytes > 0L) {
                            "${RcloneConfigHelper.formatBytes(job.transferredBytes)} / ${RcloneConfigHelper.formatBytes(job.totalBytes)}"
                        } else {
                            RcloneConfigHelper.formatBytes(job.transferredBytes)
                        },
                        "Speed" to speedText.ifBlank { "—" },
                        "ETA" to (etaText ?: "—"),
                        "Elapsed" to RcloneConfigHelper.formatDuration(elapsedSec),
                        "Started" to fmt.format(Date(job.startedAtMillis))
                    )
                )

                HorizontalDivider()
                Text("Source", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text("${job.srcRemote}:${job.srcPath}", style = MaterialTheme.typography.bodySmall)
                Text("Destination", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                Text("${job.dstRemote}:${job.dstPath}", style = MaterialTheme.typography.bodySmall)
                Text("Job ID: ${job.id}", style = MaterialTheme.typography.labelSmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

                if (job.error.isNotBlank()) {
                    Text(
                        text = job.error,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.error
                    )
                }

                if (job.status == "running" || job.status == "pending") {
                    Button(
                        onClick = onCancel,
                        colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Icon(Icons.Default.Cancel, null, Modifier.size(16.dp))
                        Spacer(Modifier.width(6.dp))
                        Text("Cancel Transfer")
                    }
                }
            }
        }
    }
}

@Composable
private fun MediaCacheProgressDetailBody(
    state: MainUiState,
    padding: PaddingValues,
    onStop: () -> Unit,
    onSyncNow: () -> Unit,
    onOpenSettings: () -> Unit
) {
    val folderStatus = state.folderCacheStatus
    val bgStatus = state.backgroundCacheStatus
    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(padding)
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp)
    ) {
        Card(
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
            modifier = Modifier.fillMaxWidth()
        ) {
            Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(Icons.Default.Cached, null, tint = MaterialTheme.colorScheme.primary)
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = "Open Folder (.img)",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.weight(1f)
                    )
                }
                Text(
                    text = "${state.currentRemote}:/${state.currentPath}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )

                if (folderStatus != null) {
                    if (folderStatus.isSyncing && folderStatus.totalToProcess > 0) {
                        val frac = (folderStatus.processedCount.toFloat() / folderStatus.totalToProcess.toFloat()).coerceIn(0f, 1f)
                        LinearProgressIndicator(progress = { frac }, modifier = Modifier.fillMaxWidth().height(8.dp))
                    } else if (folderStatus.isSyncing) {
                        LinearProgressIndicator(modifier = Modifier.fillMaxWidth().height(8.dp))
                    }
                    MetricGrid(
                        items = listOf(
                            "Status" to if (folderStatus.isSyncing) "Syncing ${folderStatus.processedCount}/${folderStatus.totalToProcess}" else "Up to date",
                            "Items in .img" to "${folderStatus.cachedItemCount}",
                            ".img Storage Added" to RcloneConfigHelper.formatBytes(folderStatus.totalCachedBytes),
                            "Savings / View" to "~${RcloneConfigHelper.formatBytes(folderStatus.savedBytes)} (vs ${RcloneConfigHelper.formatBytes(folderStatus.totalOriginalBytes)})"
                        )
                    )
                    if (folderStatus.currentFileName.isNotBlank() && folderStatus.isSyncing) {
                        Text(
                            text = "Processing: ${folderStatus.currentFileName}",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.primary
                        )
                    }
                    if (!folderStatus.lastError.isNullOrBlank()) {
                        Text(
                            text = folderStatus.lastError,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error
                        )
                    }
                } else {
                    Text(
                        text = "No active folder cache sync for this directory.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }

                HorizontalDivider()
                Text(
                    text = "Background Crawler",
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold
                )
                MetricGrid(
                    items = listOf(
                        "State" to if (bgStatus.isRunning) "Running" else "Idle",
                        "Queued Folders" to "${bgStatus.queuedFolders}",
                        "Done This Session" to "${bgStatus.completedFolders}",
                        "Current File" to bgStatus.activeFileName.ifBlank { "—" }
                    )
                )
                if (bgStatus.isRunning) {
                    Text(
                        text = "Folder: ${bgStatus.activeRemote}:/${bgStatus.activePath}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }

                Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    if (folderStatus?.isSyncing == true || bgStatus.isRunning) {
                        Button(
                            onClick = onStop,
                            colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error),
                            modifier = Modifier.weight(1f)
                        ) {
                            Icon(Icons.Default.Stop, null, Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text("Stop Sync")
                        }
                    } else {
                        Button(onClick = onSyncNow, modifier = Modifier.weight(1f)) {
                            Icon(Icons.Default.Refresh, null, Modifier.size(16.dp))
                            Spacer(Modifier.width(4.dp))
                            Text("Sync Now")
                        }
                    }
                    OutlinedButton(onClick = onOpenSettings, modifier = Modifier.weight(1f)) {
                        Text("Settings")
                    }
                }
            }
        }
    }
}

@Composable
private fun MetricGrid(items: List<Pair<String, String>>) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        items.chunked(2).forEach { pair ->
            Row(modifier = Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                pair.forEach { (label, value) ->
                    Surface(
                        color = MaterialTheme.colorScheme.surfaceContainer,
                        shape = RoundedCornerShape(8.dp),
                        modifier = Modifier.weight(1f)
                    ) {
                        Column(modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp)) {
                            Text(
                                text = label,
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                            Text(
                                text = value,
                                style = MaterialTheme.typography.bodySmall,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                    }
                }
                if (pair.size == 1) {
                    Spacer(Modifier.weight(1f))
                }
            }
        }
    }
}
