package com.mobilerclone.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.DriveFileMove
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material.icons.filled.CleaningServices
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.CloudDownload
import androidx.compose.material.icons.filled.CloudUpload
import androidx.compose.material.icons.filled.ContentCopy
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.SwapHoriz
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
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
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.TransferJob
import com.mobilerclone.upload.UploadBatch
import com.mobilerclone.upload.UploadBatchStatus
import com.mobilerclone.upload.UploadSourceKind
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

private enum class TransferFilter(val label: String) {
    ALL("All"),
    ACTIVE("Active"),
    DONE("Completed"),
    FAILED("Failed")
}

@Composable
fun TransfersScreen(
    state: MainUiState,
    controller: MainController
) {
    var filter by remember { mutableStateOf(TransferFilter.ALL) }

    val hasActive = state.transfers.any { it.status == "running" || it.status == "pending" } ||
        state.uploadBatches.any { it.isActive }
    LaunchedEffect(hasActive) {
        controller.refreshTransfers()
        while (hasActive) {
            delay(750)
            controller.refreshTransfers()
        }
    }

    val activeBatchesCount = state.uploadBatches.count { it.isActive }
    val activeJobsCount = state.transfers.count { it.status == "running" || it.status == "pending" }
    val activeTotal = activeBatchesCount + activeJobsCount
    val doneTotal = state.uploadBatches.count { it.status == UploadBatchStatus.COMPLETED } +
        state.transfers.count { it.status == "completed" }
    val failedTotal = state.uploadBatches.count {
        it.status == UploadBatchStatus.FAILED || it.status == UploadBatchStatus.INTERRUPTED
    } + state.transfers.count { it.status == "failed" }
    val totalLiveSpeed = state.uploadBatches.filter { it.isActive }.sumOf { it.speedBytesPerSec } +
        state.transfers.filter { it.status == "running" }.sumOf { it.speedBytesPerSec }

    val filteredBatches = remember(state.uploadBatches, filter) {
        state.uploadBatches.filter { b ->
            when (filter) {
                TransferFilter.ALL -> true
                TransferFilter.ACTIVE -> b.isActive || b.status == UploadBatchStatus.PAUSED
                TransferFilter.DONE -> b.status == UploadBatchStatus.COMPLETED
                TransferFilter.FAILED -> b.status == UploadBatchStatus.FAILED ||
                    b.status == UploadBatchStatus.INTERRUPTED ||
                    b.status == UploadBatchStatus.CANCELLED
            }
        }
    }
    val filteredJobs = remember(state.transfers, filter) {
        state.transfers.filter { j ->
            when (filter) {
                TransferFilter.ALL -> true
                TransferFilter.ACTIVE -> j.status == "running" || j.status == "pending"
                TransferFilter.DONE -> j.status == "completed"
                TransferFilter.FAILED -> j.status == "failed" || j.status == "cancelled"
            }
        }
    }

    Scaffold(
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        topBar = {
            Surface(
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                tonalElevation = 1.dp
            ) {
                Column(modifier = Modifier.fillMaxWidth()) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .statusBarsPadding()
                            .height(48.dp)
                            .padding(start = 14.dp, end = 6.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "Transfers",
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.SemiBold
                            )
                            val speedLabel = RcloneConfigHelper.formatSpeed(totalLiveSpeed)
                            val subtitle = buildString {
                                append("$activeTotal active • $doneTotal done")
                                if (failedTotal > 0) append(" • $failedTotal attention")
                                if (speedLabel.isNotBlank() && activeTotal > 0) append(" • $speedLabel")
                            }
                            Text(
                                text = subtitle,
                                style = MaterialTheme.typography.labelSmall,
                                color = if (activeTotal > 0) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        IconButton(onClick = { controller.refreshTransfers() }, modifier = Modifier.size(38.dp)) {
                            Icon(Icons.Default.Refresh, contentDescription = "Refresh", modifier = Modifier.size(20.dp))
                        }
                        IconButton(onClick = { controller.clearFinishedTransfers() }, modifier = Modifier.size(38.dp)) {
                            Icon(Icons.Default.CleaningServices, contentDescription = "Clear finished", modifier = Modifier.size(20.dp))
                        }
                    }

                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .horizontalScroll(rememberScrollState())
                            .padding(horizontal = 12.dp, vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        TransferFilter.entries.forEach { entry ->
                            FilterChip(
                                selected = filter == entry,
                                onClick = { filter = entry },
                                label = { Text(entry.label, style = MaterialTheme.typography.labelMedium) },
                                modifier = Modifier.height(30.dp)
                            )
                        }
                    }
                }
            }
        }
    ) { padding ->
        if (filteredBatches.isEmpty() && filteredJobs.isEmpty()) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                contentAlignment = Alignment.Center
            ) {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    modifier = Modifier.padding(28.dp)
                ) {
                    Icon(
                        imageVector = Icons.Default.SwapHoriz,
                        contentDescription = null,
                        tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.45f),
                        modifier = Modifier.size(44.dp)
                    )
                    Spacer(Modifier.height(8.dp))
                    Text(
                        text = if (state.uploadBatches.isEmpty() && state.transfers.isEmpty()) {
                            "No transfers yet. Uploads, folder downloads, copies, and moves appear here."
                        } else {
                            "No ${filter.label.lowercase()} transfers."
                        },
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
        } else {
            LazyColumn(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                items(filteredBatches, key = { "batch:${it.id}" }, contentType = { "batch" }) { batch ->
                    CompactBatchCard(
                        batch = batch,
                        onOpenDetail = { controller.openProgressDetail(ProgressDetailTarget.Batch(batch.id)) },
                        onPause = { controller.pauseUploadBatch(batch.id) },
                        onResume = { controller.resumeUploadBatch(batch.id) },
                        onCancel = { controller.cancelUploadBatch(batch.id) },
                        onRemove = { controller.removeUploadBatch(batch.id) }
                    )
                }

                items(filteredJobs, key = { it.id }, contentType = { "job" }) { job ->
                    CompactTransferJobCard(
                        job = job,
                        onOpenDetail = { controller.openProgressDetail(ProgressDetailTarget.Job(job.id)) },
                        onCancel = { controller.cancelTransfer(job.id) }
                    )
                }
            }
        }
    }
}

