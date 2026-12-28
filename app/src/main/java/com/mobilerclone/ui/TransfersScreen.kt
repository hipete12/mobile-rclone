package com.mobilerclone.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material.icons.filled.CleaningServices
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.upload.UploadBatch
import com.mobilerclone.upload.UploadBatchStatus
import com.mobilerclone.upload.UploadSourceKind
import kotlinx.coroutines.delay
import kotlin.math.roundToInt

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TransfersScreen(
    state: MainUiState,
    controller: MainController
) {
    // Poll transfer queue every 750ms while any transfer is active for smooth progress & speed updates.
    val hasActive = state.transfers.any { it.status == "running" || it.status == "pending" } ||
        state.uploadBatches.any { it.isActive }
    LaunchedEffect(hasActive) {
        controller.refreshTransfers()
        while (hasActive) {
            delay(750)
            controller.refreshTransfers()
        }
    }

    Scaffold(
        contentWindowInsets = androidx.compose.foundation.layout.WindowInsets(0, 0, 0, 0),
        topBar = {
            TopAppBar(
                windowInsets = androidx.compose.foundation.layout.WindowInsets(0, 0, 0, 0),
                title = { Text("Transfers") },
                actions = {
                    IconButton(onClick = { controller.refreshTransfers() }) {
                        Icon(Icons.Default.Refresh, contentDescription = "Refresh transfers")
                    }
                    IconButton(onClick = { controller.clearFinishedTransfers() }) {
                        Icon(Icons.Default.CleaningServices, contentDescription = "Clear finished")
                    }
                }
            )
        }
    ) { padding ->
        if (state.uploadBatches.isEmpty() && state.transfers.isEmpty()) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    "No transfers yet. Upload, download, copy, or move files to track live progress and speed here.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(24.dp)
                )
            }
        } else {
            LazyColumn(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                contentPadding = PaddingValues(12.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                items(state.uploadBatches, key = { "batch:${it.id}" }) { batch ->
                    UploadBatchCard(
                        batch = batch,
                        onPause = { controller.pauseUploadBatch(batch.id) },
                        onResume = { controller.resumeUploadBatch(batch.id) },
                        onCancel = { controller.cancelUploadBatch(batch.id) },
                        onRemove = { controller.removeUploadBatch(batch.id) }
                    )
                }

                items(state.transfers, key = { it.id }) { job ->
                    Card(modifier = Modifier.fillMaxWidth()) {
                        Column(modifier = Modifier.padding(14.dp)) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Text(
                                    text = "${job.operation.uppercase()} • ${if (job.isDir) "Folder" else "File"}",
                                    fontWeight = FontWeight.SemiBold,
                                    modifier = Modifier.weight(1f)
                                )
                                AssistChip(onClick = {}, label = { Text(job.status.uppercase()) })
                                if (job.status == "running" || job.status == "pending") {
                                    IconButton(onClick = { controller.cancelTransfer(job.id) }) {
                                        Icon(Icons.Default.Cancel, contentDescription = "Cancel")
                                    }
                                }
                            }
                            Spacer(Modifier.height(4.dp))
                            Text(
                                text = "From: ${job.srcRemote}:${job.srcPath}",
                                style = MaterialTheme.typography.bodySmall
                            )
                            Text(
                                text = "To: ${job.dstRemote}:${job.dstPath}",
                                style = MaterialTheme.typography.bodySmall
                            )

                            val speedText = RcloneConfigHelper.formatSpeed(job.speedBytesPerSec)
                            val frac = job.progressFraction
                            val etaText = job.etaSeconds?.let { "~${RcloneConfigHelper.formatDuration(it)} left" }
                            val metricsParts = buildList {
                                if (job.totalBytes > 0L) {
                                    add("${RcloneConfigHelper.formatBytes(job.transferredBytes)} / ${RcloneConfigHelper.formatBytes(job.totalBytes)}")
                                    if (frac != null) {
                                        add("${(frac * 100f).roundToInt()}%")
                                    }
                                } else if (job.transferredBytes > 0L) {
                                    add(RcloneConfigHelper.formatBytes(job.transferredBytes))
                                }
                                if (speedText.isNotEmpty()) {
                                    add(if (job.status == "completed") "Avg $speedText" else speedText)
                                }
                                if (etaText != null) {
                                    add(etaText)
                                }
                            }

                            if (metricsParts.isNotEmpty()) {
                                Spacer(Modifier.height(6.dp))
                                Text(
                                    text = metricsParts.joinToString(" • "),
                                    style = MaterialTheme.typography.labelMedium,
                                    color = if (job.status == "running") {
                                        MaterialTheme.colorScheme.primary
                                    } else {
                                        MaterialTheme.colorScheme.onSurfaceVariant
                                    }
                                )
                            }

                            if (job.status == "running" || job.status == "pending") {
                                Spacer(Modifier.height(6.dp))
                                if (frac != null && job.status == "running") {
                                    LinearProgressIndicator(
                                        progress = { frac },
                                        modifier = Modifier.fillMaxWidth()
                                    )
                                } else {
                                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                                }
                            }

                            if (job.error.isNotBlank()) {
                                Spacer(Modifier.height(4.dp))
                                Text(
                                    text = job.error,
                                    color = MaterialTheme.colorScheme.error,
                                    style = MaterialTheme.typography.bodySmall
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
private fun UploadBatchCard(
    batch: UploadBatch,
    onPause: () -> Unit,
    onResume: () -> Unit,
    onCancel: () -> Unit,
    onRemove: () -> Unit
) {
    val kindLabel = when (batch.sourceKind) {
        UploadSourceKind.SAF_TREE -> "Folder"
        UploadSourceKind.SAF_FILES -> "Files"
        UploadSourceKind.LOCAL_ENTRIES -> "Device"
    }
    Card(modifier = Modifier.fillMaxWidth()) {
        Column(modifier = Modifier.padding(14.dp)) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    text = "UPLOAD ($kindLabel) • ${batch.title}",
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                AssistChip(onClick = {}, label = { Text(batch.status.name) })
                if (batch.isActive) {
                    IconButton(onClick = onPause) {
                        Icon(Icons.Default.Pause, contentDescription = "Pause upload")
                    }
                    IconButton(onClick = onCancel) {
                        Icon(Icons.Default.Cancel, contentDescription = "Cancel upload")
                    }
                } else if (batch.canResume) {
                    IconButton(onClick = onResume) {
                        Icon(Icons.Default.PlayArrow, contentDescription = "Resume upload")
                    }
                    IconButton(onClick = onCancel) {
                        Icon(Icons.Default.Cancel, contentDescription = "Cancel upload")
                    }
                } else {
                    IconButton(onClick = onRemove) {
                        Icon(Icons.Default.Close, contentDescription = "Dismiss")
                    }
                }
            }

            Spacer(Modifier.height(4.dp))
            Text(
                text = "To: ${batch.dstRemote}:${batch.remoteRoot.ifBlank { "/" }}",
                style = MaterialTheme.typography.bodySmall,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )

            val fileSummary = when (batch.status) {
                UploadBatchStatus.PREPARING ->
                    if (batch.totalFiles > 0) {
                        "Preparing ${batch.stagedFiles}/${batch.totalFiles} files…"
                    } else {
                        batch.statusDetail.ifBlank { "Scanning folder…" }
                    }
                else -> buildString {
                    append("${batch.completedFiles}/${batch.totalFiles} files uploaded")
                    if (batch.failedFiles > 0) {
                        append(" • ${batch.failedFiles} failed")
                    }
                }
            }
            Spacer(Modifier.height(4.dp))
            Text(
                text = fileSummary,
                style = MaterialTheme.typography.bodyMedium,
                fontWeight = FontWeight.Medium,
                color = if (batch.status == UploadBatchStatus.INTERRUPTED || batch.status == UploadBatchStatus.FAILED) {
                    MaterialTheme.colorScheme.error
                } else {
                    MaterialTheme.colorScheme.primary
                }
            )

            if (batch.activeFileName.isNotBlank() && batch.status == UploadBatchStatus.UPLOADING) {
                Text(
                    text = "Current: ${batch.activeFileName}",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }

            val frac = batch.progressFraction
            val speedText = RcloneConfigHelper.formatSpeed(batch.speedBytesPerSec)
            val etaText = batch.etaSeconds?.let { "~${RcloneConfigHelper.formatDuration(it)} left" }
            val metricParts = buildList {
                if (batch.totalBytes > 0L) {
                    add("${RcloneConfigHelper.formatBytes(batch.aggregateTransferredBytes)} / ${RcloneConfigHelper.formatBytes(batch.totalBytes)}")
                    if (frac != null) add("${(frac * 100f).roundToInt()}%")
                } else if (batch.aggregateTransferredBytes > 0L) {
                    add(RcloneConfigHelper.formatBytes(batch.aggregateTransferredBytes))
                }
                if (speedText.isNotEmpty()) add(speedText)
                if (etaText != null) add(etaText)
            }
            if (metricParts.isNotEmpty()) {
                Spacer(Modifier.height(4.dp))
                Text(
                    text = metricParts.joinToString(" • "),
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }

            if (batch.isActive || batch.status == UploadBatchStatus.PAUSED || batch.status == UploadBatchStatus.INTERRUPTED) {
                Spacer(Modifier.height(6.dp))
                if (frac != null && (batch.status != UploadBatchStatus.PREPARING || batch.totalFiles > 0)) {
                    LinearProgressIndicator(
                        progress = { frac },
                        modifier = Modifier.fillMaxWidth()
                    )
                } else {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }
            }

            if (batch.lastError.isNotBlank()) {
                Spacer(Modifier.height(4.dp))
                Text(
                    text = batch.lastError,
                    color = MaterialTheme.colorScheme.error,
                    style = MaterialTheme.typography.bodySmall
                )
            }
        }
    }
}

