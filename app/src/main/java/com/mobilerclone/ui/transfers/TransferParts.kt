package com.mobilerclone.ui.transfers

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowForward
import androidx.compose.material.icons.automirrored.outlined.DriveFileMove
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.FileDownload
import androidx.compose.material.icons.outlined.FileUpload
import androidx.compose.material.icons.outlined.HighlightOff
import androidx.compose.material.icons.outlined.PauseCircle
import androidx.compose.material.icons.outlined.Schedule
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.TransferJob
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.StatusBadge
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.upload.UploadBatch
import com.mobilerclone.upload.UploadBatchStatus
import kotlin.math.roundToInt

/** Icon, word and tone of a status. */
internal data class StatusSpec(val word: String, val tone: Tone, val icon: ImageVector)

@Composable
internal fun StatusBadge(status: StatusSpec, modifier: Modifier = Modifier) =
    StatusBadge(status.word, status.tone, modifier, status.icon)

/** Everything the list and the detail screen say about a transfer, whether it is a batch or a single job. */
internal data class TransferView(
    val icon: ImageVector,
    /** "Upload", "Copy", … */
    val verb: String,
    val title: String,
    val from: String,
    val to: String,
    val status: StatusSpec,
    val active: Boolean,
    /** `null` when the total isn't known. */
    val fraction: Float?,
    val transferred: Long,
    val total: Long,
    val speed: String,
    val secondsLeft: Long?,
    val files: String? = null,
    /** "120/300 cached", for uploads with pictures that get small copies. */
    val cached: String? = null,
    val error: String = ""
) {
    val percent: String? get() = fraction?.let { "${(it * 100f).roundToInt()}%" }

    val amount: String?
        get() = when {
            total > 0L -> "${RcloneConfigHelper.formatBytes(transferred)} of ${RcloneConfigHelper.formatBytes(total)}"
            transferred > 0L -> RcloneConfigHelper.formatBytes(transferred)
            else -> null
        }

    val timeLeft: String? get() = secondsLeft?.let { RcloneConfigHelper.formatDuration(it) }
}

private fun isActive(jobStatus: String) = jobStatus == "running" || jobStatus == "pending"

private fun place(remote: String, path: String) = if (path.isEmpty()) "$remote:/" else "$remote:$path"

internal fun UploadBatch.toView() = TransferView(
    icon = if (isDownload) Icons.Outlined.FileDownload else Icons.Outlined.FileUpload,
    verb = if (isDownload) "Download" else "Upload",
    title = title,
    from = if (isDownload) place(srcRemote, srcDir) else "This device",
    to = if (isDownload) dstDir else place(dstRemote, remoteRoot),
    status = when (status) {
        UploadBatchStatus.PREPARING -> StatusSpec("Preparing", Tone.INFO, Icons.Outlined.Schedule)
        UploadBatchStatus.QUEUED -> StatusSpec("Waiting", Tone.INFO, Icons.Outlined.Schedule)
        UploadBatchStatus.UPLOADING -> StatusSpec("Running", Tone.INFO, AppIcons.Transfers)
        UploadBatchStatus.PAUSED -> StatusSpec("Paused", Tone.WARN, Icons.Outlined.PauseCircle)
        UploadBatchStatus.INTERRUPTED -> StatusSpec("Interrupted", Tone.WARN, Icons.Outlined.WarningAmber)
        UploadBatchStatus.COMPLETED -> StatusSpec("Completed", Tone.SECURE, Icons.Outlined.CheckCircle)
        UploadBatchStatus.FAILED -> StatusSpec("Failed", Tone.DANGER, Icons.Outlined.ErrorOutline)
        UploadBatchStatus.CANCELLED -> StatusSpec("Cancelled", Tone.NEUTRAL, Icons.Outlined.HighlightOff)
    },
    active = isActive,
    fraction = progressFraction.takeIf { status != UploadBatchStatus.PREPARING || totalFiles > 0 },
    transferred = aggregateTransferredBytes,
    total = totalBytes,
    speed = RcloneConfigHelper.formatSpeed(speedBytesPerSec),
    secondsLeft = etaSeconds,
    files = if (totalFiles > 0) "$completedFiles of $totalFiles files" else null,
    cached = cachedCount?.let { "$it cached" },
    error = lastError
)

internal fun TransferJob.toView() = TransferView(
    icon = when (operation.lowercase()) {
        "download" -> Icons.Outlined.FileDownload
        "upload" -> Icons.Outlined.FileUpload
        "move" -> Icons.AutoMirrored.Outlined.DriveFileMove
        else -> Icons.Outlined.ContentCopy
    },
    verb = operation.replaceFirstChar { it.uppercase() },
    title = srcPath.trimEnd('/').substringAfterLast('/').ifBlank { srcRemote },
    from = place(srcRemote, srcPath),
    to = place(dstRemote, dstPath),
    status = when (status) {
        "running" -> StatusSpec("Running", Tone.INFO, AppIcons.Transfers)
        "pending" -> StatusSpec("Waiting", Tone.INFO, Icons.Outlined.Schedule)
        "completed" -> StatusSpec("Completed", Tone.SECURE, Icons.Outlined.CheckCircle)
        "failed" -> StatusSpec("Failed", Tone.DANGER, Icons.Outlined.ErrorOutline)
        "cancelled" -> StatusSpec("Cancelled", Tone.NEUTRAL, Icons.Outlined.HighlightOff)
        else -> StatusSpec(status.replaceFirstChar { it.uppercase() }, Tone.NEUTRAL, Icons.Outlined.Schedule)
    },
    active = isActive(status),
    fraction = when (status) {
        "pending" -> null
        "completed" -> progressFraction ?: 1f
        else -> progressFraction
    },
    transferred = transferredBytes,
    total = totalBytes,
    speed = RcloneConfigHelper.formatSpeed(speedBytesPerSec),
    secondsLeft = etaSeconds,
    error = error
)

/** Origin and destination with an arrow between them; each gets the room that the other leaves. */
@Composable
internal fun RouteLine(from: String, to: String, modifier: Modifier = Modifier) {
    val style = MaterialTheme.typography.bodySmall
    val color = MaterialTheme.colorScheme.onSurfaceVariant
    Row(
        modifier.fillMaxWidth().clearAndSetSemantics { contentDescription = "From $from to $to" },
        verticalAlignment = Alignment.CenterVertically
    ) {
        // A short origin such as "This device" is shown in full, a long one takes at most half.
        val short = from.length <= 14
        Text(
            from, style = style, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis,
            modifier = if (short) Modifier else Modifier.weight(1f, fill = false)
        )
        Icon(
            Icons.AutoMirrored.Outlined.ArrowForward, null,
            Modifier.padding(horizontal = 6.dp).size(14.dp), tint = color
        )
        Text(to, style = style, color = color, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f, fill = short))
    }
}

/** The error of a transfer: icon and wrapping text. */
@Composable
internal fun ErrorText(text: String, modifier: Modifier = Modifier, maxLines: Int = Int.MAX_VALUE) {
    val color = MaterialTheme.colorScheme.error
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(Icons.Outlined.ErrorOutline, null, Modifier.padding(top = 1.dp).size(16.dp), tint = color)
        Text(
            text, style = MaterialTheme.typography.bodySmall, color = color,
            maxLines = maxLines, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f)
        )
    }
}
