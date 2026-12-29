package com.mobilerclone.ui.components

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.ui.theme.Dimens

/** Dropdown menu of [AppMenuItem]s; put it in the same `Box` as the control that opens it. */
@Composable
fun AppMenu(
    expanded: Boolean,
    onDismissRequest: () -> Unit,
    modifier: Modifier = Modifier,
    content: @Composable ColumnScope.() -> Unit
) {
    DropdownMenu(
        expanded = expanded,
        onDismissRequest = onDismissRequest,
        modifier = modifier.widthIn(min = 200.dp, max = 300.dp),
        shape = MaterialTheme.shapes.medium,
        containerColor = MaterialTheme.colorScheme.surfaceContainer,
        content = content
    )
}

/**
 * Menu entry with a leading icon and an optional second line. [selected] marks the current choice
 * with a check mark. Use an icon on all entries of a group or on none, so that the texts align.
 */
@Composable
fun AppMenuItem(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    supporting: String? = null,
    selected: Boolean = false,
    enabled: Boolean = true,
    danger: Boolean = false
) {
    val scheme = MaterialTheme.colorScheme
    DropdownMenuItem(
        text = {
            Column(Modifier.padding(vertical = if (supporting != null) 6.dp else 0.dp)) {
                Text(text, style = MaterialTheme.typography.bodyLarge, maxLines = 2, overflow = TextOverflow.Ellipsis)
                if (supporting != null) {
                    Text(
                        supporting,
                        style = MaterialTheme.typography.bodySmall,
                        color = scheme.onSurfaceVariant,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis
                    )
                }
            }
        },
        onClick = onClick,
        modifier = modifier.semantics { if (selected) this.selected = true },
        leadingIcon = icon?.let { { Icon(it, null, Modifier.size(Dimens.icon)) } },
        trailingIcon = if (selected) {
            { Icon(Icons.Outlined.Check, null, Modifier.size(Dimens.iconSmall)) }
        } else {
            null
        },
        enabled = enabled,
        colors = MenuDefaults.itemColors(
            textColor = if (danger) scheme.error else scheme.onSurface,
            leadingIconColor = when {
                danger -> scheme.error
                selected -> scheme.primary
                else -> scheme.onSurfaceVariant
            },
            trailingIconColor = scheme.primary
        ),
        contentPadding = PaddingValues(horizontal = 16.dp)
    )
}
