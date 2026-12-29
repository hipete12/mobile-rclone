package com.mobilerclone.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.Icon
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors
import com.mobilerclone.ui.theme.tabular

/** What a status means; decides its colours. [SECURE] is for encryption and success only. */
enum class Tone { NEUTRAL, INFO, SECURE, WARN, DANGER }

/** Text and icon colour of a [Tone]. */
@Composable
fun Tone.color(): Color = when (this) {
    Tone.NEUTRAL -> MaterialTheme.colorScheme.onSurfaceVariant
    Tone.INFO -> MaterialTheme.colorScheme.primary
    Tone.SECURE -> appColors.secure
    Tone.WARN -> appColors.warn
    Tone.DANGER -> MaterialTheme.colorScheme.error
}

/** Soft background of a [Tone]. */
@Composable
fun Tone.softColor(): Color = when (this) {
    Tone.NEUTRAL -> MaterialTheme.colorScheme.surfaceContainerHighest
    Tone.INFO -> MaterialTheme.colorScheme.primaryContainer
    Tone.SECURE -> appColors.secureSoft
    Tone.WARN -> appColors.warnSoft
    Tone.DANGER -> MaterialTheme.colorScheme.errorContainer
}

/** Colour of small text on [softColor]. */
@Composable
private fun Tone.onSoftColor(): Color =
    if (this == Tone.INFO) MaterialTheme.colorScheme.onPrimaryContainer else color()

/** Pill with an icon and one word, e.g. "Paused" or "Encrypted". */
@Composable
fun StatusBadge(text: String, tone: Tone, modifier: Modifier = Modifier, icon: ImageVector? = null) {
    Row(
        modifier = modifier
            .clip(CircleShape)
            .background(tone.softColor())
            .heightIn(min = 24.dp)
            .padding(start = if (icon != null) 6.dp else 10.dp, end = 10.dp, top = 3.dp, bottom = 3.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        if (icon != null) Icon(icon, null, Modifier.size(16.dp), tint = tone.onSoftColor())
        Text(
            text,
            style = MaterialTheme.typography.labelMedium,
            color = tone.onSoftColor(),
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

/**
 * Message box on the page gutter. [title] is one line; [message] wraps. The text action [actionLabel]
 * sits at the right, or under the text when there is little room. [trailing] takes icon buttons (stop,
 * dismiss), [progress] shows a bar: a value for a determinate one, -1 for an indeterminate one.
 */
@Composable
fun Banner(
    title: String,
    tone: Tone,
    modifier: Modifier = Modifier,
    message: String? = null,
    icon: ImageVector? = when (tone) {
        Tone.SECURE -> AppIcons.Vault
        Tone.WARN -> Icons.Outlined.WarningAmber
        Tone.DANGER -> Icons.Outlined.ErrorOutline
        else -> Icons.Outlined.Info
    },
    messageMaxLines: Int = 3,
    titleMaxLines: Int = 1,
    progress: Float? = null,
    actionLabel: String? = null,
    onAction: () -> Unit = {},
    onClick: (() -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null
) {
    val narrow = LocalConfiguration.current.screenWidthDp / LocalDensity.current.fontScale < 330f
    val actionBelow = actionLabel != null && narrow
    val endsWithButton = trailing != null || (actionLabel != null && !actionBelow)
    AppCard(
        modifier = modifier,
        onClick = onClick,
        containerColor = tone.softColor(),
        contentPadding = androidx.compose.foundation.layout.PaddingValues(
            start = 12.dp, end = if (endsWithButton) 4.dp else 16.dp,
            top = if (endsWithButton) 4.dp else 12.dp, bottom = if (endsWithButton || actionBelow) 4.dp else 12.dp
        )
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            if (icon != null) {
                Icon(icon, null, Modifier.size(Dimens.icon), tint = tone.color())
            }
            Column(Modifier.weight(1f).padding(start = 12.dp, top = 4.dp, bottom = 4.dp)) {
                Text(
                    title,
                    style = MaterialTheme.typography.titleSmall,
                    color = MaterialTheme.colorScheme.onSurface,
                    maxLines = titleMaxLines,
                    overflow = TextOverflow.Ellipsis
                )
                if (!message.isNullOrEmpty()) {
                    Text(
                        message,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        maxLines = messageMaxLines,
                        overflow = TextOverflow.Ellipsis
                    )
                }
                if (progress != null) {
                    AppProgressBar(progress.takeIf { it >= 0f }, Modifier.padding(top = 6.dp), color = tone.color())
                }
            }
            if (actionLabel != null && !actionBelow) GhostButton(actionLabel, onAction)
            trailing?.invoke()
        }
        if (actionLabel != null && actionBelow) {
            GhostButton(actionLabel, onAction, Modifier.padding(start = 24.dp))
        }
    }
}

/** Rounded 6dp bar; `null` progress is indeterminate. */
@Composable
fun AppProgressBar(progress: Float?, modifier: Modifier = Modifier, color: Color = MaterialTheme.colorScheme.primary) {
    val track = MaterialTheme.colorScheme.outlineVariant
    val bar = modifier.fillMaxWidth().height(Dimens.progressHeight).clip(CircleShape)
    if (progress == null) {
        LinearProgressIndicator(bar, color = color, trackColor = track, strokeCap = StrokeCap.Round, gapSize = 0.dp)
    } else {
        LinearProgressIndicator(
            progress = { progress.coerceIn(0f, 1f) },
            modifier = bar,
            color = color,
            trackColor = track,
            strokeCap = StrokeCap.Round,
            gapSize = 0.dp,
            drawStopIndicator = {}
        )
    }
}

/** Progress bar with a line below it: [label] left (ellipsis), [value] right in equal-width digits. */
@Composable
fun ProgressRow(
    progress: Float?,
    label: String,
    value: String,
    modifier: Modifier = Modifier,
    color: Color = MaterialTheme.colorScheme.primary
) {
    Column(modifier.fillMaxWidth()) {
        AppProgressBar(progress, color = color)
        Row(
            Modifier.fillMaxWidth().padding(top = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                label,
                style = MaterialTheme.typography.bodySmall.tabular(),
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            Text(
                value,
                style = MaterialTheme.typography.labelMedium.tabular(),
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 1
            )
        }
    }
}

/** Fills its space with a centred icon, a title, one sentence and an optional button. */
@Composable
fun EmptyState(
    icon: ImageVector,
    title: String,
    message: String,
    modifier: Modifier = Modifier,
    actionLabel: String? = null,
    actionIcon: ImageVector? = null,
    onAction: () -> Unit = {}
) {
    Box(modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
        Column(
            modifier = Modifier.verticalScroll(rememberScrollState()).padding(24.dp).widthIn(max = 360.dp),
            horizontalAlignment = Alignment.CenterHorizontally
        ) {
            IconTile(icon, size = 64.dp)
            Text(
                title,
                style = MaterialTheme.typography.titleMedium,
                color = MaterialTheme.colorScheme.onSurface,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 16.dp)
            )
            Text(
                message,
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                textAlign = TextAlign.Center,
                modifier = Modifier.padding(top = 4.dp)
            )
            if (actionLabel != null) {
                TonalButton(actionLabel, onAction, Modifier.padding(top = 16.dp), icon = actionIcon)
            }
        }
    }
}