@Composable
private fun CompactBatchCard(
    batch: UploadBatch,
    onOpenDetail: () -> Unit,
    onPause: () -> Unit,
    onResume: () -> Unit,
    onCancel: () -> Unit,
    onRemove: () -> Unit
) {
    val (statusLabel, statusBg, statusFg) = when (batch.status) {
        UploadBatchStatus.COMPLETED -> Triple("DONE", MaterialTheme.colorScheme.secondaryContainer, MaterialTheme.colorScheme.onSecondaryContainer)
        UploadBatchStatus.UPLOADING,
        UploadBatchStatus.PREPARING,
        UploadBatchStatus.QUEUED -> Triple(batch.status.name, MaterialTheme.colorScheme.primaryContainer, MaterialTheme.colorScheme.onPrimaryContainer)
        UploadBatchStatus.FAILED,
        UploadBatchStatus.INTERRUPTED -> Triple(batch.status.name, MaterialTheme.colorScheme.errorContainer, MaterialTheme.colorScheme.onErrorContainer)
        else -> Triple(batch.status.name, MaterialTheme.colorScheme.surfaceContainerHighest, MaterialTheme.colorScheme.onSurfaceVariant)
    }
    val kindTag = when {
        batch.isDownload -> "Download"
        batch.sourceKind == UploadSourceKind.SAF_TREE -> "Folder"
        else -> "Upload"
    }

    Card(
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .clickable(onClick = onOpenDetail)
    ) {
        Column(modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
            Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Surface(
                    shape = CircleShape,
                    color = MaterialTheme.colorScheme.primary.copy(alpha = 0.14f),
                    modifier = Modifier.size(32.dp)
                ) {
                    Box(contentAlignment = Alignment.Center) {
                        Icon(
                            imageVector = if (batch.isDownload) Icons.Default.CloudDownload else Icons.Default.CloudUpload,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.primary,
                            modifier = Modifier.size(16.dp)
                        )
                    }
                }
                Spacer(Modifier.width(8.dp))
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "$kindTag • ${batch.title}",
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        text = if (batch.isDownload) {
                            "${batch.srcRemote}:/${batch.srcDir} → ${batch.dstDir}"
                        } else {
                            "To ${batch.dstRemote}:/${batch.remoteRoot}"
                        },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                Spacer(Modifier.width(6.dp))
                StatusBadge(label = statusLabel, containerColor = statusBg, contentColor = statusFg)
                if (batch.isActive) {
                    IconButton(onClick = onPause, modifier = Modifier.size(32.dp)) {
                        Icon(Icons.Default.Pause, contentDescription = "Pause", modifier = Modifier.size(17.dp))
                    }
                    IconButton(onClick = onCancel, modifier = Modifier.size(32.dp)) {
                        Icon(Icons.Default.Cancel, contentDescription = "Cancel", modifier = Modifier.size(17.dp))
                    }
                } else if (batch.canResume) {
                    IconButton(onClick = onResume, modifier = Modifier.size(32.dp)) {
                        Icon(Icons.Default.PlayArrow, contentDescription = "Resume", modifier = Modifier.size(17.dp))
                    }
                    IconButton(onClick = onCancel, modifier = Modifier.size(32.dp)) {
                        Icon(Icons.Default.Cancel, contentDescription = "Cancel", modifier = Modifier.size(17.dp))
                    }
                } else {
                    IconButton(onClick = onRemove, modifier = Modifier.size(32.dp)) {
                        Icon(Icons.Default.Close, contentDescription = "Dismiss", modifier = Modifier.size(17.dp))
                    }
                }
            }

            val frac = batch.progressFraction
            val speedText = RcloneConfigHelper.formatSpeed(batch.speedBytesPerSec)
            val etaText = batch.etaSeconds?.let { "~${RcloneConfigHelper.formatDuration(it)}" }
            val metricsLine = buildList {
                if (batch.totalFiles > 0) {
                    add("${batch.completedFiles}/${batch.totalFiles} files")
                }
                if (batch.totalBytes > 0L) {
                    val pct = frac?.let { " (${(it * 100f).roundToInt()}%)" }.orEmpty()
                    add("${RcloneConfigHelper.formatBytes(batch.aggregateTransferredBytes)} / ${RcloneConfigHelper.formatBytes(batch.totalBytes)}$pct")
                } else if (batch.aggregateTransferredBytes > 0L) {
                    add(RcloneConfigHelper.formatBytes(batch.aggregateTransferredBytes))
                }
                if (speedText.isNotEmpty()) add(speedText)
                if (etaText != null) add(etaText)
            }.joinToString(" • ")

            if (metricsLine.isNotBlank()) {
                Text(
                    text = metricsLine,
                    style = MaterialTheme.typography.labelSmall,
                    color = if (batch.isActive) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }

            if (batch.isActive || batch.status == UploadBatchStatus.PAUSED || batch.status == UploadBatchStatus.INTERRUPTED) {
                if (frac != null && (batch.status != UploadBatchStatus.PREPARING || batch.totalFiles > 0)) {
                    LinearProgressIndicator(progress = { frac }, modifier = Modifier.fillMaxWidth().height(5.dp))
                } else {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth().height(5.dp))
                }
            }

            if (batch.lastError.isNotBlank()) {
                Text(
                    text = batch.lastError,
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.labelSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun CompactTransferJobCard(
    job: TransferJob,
    onOpenDetail: () -> Unit,
    onCancel: () -> Unit
) {
    val (statusBg, statusFg) = when (job.status) {
        "completed" -> MaterialTheme.colorScheme.secondaryContainer to MaterialTheme.colorScheme.onSecondaryContainer
        "running", "pending" -> MaterialTheme.colorScheme.primaryContainer to MaterialTheme.colorScheme.onPrimaryContainer
        "failed" -> MaterialTheme.colorScheme.errorContainer to MaterialTheme.colorScheme.onErrorContainer
        else -> MaterialTheme.colorScheme.surfaceContainerHighest to MaterialTheme.colorScheme.onSurfaceVariant
    }
    val opIcon = when (job.operation.lowercase()) {
        "download" -> Icons.Default.CloudDownload
        "upload" -> Icons.Default.CloudUpload
        "move" -> Icons.AutoMirrored.Filled.DriveFileMove
        else -> Icons.Default.ContentCopy
    }

    Card(
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .clickable(onClick = onOpenDetail)
    ) {
        Column(modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp), verticalArrangement = Arrangement.spacedBy(5.dp)) {
            Row(modifier = Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Surface(
                    shape = CircleShape,
                    color = MaterialTheme.colorScheme.primary.copy(alpha = 0.14f),
                    modifier = Modifier.size(30.dp)
                ) {
                    Box(contentAlignment = Alignment.Center) {
                        Icon(opIcon, contentDescription = null, tint = MaterialTheme.colorScheme.primary, modifier = Modifier.size(16.dp))
                    }
                }
                Spacer(Modifier.width(8.dp))
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "${job.operation.replaceFirstChar { it.uppercase() }} • ${job.srcPath.substringAfterLast('/').ifBlank { job.srcRemote }}",
                        style = MaterialTheme.typography.titleSmall,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                    Text(
                        text = "${job.srcRemote}:${job.srcPath} → ${job.dstRemote}:${job.dstPath}",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                Spacer(Modifier.width(6.dp))
                StatusBadge(label = job.status.uppercase(), containerColor = statusBg, contentColor = statusFg)
                if (job.status == "running" || job.status == "pending") {
                    IconButton(onClick = onCancel, modifier = Modifier.size(32.dp)) {
                        Icon(Icons.Default.Cancel, contentDescription = "Cancel", modifier = Modifier.size(17.dp))
                    }
                }
            }

            val frac = job.progressFraction
            val speedText = RcloneConfigHelper.formatSpeed(job.speedBytesPerSec)
            val etaText = job.etaSeconds?.let { "~${RcloneConfigHelper.formatDuration(it)}" }
            val metricsParts = buildList {
                if (job.totalBytes > 0L) {
                    val pct = frac?.let { " (${(it * 100f).roundToInt()}%)" }.orEmpty()
                    add("${RcloneConfigHelper.formatBytes(job.transferredBytes)} / ${RcloneConfigHelper.formatBytes(job.totalBytes)}$pct")
                } else if (job.transferredBytes > 0L) {
                    add(RcloneConfigHelper.formatBytes(job.transferredBytes))
                }
                if (speedText.isNotEmpty()) {
                    add(if (job.status == "completed") "Avg $speedText" else speedText)
                }
                if (etaText != null) add(etaText)
            }
            if (metricsParts.isNotEmpty()) {
                Text(
                    text = metricsParts.joinToString(" • "),
                    style = MaterialTheme.typography.labelSmall,
                    color = if (job.status == "running") MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }

            if (job.status == "running" || job.status == "pending") {
                if (frac != null && job.status == "running") {
                    LinearProgressIndicator(progress = { frac }, modifier = Modifier.fillMaxWidth().height(5.dp))
                } else {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth().height(5.dp))
                }
            }

            if (job.error.isNotBlank()) {
                Text(
                    text = job.error,
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.labelSmall,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
    }
}

@Composable
private fun StatusBadge(
    label: String,
    containerColor: Color,
    contentColor: Color
) {
    Surface(
        color = containerColor,
        shape = RoundedCornerShape(6.dp)
    ) {
        Text(
            text = label,
            color = contentColor,
            style = MaterialTheme.typography.labelSmall,
            fontWeight = FontWeight.SemiBold,
            maxLines = 1,
            softWrap = false,
            modifier = Modifier.padding(horizontal = 7.dp, vertical = 2.dp)
        )
    }
}
