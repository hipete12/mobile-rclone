package com.mobilerclone.ui.remotes

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.SearchOff
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.BackendOptionSpec
import com.mobilerclone.ui.components.AppTextField
import com.mobilerclone.ui.components.ChoiceChips
import com.mobilerclone.ui.components.EmptyState
import com.mobilerclone.ui.components.FullScreenDialog
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.TonalButton
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors

private enum class OptionFilter(val label: String) { ALL("All"), BASIC("Common"), ADVANCED("Advanced") }

/** Search and pick one of the options that a backend accepts, or type the key of an unlisted one. */
@Composable
internal fun OptionPickerDialog(
    typeText: String,
    options: List<BackendOptionSpec>,
    onDismiss: () -> Unit,
    onSelectOption: (BackendOptionSpec) -> Unit,
    onAddCustomKey: (String) -> Unit
) {
    var query by remember { mutableStateOf("") }
    var filter by remember { mutableStateOf(OptionFilter.ALL) }
    var showCustomInput by remember { mutableStateOf(false) }
    var customKey by remember { mutableStateOf("") }

    val filtered = remember(options, query, filter) {
        val q = query.trim().lowercase()
        options.filter { opt ->
            val matchesTab = when (filter) {
                OptionFilter.BASIC -> !opt.advanced
                OptionFilter.ADVANCED -> opt.advanced
                OptionFilter.ALL -> true
            }
            matchesTab && (
                q.isEmpty() || q in opt.name.lowercase() || q in optionLabel(opt.name).lowercase() || q in opt.help.lowercase()
                )
        }
    }

    FullScreenDialog(
        title = "Add option",
        subtitle = typeText,
        onDismissRequest = onDismiss,
        scrollable = false,
        footer = {
            if (showCustomInput) {
                Row(
                    Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    AppTextField(
                        value = customKey,
                        onValueChange = { customKey = it },
                        contentDescription = "Option key",
                        placeholder = "Option key",
                        modifier = Modifier.weight(1f)
                    )
                    TonalButton("Add", { onAddCustomKey(customKey) }, enabled = customKey.isNotBlank())
                }
            } else {
                GhostButton("Add an option that is not listed", { showCustomInput = true }, Modifier.offset(x = (-12).dp))
            }
        }
    ) {
        Column(
            Modifier.padding(start = Dimens.gutter, end = Dimens.gutter, top = 16.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            AppTextField(
                value = query,
                onValueChange = { query = it },
                contentDescription = "Search options",
                placeholder = "Search options",
                leadingIcon = Icons.Outlined.Search
            )
            ChoiceChips(
                options = OptionFilter.entries,
                selected = filter,
                onSelect = { filter = it },
                optionLabel = { if (it == OptionFilter.ALL) "All (${options.size})" else it.label }
            )
        }
        if (filtered.isEmpty()) {
            EmptyState(
                icon = Icons.Outlined.SearchOff,
                title = "No matching options",
                message = "Try another word, or add the option by its rclone key below.",
                modifier = Modifier.weight(1f)
            )
        } else {
            LazyColumn(Modifier.weight(1f), contentPadding = PaddingValues(bottom = 16.dp)) {
                items(filtered, key = { it.name }) { option ->
                    OptionRow(option) { onSelectOption(option) }
                    HorizontalDivider(Modifier.padding(horizontal = Dimens.gutter))
                }
            }
        }
    }
}

@Composable
private fun OptionRow(option: BackendOptionSpec, onClick: () -> Unit) {
    val label = optionLabel(option.name)
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .semantics { contentDescription = label }
            .padding(horizontal = Dimens.gutter, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(2.dp)
    ) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(label, style = MaterialTheme.typography.titleSmall, modifier = Modifier.weight(1f))
            OptionKey(option.name, label)
        }
        val help = firstParagraph(option.help)
        if (help.isNotEmpty()) {
            Text(help, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        val facts = listOfNotNull(
            when (option.type) {
                "bool" -> "On or off"
                else -> optionHint(option.copy(default = "")).ifEmpty { "Text" }
            },
            option.default.takeIf { it.isNotBlank() }?.let { "default $it" },
            "advanced".takeIf { option.advanced }
        )
        Text(
            facts.joinToString(" · "),
            style = MaterialTheme.typography.bodySmall,
            color = appColors.textTertiary
        )
    }
}
