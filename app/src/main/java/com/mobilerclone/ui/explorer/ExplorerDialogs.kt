package com.mobilerclone.ui.explorer

import androidx.compose.foundation.background
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.ui.GridViewConfig
import com.mobilerclone.ui.components.AppDialog
import com.mobilerclone.ui.components.DialogText
import com.mobilerclone.ui.components.FieldFrame
import com.mobilerclone.ui.components.FormField
import com.mobilerclone.ui.components.SliderRow
import com.mobilerclone.ui.components.SwitchRow
import com.mobilerclone.ui.components.entryIcon
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors
import kotlin.math.roundToInt

/** Asks for one name. */
@Composable
internal fun NameDialog(
    title: String,
    label: String,
    initialValue: String,
    confirmLabel: String,
    onDismiss: () -> Unit,
    onConfirm: (String) -> Unit,
    help: String? = null
) {
    var value by remember(initialValue) { mutableStateOf(initialValue) }
    AppDialog(
        title = title,
        onDismissRequest = onDismiss,
        confirmLabel = confirmLabel,
        confirmEnabled = value.isNotBlank(),
        onConfirm = { onConfirm(value) }
    ) {
        FormField(label, value, { value = it }, help = help)
    }
}

private const val NAMES_SHOWN = 4

@Composable
internal fun DeleteDialog(targets: List<FileEntry>, remote: String, onDismiss: () -> Unit, onConfirm: () -> Unit) {
    val single = targets.singleOrNull()
    val folders = targets.any { it.isDir }
    AppDialog(
        title = when {
            single == null -> "Delete ${targets.size} items?"
            single.isDir -> "Delete this folder?"
            else -> "Delete this file?"
        },
        onDismissRequest = onDismiss,
        confirmLabel = "Delete",
        destructive = true,
        onConfirm = onConfirm
    ) {
        DialogText(
            when {
                single != null && folders -> "It will be permanently deleted from $remote, with everything in it."
                single != null -> "It will be permanently deleted from $remote."
                folders -> "They will be permanently deleted from $remote. Folders are deleted with everything in them."
                else -> "They will be permanently deleted from $remote."
            }
        )
        Column(
            Modifier
                .fillMaxWidth()
                .clip(MaterialTheme.shapes.small)
                .background(MaterialTheme.colorScheme.surfaceContainerHighest)
                .padding(12.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            targets.take(NAMES_SHOWN).forEach { entry ->
                val icon = entryIcon(entry)
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                    Icon(icon.icon, null, Modifier.size(Dimens.iconSmall), tint = icon.tint)
                    Text(entry.name, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
            }
            if (targets.size > NAMES_SHOWN) {
                Text(
                    "and ${targets.size - NAMES_SHOWN} more",
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(start = 32.dp)
                )
            }
        }
    }
}

@Composable
internal fun GridLayoutDialog(
    initialConfig: GridViewConfig,
    initialFullScreen: Boolean,
    onDismiss: () -> Unit,
    onConfirm: (GridViewConfig, Boolean) -> Unit
) {
    var columns by remember(initialConfig) { mutableIntStateOf(initialConfig.columns) }
    var spacingDp by remember(initialConfig) { mutableIntStateOf(initialConfig.spacingDp) }
    var showLabels by remember(initialConfig) { mutableStateOf(initialConfig.showLabels) }
    var fullScreen by remember(initialFullScreen) { mutableStateOf(initialFullScreen) }

    AppDialog(
        title = "Grid layout",
        onDismissRequest = onDismiss,
        confirmLabel = "Apply",
        onConfirm = {
            onConfirm(GridViewConfig(columns = columns, spacingDp = spacingDp, showLabels = showLabels).normalized(), fullScreen)
        }
    ) {
        // Takes the initial focus, which would otherwise go to the slider and scroll the preview away.
        GridPreview(columns, spacingDp, Modifier.focusable())
        FieldFrame("Pictures side by side") {
            Segments((GridViewConfig.MIN_COLUMNS..GridViewConfig.MAX_COLUMNS).toList(), columns, { columns = it }) { "$it" }
        }
        Column(Modifier.padding(top = 4.dp)) {
            SliderRow(
                label = "Space between pictures",
                valueText = if (spacingDp == 0) "None" else "$spacingDp dp",
                value = spacingDp.toFloat(),
                onValueChange = { spacingDp = it.roundToInt() },
                valueRange = GridViewConfig.MIN_SPACING_DP.toFloat()..GridViewConfig.MAX_SPACING_DP.toFloat(),
                steps = GridViewConfig.MAX_SPACING_DP - GridViewConfig.MIN_SPACING_DP - 1
            )
            Segments(listOf(0, 4, 8, 12, 16), spacingDp, { spacingDp = it }) { "$it" }
        }
        Column {
            SwitchRow("Show file names", showLabels, { showLabels = it }, supporting = "Hidden where tiles are too narrow")
            SwitchRow("Full screen", fullScreen, { fullScreen = it }, supporting = "Hides the bars of the app and the system")
        }
    }
}

/** Equal cells in one box, for a handful of short choices. */
@Composable
private fun <T> Segments(options: List<T>, selected: T, onSelect: (T) -> Unit, label: (T) -> String) {
    val scheme = MaterialTheme.colorScheme
    Row(
        Modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.small)
            .background(scheme.surfaceContainerHighest)
            .selectableGroup()
    ) {
        options.forEach { option ->
            val isSelected = option == selected
            Box(
                Modifier
                    .weight(1f)
                    .heightIn(min = Dimens.controlHeight)
                    .selectable(isSelected, role = Role.RadioButton) { onSelect(option) }
                    .padding(3.dp)
                    .clip(RoundedCornerShape(6.dp))
                    .background(if (isSelected) appColors.accentFill else scheme.surfaceContainerHighest)
                    .heightIn(min = Dimens.controlHeight - 6.dp),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    label(option),
                    style = MaterialTheme.typography.labelLarge,
                    color = if (isSelected) appColors.onAccentFill else scheme.onSurfaceVariant,
                    maxLines = 1
                )
            }
        }
    }
}

@Composable
private fun GridPreview(columns: Int, spacingDp: Int, modifier: Modifier) {
    val gap = (spacingDp / 2f).dp
    val shape = RoundedCornerShape(if (spacingDp == 0) 0.dp else 4.dp)
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier
            .fillMaxWidth()
            .clip(MaterialTheme.shapes.small)
            .background(scheme.background)
            .padding(8.dp),
        horizontalArrangement = Arrangement.spacedBy(gap)
    ) {
        repeat(columns) { column ->
            val tall = column % 2 == 0
            Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(gap)) {
                Box(Modifier.fillMaxWidth().height(if (tall) 36.dp else 24.dp).clip(shape).background(scheme.primary.copy(alpha = 0.55f)))
                Box(Modifier.fillMaxWidth().height(if (tall) 24.dp else 36.dp).clip(shape).background(scheme.outline.copy(alpha = 0.5f)))
            }
        }
    }
}
