package com.mobilerclone.ui.remotes

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.layout.layout
import androidx.compose.ui.unit.Constraints
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.ui.components.IconTile
import com.mobilerclone.ui.components.ListRow
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.components.color

/** Icon and wrapping text in the colour of [tone], for results and problems inside a form. */
@Composable
internal fun Note(text: String, tone: Tone, modifier: Modifier = Modifier) {
    Row(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Icon(
            when (tone) {
                Tone.SECURE -> Icons.Outlined.CheckCircle
                Tone.WARN -> Icons.Outlined.WarningAmber
                Tone.DANGER -> Icons.Outlined.ErrorOutline
                else -> Icons.Outlined.Info
            },
            contentDescription = null,
            modifier = Modifier.padding(top = 1.dp).size(16.dp),
            tint = tone.color()
        )
        Text(text, style = MaterialTheme.typography.bodySmall, color = tone.color(), modifier = Modifier.weight(1f))
    }
}

/**
 * Lets a 48dp button sit in a text line: the line keeps [height], and the touch target reaches over it.
 * [end] moves the button to the right, so that its glyph or label ends on the line of the inputs.
 */
internal fun Modifier.inTextLine(height: Dp = 20.dp, end: Dp = 12.dp): Modifier = layout { measurable, constraints ->
    val placeable = measurable.measure(constraints.copy(minHeight = 0, maxHeight = Constraints.Infinity))
    val h = height.roundToPx()
    val overhang = end.roundToPx()
    layout((placeable.width - overhang).coerceAtLeast(0), h) { placeable.place(0, (h - placeable.height) / 2) }
}

/** A remote with its icon, name and type, without padding of its own. */
@Composable
internal fun RemoteHeading(remote: RemoteInfo) = ListRow(
    headline = remote.name,
    supporting = remoteSummary(remote),
    leading = { IconTile(remoteTypeIcon(remote)) },
    horizontalPadding = 0.dp
)
