package com.mobilerclone.ui

import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.DeleteSweep
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.cache.BackgroundCacheStatus
import com.mobilerclone.cache.FolderCacheStatus
import com.mobilerclone.cache.ImageCompressionAlgorithm
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.cache.VideoCompressionAlgorithm
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.components.ChoiceChips
import com.mobilerclone.ui.components.EqualGrid
import com.mobilerclone.ui.components.FieldFrame
import com.mobilerclone.ui.components.FullScreenDialog
import com.mobilerclone.ui.components.SliderRow
import com.mobilerclone.ui.components.SwitchRow
import com.mobilerclone.ui.components.TonalButton
import com.mobilerclone.ui.explorer.counted
import kotlin.math.roundToInt

/** Settings of the small copies kept in a hidden `.img` folder next to pictures and videos. */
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
    var config by remember(initialConfig) { mutableStateOf(initialConfig) }
    var imageQuality by remember(initialConfig) { mutableIntStateOf(initialConfig.imageQualityPercent) }
    var videoQuality by remember(initialConfig) { mutableIntStateOf(initialConfig.videoQualityPercent) }
    fun result() = config.copy(imageQualityPercent = imageQuality, videoQualityPercent = videoQuality)

    FullScreenDialog(
        title = "Media cache",
        onDismissRequest = onDismiss,
        confirmLabel = "Save",
        onConfirm = { onSave(result().normalized()) }
    ) {
        // Takes the initial focus, which would otherwise go to the first slider and scroll down to it.
        Column(Modifier.focusable()) {
            SwitchRow(
                "Keep small copies of pictures and videos",
                config.enabled,
                { config = config.copy(enabled = it) },
                supporting = "They go into a hidden .img folder next to your files, so previews load faster. " +
                    "Your own files are never changed."
            )
            SwitchRow(
                "Continue in the background",
                config.backgroundCrawlEnabled,
                { config = config.copy(backgroundCrawlEnabled = it) },
                supporting = backgroundText(backgroundStatus)
            )
        }

        HorizontalDivider()
        Section("This folder") {
            CurrentFolder(
                label = currentFolderLabel,
                status = currentFolderStatus,
                onSyncNow = {
                    onSave(result().copy(enabled = true).normalized())
                    onSyncNow()
                },
                onClear = {
                    onDismiss()
                    onClearCurrentFolder()
                }
            )
        }

        HorizontalDivider()
        Section("Pictures") {
            Choice("Format", ImageCompressionAlgorithm.entries, config.imageAlgorithm, ::imageFormatName) {
                config = config.copy(imageAlgorithm = it)
            }
            if (config.imageAlgorithm == ImageCompressionAlgorithm.WEBP_LOSSLESS) {
                QualitySlider("Compression effort", "$imageQuality%", imageQuality) { imageQuality = it }
            } else if (!config.imageAlgorithm.isLossless) {
                QualitySlider("Quality", "$imageQuality%, ${qualityName(imageQuality)}", imageQuality) { imageQuality = it }
            }
            Choice("Longest side", listOf(720, 1080, 1440, 2160, 0), config.imageMaxDimensionPx, ::imageSizeName) {
                config = config.copy(imageMaxDimensionPx = it)
            }
        }

        HorizontalDivider()
        Section("Videos") {
            Choice(
                "Format", VideoCompressionAlgorithm.entries, config.videoAlgorithm, ::videoFormatName,
                help = if (config.videoAlgorithm.transcodesFullVideo) {
                    null
                } else {
                    "Saves one still picture per video, without downloading the whole video."
                }
            ) { config = config.copy(videoAlgorithm = it) }
            if (config.videoAlgorithm.transcodesFullVideo) {
                QualitySlider("Quality", "$videoQuality%, ${qualityName(videoQuality)}", videoQuality) { videoQuality = it }
                Choice("Largest width", listOf(480, 720, 1080), config.videoMaxWidthPx, { "${it}p" }) {
                    config = config.copy(videoMaxWidthPx = it)
                }
                Choice(
                    "Convert videos up to", listOf(25, 50, 100, 250, 0), config.maxVideoSourceSizeMb,
                    { if (it == 0) "No limit" else "$it MB" },
                    help = "Larger videos only get a still picture."
                ) { config = config.copy(maxVideoSourceSizeMb = it) }
            }
        }

        HorizontalDivider()
        Column {
            SwitchRow(
                "Open the small copy first",
                config.preferCachedWhenOpening,
                { config = config.copy(preferCachedWhenOpening = it) },
                supporting = "The original stays available in the menu of each file."
            )
            SwitchRow(
                "Show .img folders",
                config.showHiddenCacheFolders,
                { config = config.copy(showHiddenCacheFolders = it) },
                supporting = "Lists the hidden folders with the small copies. They are never cached themselves."
            )
        }
    }
}

