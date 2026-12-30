package com.mobilerclone.ui

import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import com.mobilerclone.rclone.TransferLimits
import com.mobilerclone.ui.components.AppDialog
import com.mobilerclone.ui.components.NumberRow
import com.mobilerclone.ui.components.parseCount

/** How many files are uploaded and downloaded at the same time. */
@Composable
internal fun TransferLimitsDialog(initial: TransferLimits, onDismiss: () -> Unit, onSave: (TransferLimits) -> Unit) {
    val range = 1..TransferLimits.MAX
    var uploadsText by remember(initial) { mutableStateOf("${initial.uploads}") }
    var downloadsText by remember(initial) { mutableStateOf("${initial.downloads}") }
    val uploads = parseCount(uploadsText, range)
    val downloads = parseCount(downloadsText, range)
    val many = "This many can be slower, and some providers refuse so many connections."

    AppDialog(
        title = "Transfers at once",
        onDismissRequest = onDismiss,
        confirmLabel = "Save",
        confirmEnabled = uploads != null && downloads != null,
        onConfirm = { if (uploads != null && downloads != null) onSave(TransferLimits(uploads, downloads)) }
    ) {
        // Takes the initial focus, which would otherwise go to the first slider.
        Column(Modifier.focusable()) {
            NumberRow("Files to upload at once", uploadsText, { uploadsText = it }, range, TransferLimits.SLIDER_MAX, many)
        }
        NumberRow("Files to download at once", downloadsText, { downloadsText = it }, range, TransferLimits.SLIDER_MAX, many)
        Text(
            "Counts single files, not transfers. Applies to running transfers too. Copies between two online " +
                "remotes count as uploads.",
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant
        )
    }
}
