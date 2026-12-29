package com.mobilerclone.ui.components

import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.mobilerclone.ui.theme.Dimens

/** Title of a group of rows or cards, with an optional [trailing] control on the right gutter line. */
@Composable
fun SectionHeader(
    title: String,
    modifier: Modifier = Modifier,
    contentPadding: PaddingValues = PaddingValues(start = Dimens.gutter, end = Dimens.gutter, top = 16.dp, bottom = 8.dp),
    trailing: (@Composable () -> Unit)? = null
) {
    Row(
        modifier = modifier.fillMaxWidth().padding(contentPadding),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        Text(
            title,
            style = MaterialTheme.typography.titleSmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f).semantics { heading() }
        )
        trailing?.invoke()
    }
}

/** Raised card without outline or shadow. Place it on the page gutter. */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun AppCard(
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
    onLongClick: (() -> Unit)? = null,
    containerColor: Color = MaterialTheme.colorScheme.surfaceContainer,
    contentPadding: PaddingValues = PaddingValues(16.dp),
    verticalArrangement: Arrangement.Vertical = Arrangement.Top,
    content: @Composable ColumnScope.() -> Unit
) {
    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = MaterialTheme.shapes.medium,
        color = containerColor,
        contentColor = MaterialTheme.colorScheme.onSurface
    ) {
        Column(
            modifier = Modifier
                .then(
                    if (onClick != null) Modifier.combinedClickable(onClick = onClick, onLongClick = onLongClick) else Modifier
                )
                .padding(contentPadding),
            verticalArrangement = verticalArrangement,
            content = content
        )
    }
}

/** 40dp rounded square with a 24dp glyph: the leading element of rows and cards. */
@Composable
fun IconTile(
    icon: ImageVector,
    modifier: Modifier = Modifier,
    tint: Color = MaterialTheme.colorScheme.onSurfaceVariant,
    containerColor: Color = MaterialTheme.colorScheme.surfaceContainerHighest,
    contentDescription: String? = null,
    size: Dp = Dimens.iconContainer
) {
    Box(
        modifier = modifier.size(size).clip(MaterialTheme.shapes.small).background(containerColor),
        contentAlignment = Alignment.Center
    ) {
        Icon(icon, contentDescription, Modifier.size(size * 0.6f), tint = tint)
    }
}

/**
 * Standard list row: [leading] (normally an [IconTile] or a 40dp thumbnail), a one-line headline
 * (more with [headlineMaxLines]), a
 * supporting line and a [trailing] slot. The leading element and trailing icon glyphs sit on the page
 * gutter; if [trailing] ends with an icon button leave [trailingIsIconButton] set.
 *
 * Inside a card or dialog that already has padding pass `horizontalPadding = 0.dp`.
 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ListRow(
    headline: String,
    modifier: Modifier = Modifier,
    supporting: String? = null,
    leading: (@Composable () -> Unit)? = null,
    trailing: (@Composable () -> Unit)? = null,
    trailingIsIconButton: Boolean = true,
    onClick: (() -> Unit)? = null,
    onLongClick: (() -> Unit)? = null,
    selected: Boolean = false,
    enabled: Boolean = true,
    supportingColor: Color = MaterialTheme.colorScheme.onSurfaceVariant,
    supportingMaxLines: Int = 1,
    supportingStyle: TextStyle = MaterialTheme.typography.bodySmall,
    horizontalPadding: Dp = Dimens.gutter,
    headlineMaxLines: Int = 1
) {
    val endPadding = if (trailing != null && trailingIsIconButton) {
        (horizontalPadding - 12.dp).coerceAtLeast(0.dp)
    } else {
        horizontalPadding
    }
    Row(
        modifier = modifier
            .fillMaxWidth()
            .then(if (selected) Modifier.background(MaterialTheme.colorScheme.primaryContainer) else Modifier)
            .then(
                if (onClick != null) {
                    Modifier.combinedClickable(enabled = enabled, onClick = onClick, onLongClick = onLongClick)
                } else {
                    Modifier
                }
            )
            .semantics { if (selected) this.selected = true }
            .heightIn(min = Dimens.listRowHeight)
            .padding(start = horizontalPadding, end = endPadding, top = 8.dp, bottom = 8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        if (leading != null) {
            leading()
            Spacer(Modifier.width(16.dp))
        }
        Column(Modifier.weight(1f)) {
            Text(
                headline,
                style = MaterialTheme.typography.bodyLarge,
                fontWeight = FontWeight.Medium,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = if (enabled) 1f else 0.38f),
                maxLines = headlineMaxLines,
                overflow = TextOverflow.Ellipsis
            )
            if (!supporting.isNullOrEmpty()) {
                Text(
                    supporting,
                    style = supportingStyle,
                    color = supportingColor.copy(alpha = if (enabled) 1f else 0.38f),
                    maxLines = supportingMaxLines,
                    overflow = TextOverflow.Ellipsis
                )
            }
        }
        if (trailing != null) {
            Spacer(Modifier.width(if (trailingIsIconButton) 4.dp else 12.dp))
            trailing()
        }
    }
}

/** A label with its value below it, for detail views. The value wraps up to [maxLines]. */
@Composable
fun DetailRow(label: String, value: String, modifier: Modifier = Modifier, maxLines: Int = 6, valueStyle: TextStyle = MaterialTheme.typography.bodyMedium) {
    Column(modifier.fillMaxWidth()) {
        Text(label, style = MaterialTheme.typography.labelMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        Text(
            value,
            style = valueStyle,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = maxLines,
            overflow = TextOverflow.Ellipsis
        )
    }
}

/**
 * Equal cells in as many columns as fit [minCellWidth], spanning the full width. For a few items inside
 * a scrolling page; use `LazyVerticalGrid(GridCells.Adaptive)` for long lists. Cells of a row have the
 * same height when they apply the modifier they are given.
 */
@Composable
fun <T> EqualGrid(
    items: List<T>,
    minCellWidth: Dp,
    modifier: Modifier = Modifier,
    spacing: Dp = 8.dp,
    cell: @Composable (item: T, modifier: Modifier) -> Unit
) {
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val columns = ((maxWidth + spacing) / (minCellWidth + spacing)).toInt().coerceIn(1, maxOf(1, items.size))
        Column(verticalArrangement = Arrangement.spacedBy(spacing)) {
            items.chunked(columns).forEach { row ->
                Row(Modifier.height(IntrinsicSize.Max), horizontalArrangement = Arrangement.spacedBy(spacing)) {
                    row.forEach { cell(it, Modifier.weight(1f).fillMaxHeight()) }
                    repeat(columns - row.size) { Spacer(Modifier.weight(1f)) }
                }
            }
        }
    }
}
