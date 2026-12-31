package com.mobilerclone.ui

import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.DeleteSweep
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.cache.BackgroundCacheStatus
import com.mobilerclone.cache.CacheLocation
import com.mobilerclone.cache.FolderCacheStatus
import com.mobilerclone.cache.ImageCompressionAlgorithm
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.cache.VideoCompressionAlgorithm
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.ChoiceChips
import com.mobilerclone.ui.components.EqualGrid
import com.mobilerclone.ui.components.FieldFrame
import com.mobilerclone.ui.components.FullScreenDialog
import com.mobilerclone.ui.components.NumberRow
import com.mobilerclone.ui.components.SliderRow
import com.mobilerclone.ui.components.SwitchRow
import com.mobilerclone.ui.components.TonalButton
import com.mobilerclone.ui.components.parseCount
import com.mobilerclone.ui.explorer.counted
import kotlin.math.roundToInt

/** Settings of the small copies kept in a hidden `.img` folder next to pictures and videos. */
@Composable
fun MediaCacheSettingsDialog(
    initialConfig: MediaCacheConfig,
    currentFolderStatus: FolderCacheStatus?,
    backgroundStatus: BackgroundCacheStatus = BackgroundCacheStatus(),
    currentRemote: String,
    currentPath: String,
    isOnThisDevice: Boolean,
    onlineRemotes: List<String>,
    onDismiss: () -> Unit,
    onSave: (MediaCacheConfig) -> Unit,
    onSyncNow: () -> Unit,
    onRefreshAll: () -> Unit,
    onClearCurrentFolder: () -> Unit
) {
    var config by remember(initialConfig) { mutableStateOf(initialConfig) }
    var parallelText by remember(initialConfig) { mutableStateOf("${initialConfig.parallelJobs}") }
    val parallelRange = 1..MediaCacheConfig.MAX_PARALLEL_JOBS
    val parallelJobs = parseCount(parallelText, parallelRange)
    fun result() = config.copy(parallelJobs = parallelJobs ?: config.parallelJobs)

    FullScreenDialog(
        title = "Media cache",
        onDismissRequest = onDismiss,
        confirmLabel = "Save",
        confirmEnabled = parallelJobs != null,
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
            NumberRow(
                label = "Files to convert at once",
                text = parallelText,
                onTextChange = { parallelText = it },
                range = parallelRange,
                sliderMax = MediaCacheConfig.SLIDER_PARALLEL_JOBS,
                many = MANY_CONVERSIONS,
                modifier = Modifier.padding(top = 8.dp),
                help = CONVERSIONS_HELP
            )
        }

        val folderChosen = config.covers(currentRemote, currentPath)
        fun withThisFolder(config: MediaCacheConfig) =
            if (folderChosen) config else config.copy(locations = config.locations + CacheLocation(currentRemote, currentPath))

        HorizontalDivider()
        Section("Where to cache") {
            CachePlaces(config, onlineRemotes, onChange = { config = it })
            if (!folderChosen && !isOnThisDevice) {
                TonalButton("Add the open folder", { config = withThisFolder(config) }, icon = Icons.Outlined.Add)
            }
        }

        HorizontalDivider()
        Section("This folder") {
            CurrentFolder(
                label = "$currentRemote:/$currentPath",
                status = currentFolderStatus,
                isOnThisDevice = isOnThisDevice,
                isChosen = folderChosen,
                onSyncNow = {
                    onSave(withThisFolder(result()).copy(enabled = true).normalized())
                    onSyncNow()
                },
                onRefreshAll = {
                    onSave(result().copy(enabled = true).normalized())
                    onRefreshAll()
                },
                onClear = {
                    onDismiss()
                    onClearCurrentFolder()
                }
            )
        }

        HorizontalDivider()
        FormatSettings(config, onChange = { config = it })

        HorizontalDivider()
        Column {
            SwitchRow(
                "Open the small copy of pictures first",
                config.prefersCopy(video = false),
                { config = config.copy(preferCachedWhenOpening = it) }
            )
            SwitchRow(
                "Open the small copy of videos first",
                config.prefersCopy(video = true),
                { config = config.copy(preferCachedVideos = it) },
                supporting = COPIES_FIRST_HELP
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

/** Only the settings that decide what the copies look like. */
@Composable
internal fun MediaFormatsDialog(initialConfig: MediaCacheConfig, onDismiss: () -> Unit, onSave: (MediaCacheConfig) -> Unit) {
    var config by remember(initialConfig) { mutableStateOf(initialConfig) }
    FullScreenDialog(
        title = "Formats and quality",
        onDismissRequest = onDismiss,
        confirmLabel = "Save",
        onConfirm = { onSave(config.normalized()) }
    ) {
        Text(
            "For copies that are made from now on. Copies made with other settings are kept and used until you " +
                "choose Refresh all copies for a folder.",
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            // Takes the initial focus, which would otherwise go to a slider.
            modifier = Modifier.focusable()
        )
        FormatSettings(config, onChange = { config = it })
    }
}

@Composable
private fun FormatSettings(config: MediaCacheConfig, onChange: (MediaCacheConfig) -> Unit) {
    Section("Pictures") {
        val quality = config.imageQualityPercent
        val setQuality = { percent: Int -> onChange(config.copy(imageQualityPercent = percent)) }
        Choice("Format", ImageCompressionAlgorithm.entries, config.imageAlgorithm, ::imageFormatName) {
            onChange(config.copy(imageAlgorithm = it))
        }
        if (config.imageAlgorithm == ImageCompressionAlgorithm.WEBP_LOSSLESS) {
            QualitySlider("Compression effort", "$quality%", quality, setQuality)
        } else if (!config.imageAlgorithm.isLossless) {
            QualitySlider("Quality", "$quality%, ${qualityName(quality)}", quality, setQuality)
        }
        Choice("Longest side", listOf(720, 1080, 1440, 2160, 0), config.imageMaxDimensionPx, ::imageSizeName) {
            onChange(config.copy(imageMaxDimensionPx = it))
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
        ) { onChange(config.copy(videoAlgorithm = it)) }
        if (config.videoAlgorithm.transcodesFullVideo) {
            val quality = config.videoQualityPercent
            QualitySlider("Quality", "$quality%, ${qualityName(quality)}", quality) {
                onChange(config.copy(videoQualityPercent = it))
            }
            Choice("Largest width", listOf(480, 720, 1080), config.videoMaxWidthPx, { "${it}p" }) {
                onChange(config.copy(videoMaxWidthPx = it))
            }
            Choice(
                "Convert videos up to", listOf(25, 50, 100, 250, 0), config.maxVideoSourceSizeMb,
                { if (it == 0) "No limit" else "$it MB" },
                help = "Larger videos only get a still picture."
            ) { onChange(config.copy(maxVideoSourceSizeMb = it)) }
        }
    }
}

/** Which remotes and folders get small copies. Files on this device never do. */
@Composable
internal fun CachePlaces(config: MediaCacheConfig, onlineRemotes: List<String>, onChange: (MediaCacheConfig) -> Unit) {
    ChoiceChips(
        listOf(true, false), config.allRemotes, { onChange(config.copy(allRemotes = it)) },
        { if (it) "All online remotes" else "Only chosen places" }
    )
    Text(
        "Files on this device are never cached.",
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant
    )
    if (config.allRemotes) return
    Column {
        // Places on a remote that was removed or renamed stay visible, so they can be removed too.
        val saved = config.locations.filter { it.path.isBlank() }.map { it.remote }
        for (remote in (onlineRemotes + saved).distinct()) {
            val whole = CacheLocation(remote)
            SwitchRow(remote, whole in config.locations, { on ->
                onChange(config.copy(locations = if (on) config.locations + whole else config.locations - whole))
            })
        }
        for (place in config.locations.filter { it.path.isNotBlank() }) {
            val label = "${place.remote}:/${place.path}"
            Row(verticalAlignment = Alignment.CenterVertically) {
                Icon(AppIcons.Folder, contentDescription = null, tint = MaterialTheme.colorScheme.onSurfaceVariant)
                Text(
                    label,
                    style = MaterialTheme.typography.bodyLarge,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f).padding(start = 12.dp)
                )
                AppIconButton(Icons.Outlined.Close, "Remove $label", { onChange(config.copy(locations = config.locations - place)) })
            }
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
private fun CurrentFolder(
    label: String,
    status: FolderCacheStatus?,
    isOnThisDevice: Boolean,
    isChosen: Boolean,
    onSyncNow: () -> Unit,
    onRefreshAll: () -> Unit,
    onClear: () -> Unit
) {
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
            val text = when {
                isOnThisDevice -> "This folder is on this device, so it is not cached. Clear removes copies made by older versions."
                !isChosen -> "Not one of the chosen places. Cache now adds it."
                else -> "Nothing cached here yet."
            }
            Text(text, style = MaterialTheme.typography.bodySmall, color = muted)
        }
    }
    EqualGrid(items = listOf(true, false), minCellWidth = 140.dp * LocalDensity.current.fontScale) { sync, modifier ->
        if (sync) {
            TonalButton("Cache now", onSyncNow, modifier, enabled = !isOnThisDevice, icon = Icons.Outlined.Sync)
        } else {
            TonalButton("Clear cache", onClear, modifier, icon = Icons.Outlined.DeleteSweep, danger = true)
        }
    }
    Column {
        TonalButton(
            "Refresh all copies", onRefreshAll, Modifier.fillMaxWidth(),
            enabled = !isOnThisDevice && isChosen, icon = Icons.Outlined.Refresh
        )
        Text(
            "Makes every copy in this folder and its subfolders again, with these settings. Until then, copies " +
                "made with other settings or by your other devices are kept and used.",
            style = MaterialTheme.typography.bodySmall,
            color = muted,
            modifier = Modifier.padding(top = 8.dp)
        )
    }
}

internal fun backgroundText(status: BackgroundCacheStatus): String {
    if (!status.isVisible) return "Also caches visited folders and their subfolders while the app is open. The open folder goes first."
    return "${status.label}: ${status.summary}."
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
