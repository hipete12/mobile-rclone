package com.mobilerclone.ui

import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.mobilerclone.cache.BackgroundCacheStatus
import com.mobilerclone.cache.FolderCacheStatus
import com.mobilerclone.cache.ImageCompressionAlgorithm
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.cache.VideoCompressionAlgorithm
import com.mobilerclone.rclone.RcloneConfigHelper
import kotlin.math.roundToInt

@Composable
fun MediaCacheSettingsDialog(
    initialConfig: MediaCacheConfig,
    currentFolderStatus: FolderCacheStatus?,
    backgroundStatus: BackgroundCacheStatus = BackgroundCacheStatus(),
    currentFolderLabel: String,
    onDismiss: () -> Unit,
    onSave: (MediaCacheConfig) -> Unit,
    onSyncNow: () -> Unit,
    onClearCurrentFolder: () -> Unit
) {
    var enabled by remember(initialConfig) { mutableStateOf(initialConfig.enabled) }
    var backgroundCrawl by remember(initialConfig) { mutableStateOf(initialConfig.backgroundCrawlEnabled) }
    var imageAlgorithm by remember(initialConfig) { mutableStateOf(initialConfig.imageAlgorithm) }
    var imageQuality by remember(initialConfig) { mutableIntStateOf(initialConfig.imageQualityPercent) }
    var imageMaxDim by remember(initialConfig) { mutableIntStateOf(initialConfig.imageMaxDimensionPx) }
    var videoAlgorithm by remember(initialConfig) { mutableStateOf(initialConfig.videoAlgorithm) }
    var videoQuality by remember(initialConfig) { mutableIntStateOf(initialConfig.videoQualityPercent) }
    var videoMaxWidth by remember(initialConfig) { mutableIntStateOf(initialConfig.videoMaxWidthPx) }
    var maxVideoMb by remember(initialConfig) { mutableIntStateOf(initialConfig.maxVideoSourceSizeMb) }
    var preferCached by remember(initialConfig) { mutableStateOf(initialConfig.preferCachedWhenOpening) }
    var showHidden by remember(initialConfig) { mutableStateOf(initialConfig.showHiddenCacheFolders) }

    val imageDimChoices = listOf(720 to "720px", 1080 to "1080px", 1440 to "1440px", 2160 to "4K", 0 to "Original")
    val videoResChoices = listOf(480 to "480p", 720 to "720p", 1080 to "1080p")
    val maxVideoMbChoices = listOf(25 to "25 MB", 50 to "50 MB", 100 to "100 MB", 250 to "250 MB", 0 to "No limit")

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Folder Media Cache (.img)") },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                // Master enable switch
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Enable .img media caching",
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold
                        )
                        Text(
                            text = "Keeps originals untouched and stores compressed previews/posters in a hidden .img folder for faster browsing.",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Spacer(Modifier.width(8.dp))
                    Switch(checked = enabled, onCheckedChange = { enabled = it })
                }

                // Background queue switch
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Cache visited folders & subfolders in background",
                            style = MaterialTheme.typography.bodyMedium
                        )
                        Text(
                            text = if (backgroundStatus.isRunning) {
                                val target = if (backgroundStatus.activePath.isBlank()) {
                                    "${backgroundStatus.activeRemote}:/"
                                } else {
                                    "${backgroundStatus.activeRemote}:/${backgroundStatus.activePath}"
                                }
                                "Running while app is open: $target (${backgroundStatus.queuedFolders} queued)"
                            } else {
                                "Runs while app is open; currently open folder is always prioritized"
                            },
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Spacer(Modifier.width(8.dp))
                    Switch(checked = backgroundCrawl, onCheckedChange = { backgroundCrawl = it })
                }

                // Current folder stats card
                currentFolderStatus?.let { status ->
                    if (status.cachedItemCount > 0 || status.readOnlySkipped) {
                        Card(
                            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceVariant),
                            modifier = Modifier.fillMaxWidth()
                        ) {
                            Column(
                                modifier = Modifier.padding(10.dp),
                                verticalArrangement = Arrangement.spacedBy(4.dp)
                            ) {
                                Text(
                                    text = "Current folder: $currentFolderLabel",
                                    style = MaterialTheme.typography.labelMedium,
                                    fontWeight = FontWeight.SemiBold
                                )
                                if (status.readOnlySkipped) {
                                    Text(
                                        text = "Remote appears read-only — .img creation was skipped.",
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.error
                                    )
                                } else {
                                    Text(
                                        text = "${status.cachedItemCount} item(s) in .img (${RcloneConfigHelper.formatBytes(status.totalCachedBytes)} added) • originals ${RcloneConfigHelper.formatBytes(status.totalOriginalBytes)} untouched • ~${RcloneConfigHelper.formatBytes(status.savedBytes)} bandwidth saved per view",
                                        style = MaterialTheme.typography.bodySmall
                                    )
                                }
                            }
                        }
                    }
                }

                HorizontalDivider()

                // --- Image Compression ---
                Text(
                    text = "Image Compression",
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold
                )
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    ImageCompressionAlgorithm.entries.forEach { algo ->
                        FilterChip(
                            selected = imageAlgorithm == algo,
                            onClick = { imageAlgorithm = algo },
                            label = { Text(algo.displayName) }
                        )
                    }
                }

                if (!imageAlgorithm.isLossless || imageAlgorithm == ImageCompressionAlgorithm.WEBP_LOSSLESS) {
                    Column {
                        Text(
                            text = if (imageAlgorithm == ImageCompressionAlgorithm.WEBP_LOSSLESS) {
                                "Compression effort: $imageQuality%"
                            } else {
                                "Image quality: $imageQuality% (${qualityDescription(imageQuality)})"
                            },
                            style = MaterialTheme.typography.labelMedium
                        )
                        Slider(
                            value = imageQuality.toFloat(),
                            onValueChange = { imageQuality = it.roundToInt() },
                            valueRange = MediaCacheConfig.MIN_QUALITY_PERCENT.toFloat()..MediaCacheConfig.MAX_QUALITY_PERCENT.toFloat()
                        )
                    }
                }

                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(
                        text = "Max image dimension",
                        style = MaterialTheme.typography.labelMedium
                    )
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .horizontalScroll(rememberScrollState()),
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        imageDimChoices.forEach { (dim, label) ->
                            FilterChip(
                                selected = imageMaxDim == dim,
                                onClick = { imageMaxDim = dim },
                                label = { Text(label) }
                            )
                        }
                    }
                }

                HorizontalDivider()

                // --- Video Compression ---
                Text(
                    text = "Video Compression",
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold
                )
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .horizontalScroll(rememberScrollState()),
                    horizontalArrangement = Arrangement.spacedBy(6.dp)
                ) {
                    VideoCompressionAlgorithm.entries.forEach { algo ->
                        FilterChip(
                            selected = videoAlgorithm == algo,
                            onClick = { videoAlgorithm = algo },
                            label = { Text(algo.displayName) }
                        )
                    }
                }

                if (videoAlgorithm.transcodesFullVideo) {
                    Column {
                        Text(
                            text = "Video bitrate target: $videoQuality% (${qualityDescription(videoQuality)})",
                            style = MaterialTheme.typography.labelMedium
                        )
                        Slider(
                            value = videoQuality.toFloat(),
                            onValueChange = { videoQuality = it.roundToInt() },
                            valueRange = MediaCacheConfig.MIN_QUALITY_PERCENT.toFloat()..MediaCacheConfig.MAX_QUALITY_PERCENT.toFloat()
                        )
                    }

                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(
                            text = "Max video resolution",
                            style = MaterialTheme.typography.labelMedium
                        )
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .horizontalScroll(rememberScrollState()),
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            videoResChoices.forEach { (res, label) ->
                                FilterChip(
                                    selected = videoMaxWidth == res,
                                    onClick = { videoMaxWidth = res },
                                    label = { Text(label) }
                                )
                            }
                        }
                    }

                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        Text(
                            text = "Max source size to transcode (larger videos still get fast streamed poster thumbnails)",
                            style = MaterialTheme.typography.labelMedium
                        )
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .horizontalScroll(rememberScrollState()),
                            horizontalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            maxVideoMbChoices.forEach { (mb, label) ->
                                FilterChip(
                                    selected = maxVideoMb == mb,
                                    onClick = { maxVideoMb = mb },
                                    label = { Text(label) }
                                )
                            }
                        }
                    }
                } else {
                    Text(
                        text = "Extracts a compressed video poster via HTTP byte-range streaming without downloading the full video.",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }

                HorizontalDivider()

                // --- Behavior ---
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text("Prefer cached .img when opening", style = MaterialTheme.typography.bodyMedium)
                        Text(
                            "Open compressed preview on tap; full original remains available in ⋮ menu",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Spacer(Modifier.width(8.dp))
                    Switch(checked = preferCached, onCheckedChange = { preferCached = it })
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text("Show hidden .img folders", style = MaterialTheme.typography.bodyMedium)
                        Text(
                            "Display .img cache folders in explorer (never recursively cached)",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    Spacer(Modifier.width(8.dp))
                    Switch(checked = showHidden, onCheckedChange = { showHidden = it })
                }

                // Current folder manual controls
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    OutlinedButton(
                        onClick = {
                            onSave(
                                MediaCacheConfig(
                                    enabled = true,
                                    imageAlgorithm = imageAlgorithm,
                                    imageQualityPercent = imageQuality,
                                    imageMaxDimensionPx = imageMaxDim,
                                    videoAlgorithm = videoAlgorithm,
                                    videoQualityPercent = videoQuality,
                                    videoMaxWidthPx = videoMaxWidth,
                                    maxVideoSourceSizeMb = maxVideoMb,
                                    preferCachedWhenOpening = preferCached,
                                    showHiddenCacheFolders = showHidden,
                                    backgroundCrawlEnabled = backgroundCrawl
                                ).normalized()
                            )
                            onSyncNow()
                        },
                        modifier = Modifier.weight(1f)
                    ) {
                        Text("Sync Folder")
                    }
                    OutlinedButton(
                        onClick = {
                            onDismiss()
                            onClearCurrentFolder()
                        },
                        modifier = Modifier.weight(1f)
                    ) {
                        Text("Clear .img", color = MaterialTheme.colorScheme.error)
                    }
                }
                Spacer(Modifier.height(2.dp))
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    onSave(
                        MediaCacheConfig(
                            enabled = enabled,
                            imageAlgorithm = imageAlgorithm,
                            imageQualityPercent = imageQuality,
                            imageMaxDimensionPx = imageMaxDim,
                            videoAlgorithm = videoAlgorithm,
                            videoQualityPercent = videoQuality,
                            videoMaxWidthPx = videoMaxWidth,
                            maxVideoSourceSizeMb = maxVideoMb,
                            preferCachedWhenOpening = preferCached,
                            showHiddenCacheFolders = showHidden,
                            backgroundCrawlEnabled = backgroundCrawl
                        ).normalized()
                    )
                }
            ) {
                Text("Save")
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        }
    )
}

private fun qualityDescription(percent: Int): String = when {
    percent <= 30 -> "Smallest files"
    percent <= 55 -> "Compact"
    percent <= 75 -> "Balanced"
    else -> "High quality"
}