@Composable
private fun Section(title: String, content: @Composable ColumnScope.() -> Unit) =
    Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
        Text(title, style = MaterialTheme.typography.titleMedium, modifier = Modifier.semantics { heading() })
        content()
    }

@Composable
private fun <T> Choice(
    label: String,
    options: List<T>,
    selected: T,
    name: (T) -> String,
    help: String? = null,
    onSelect: (T) -> Unit
) = FieldFrame(label, help = help) { ChoiceChips(options, selected, onSelect, name) }

@Composable
private fun QualitySlider(label: String, valueText: String, value: Int, onChange: (Int) -> Unit) = SliderRow(
    label = label,
    valueText = valueText,
    value = value.toFloat(),
    onValueChange = { onChange(it.roundToInt()) },
    valueRange = MediaCacheConfig.MIN_QUALITY_PERCENT.toFloat()..MediaCacheConfig.MAX_QUALITY_PERCENT.toFloat()
)

@Composable
private fun CurrentFolder(label: String, status: FolderCacheStatus?, onSyncNow: () -> Unit, onClear: () -> Unit) {
    val muted = MaterialTheme.colorScheme.onSurfaceVariant
    Column {
        Text(label, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
        if (status != null && status.readOnlySkipped) {
            Text(
                "Nothing is cached here because this storage is read-only.",
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error
            )
        } else if (status != null && status.cachedItemCount > 0) {
            Text(
                "${counted(status.cachedItemCount, "file")} cached. The copies take " +
                    "${RcloneConfigHelper.formatBytes(status.totalCachedBytes)}, the originals " +
                    "${RcloneConfigHelper.formatBytes(status.totalOriginalBytes)}. Saves about " +
                    "${RcloneConfigHelper.formatBytes(status.savedBytes)} per view.",
                style = MaterialTheme.typography.bodySmall,
                color = muted
            )
        } else {
            Text("Nothing cached here yet.", style = MaterialTheme.typography.bodySmall, color = muted)
        }
    }
    EqualGrid(items = listOf(true, false), minCellWidth = 140.dp * LocalDensity.current.fontScale) { sync, modifier ->
        if (sync) {
            TonalButton("Cache now", onSyncNow, modifier, icon = Icons.Outlined.Sync)
        } else {
            TonalButton("Clear cache", onClear, modifier, icon = Icons.Outlined.DeleteSweep, danger = true)
        }
    }
}

private fun backgroundText(status: BackgroundCacheStatus): String {
    if (!status.isRunning) return "Also caches visited folders and their subfolders while the app is open. The open folder goes first."
    val waiting = if (status.queuedFolders > 0) " ${counted(status.queuedFolders, "folder")} waiting." else ""
    return "Now caching ${status.activeRemote}:/${status.activePath}.$waiting"
}

private fun imageFormatName(algorithm: ImageCompressionAlgorithm): String = when (algorithm) {
    ImageCompressionAlgorithm.WEBP_LOSSY -> "WebP lossy"
    ImageCompressionAlgorithm.JPEG -> "JPEG"
    ImageCompressionAlgorithm.WEBP_LOSSLESS -> "WebP lossless"
    ImageCompressionAlgorithm.PNG -> "PNG lossless"
}

private fun videoFormatName(algorithm: VideoCompressionAlgorithm): String = when (algorithm) {
    VideoCompressionAlgorithm.H264_AVC -> "H.264 (AVC)"
    VideoCompressionAlgorithm.H265_HEVC -> "H.265 (HEVC), smaller"
    VideoCompressionAlgorithm.THUMBNAIL_ONLY -> "Poster only, fast"
}

private fun imageSizeName(pixels: Int): String = when (pixels) {
    0 -> "Original"
    2160 -> "4K"
    else -> "$pixels px"
}

private fun qualityName(percent: Int): String = when {
    percent <= 30 -> "smallest files"
    percent <= 55 -> "compact"
    percent <= 75 -> "balanced"
    else -> "high quality"
}
