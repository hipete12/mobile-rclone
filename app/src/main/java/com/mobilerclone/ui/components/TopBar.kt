package com.mobilerclone.ui.components

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.HighQuality
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.ui.theme.Dimens

/**
 * An action of [AppTopBar]. [label] is its accessibility label and its text when it moves into the
 * overflow menu. With [alwaysInMenu] it never takes room in the bar. A short [text] is shown in the
 * bar instead of the icon.
 */
data class BarAction(
    val icon: ImageVector,
    val label: String,
    val onClick: () -> Unit,
    val enabled: Boolean = true,
    val selected: Boolean = false,
    val danger: Boolean = false,
    val alwaysInMenu: Boolean = false,
    val tint: Color? = null,
    val text: String? = null
)

/**
 * Switches the picture viewer and the video player from the small copies in the media cache to the
 * originals and back. It is lit while [original] files are shown.
 */
fun resolutionAction(original: Boolean, onSwitch: (original: Boolean) -> Unit) = BarAction(
    Icons.Outlined.HighQuality, "Original quality", { onSwitch(!original) }, selected = original, text = "Res"
)

/** The insets a bar at the top of a full-size window has to stay clear of. */
val topBarInsets: WindowInsets
    @Composable
    get() = WindowInsets.systemBars.union(WindowInsets.displayCutout)
        .only(WindowInsetsSides.Top + WindowInsetsSides.Horizontal)

/**
 * The bar at the top of every screen: 56dp high (more with very large text), a one-line title and an
 * optional one-line subtitle, both starting on the page gutter. It extends under the status bar.
 *
 * Actions are shown while the title keeps a usable width; the rest move into a "More options" menu,
 * followed by [menuContent] (which gets a function that closes the menu), e.g. for a sort order.
 *
 * [titleContent] replaces the title and subtitle texts, e.g. by a title which opens a menu. It is
 * already aligned with the gutter.
 */
@Composable
fun AppTopBar(
    title: String,
    modifier: Modifier = Modifier,
    subtitle: String? = null,
    navigationIcon: (@Composable () -> Unit)? = null,
    actions: List<BarAction> = emptyList(),
    menuContent: (@Composable ColumnScope.(close: () -> Unit) -> Unit)? = null,
    containerColor: Color = MaterialTheme.colorScheme.surface,
    windowInsets: WindowInsets = topBarInsets,
    titleContent: (@Composable () -> Unit)? = null
) {
    Surface(color = containerColor, modifier = modifier.fillMaxWidth()) {
        BoxWithConstraints(Modifier.windowInsetsPadding(windowInsets)) {
            val titleWidth = 132.dp * LocalDensity.current.fontScale.coerceIn(1f, 1.3f)
            val room = ((maxWidth - titleWidth - (if (navigationIcon != null) 52.dp else 16.dp)) / Dimens.touchTarget)
                .toInt().coerceAtLeast(2)
            val candidates = actions.filterNot { it.alwaysInMenu }
            val needsMenu = menuContent != null || candidates.size < actions.size || candidates.size > room
            val inlineCount = (if (needsMenu) room - 1 else room).coerceIn(0, candidates.size)
            val inline = candidates.take(inlineCount)
            val inMenu = candidates.drop(inlineCount) + actions.filter { it.alwaysInMenu }

            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .heightIn(min = Dimens.topBarHeight)
                    .padding(
                        start = if (navigationIcon != null) Dimens.gutterForIconButton else Dimens.gutter,
                        end = if (inline.isNotEmpty() || needsMenu) Dimens.gutterForIconButton else Dimens.gutter
                    ),
                verticalAlignment = Alignment.CenterVertically
            ) {
                navigationIcon?.invoke()
                Box(Modifier.weight(1f).padding(start = if (navigationIcon != null) 4.dp else 0.dp, end = 4.dp)) {
                    if (titleContent != null) titleContent() else BarTitle(title, subtitle)
                }
                inline.forEach { action ->
                    AppIconButton(
                        icon = action.icon,
                        contentDescription = action.label,
                        onClick = action.onClick,
                        enabled = action.enabled,
                        selected = action.selected,
                        text = action.text,
                        tint = action.tint ?: if (action.danger && action.enabled) MaterialTheme.colorScheme.error else Color.Unspecified
                    )
                }
                if (needsMenu) BarMenu(inMenu, menuContent)
            }
        }
    }
}

@Composable
private fun BarMenu(items: List<BarAction>, extra: (@Composable ColumnScope.(close: () -> Unit) -> Unit)?) {
    var open by remember { mutableStateOf(false) }
    Box {
        AppIconButton(Icons.Outlined.MoreVert, "More options", onClick = { open = true })
        AppMenu(expanded = open, onDismissRequest = { open = false }) {
            items.forEach { item ->
                AppMenuItem(
                    text = item.label,
                    icon = item.icon,
                    onClick = { open = false; item.onClick() },
                    selected = item.selected,
                    enabled = item.enabled,
                    danger = item.danger
                )
            }
            if (extra != null) {
                if (items.isNotEmpty()) HorizontalDivider(Modifier.padding(vertical = 4.dp))
                extra { open = false }
            }
        }
    }
}

/** Title and subtitle as [AppTopBar] sets them, each on one line with an ellipsis. */
@Composable
fun BarTitle(title: String, subtitle: String? = null, modifier: Modifier = Modifier) {
    Column(modifier) {
        Text(
            title,
            style = MaterialTheme.typography.titleLarge,
            color = MaterialTheme.colorScheme.onSurface,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.semantics { heading() }
        )
        if (!subtitle.isNullOrEmpty()) {
            Text(
                subtitle,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis
            )
        }
    }
}

/** Back arrow for [AppTopBar]'s `navigationIcon`. */
@Composable
fun BackButton(onClick: () -> Unit, contentDescription: String = "Back") =
    AppIconButton(Icons.AutoMirrored.Outlined.ArrowBack, contentDescription, onClick, tint = MaterialTheme.colorScheme.onSurface)

/** Close cross for [AppTopBar]'s `navigationIcon`: selection mode, full-screen forms. */
@Composable
fun CloseButton(onClick: () -> Unit, contentDescription: String = "Close") =
    AppIconButton(Icons.Outlined.Close, contentDescription, onClick, tint = MaterialTheme.colorScheme.onSurface)
