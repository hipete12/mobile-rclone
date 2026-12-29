package com.mobilerclone.ui.remotes

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowDropDown
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.BackendOptionSpec
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppMenuItem
import com.mobilerclone.ui.components.AppTextField
import com.mobilerclone.ui.components.FieldFrame
import com.mobilerclone.ui.components.FormField
import com.mobilerclone.ui.components.SelectField
import com.mobilerclone.ui.components.SwitchRow
import com.mobilerclone.ui.theme.appColors

/**
 * Input for one rclone option: a switch, a list of choices, a text with suggestions or a plain text.
 * The readable name is the label; the raw key stands small at its right for people who know rclone.
 */
@Composable
internal fun OptionField(
    spec: BackendOptionSpec,
    value: String,
    onValueChange: (String) -> Unit,
    placeholder: String = "",
    error: String? = null,
    warning: String? = null,
    onRemove: (() -> Unit)? = null
) {
    val label = optionLabel(spec.name)
    val help = firstParagraph(spec.help).ifEmpty { null }
    val hint = optionHint(spec).ifEmpty { placeholder }
    val trailing: @Composable () -> Unit = { OptionKey(spec.name, label, onRemove) }

    when {
        spec.type == "bool" -> {
            val checked = when (value.lowercase()) {
                "true", "1", "yes" -> true
                "false", "0", "no" -> false
                else -> spec.default.equals("true", ignoreCase = true)
            }
            Column {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    SwitchRow(
                        title = label,
                        checked = checked,
                        onCheckedChange = { onValueChange(it.toString()) },
                        supporting = help,
                        modifier = Modifier.weight(1f)
                    )
                    if (onRemove != null) RemoveButton(onRemove, Modifier.offset(x = 12.dp))
                }
                (error ?: warning)?.takeIf { it.isNotBlank() }?.let {
                    Text(
                        it,
                        style = MaterialTheme.typography.bodySmall,
                        color = if (error != null) MaterialTheme.colorScheme.error else appColors.warn
                    )
                }
            }
        }

        spec.examples.isNotEmpty() && spec.exclusive -> SelectField(
            label = label,
            value = spec.examples.firstOrNull { it.value == value },
            options = spec.examples,
            onSelect = { onValueChange(it.value) },
            optionLabel = ::exampleName,
            optionDetail = ::exampleDetail,
            valueText = value,
            placeholder = hint.ifEmpty { "Choose" },
            help = help,
            error = error,
            warning = warning,
            required = spec.required,
            labelTrailing = trailing
        )

        spec.examples.isNotEmpty() -> SuggestionField(spec, label, value, onValueChange, hint, help, error, warning, trailing)

        else -> FormField(
            label = label,
            value = value,
            onValueChange = onValueChange,
            help = help,
            error = error,
            warning = warning,
            required = spec.required,
            placeholder = hint.ifEmpty { null },
            visualTransformation = optionTransformation(spec, value),
            labelTrailing = trailing
        )
    }
}

private fun optionTransformation(spec: BackendOptionSpec, value: String): VisualTransformation =
    if ((spec.sensitive || spec.isPassword) && value != "***") PasswordVisualTransformation() else VisualTransformation.None

/** Free text with a menu of the values that rclone suggests. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun SuggestionField(
    spec: BackendOptionSpec,
    label: String,
    value: String,
    onValueChange: (String) -> Unit,
    hint: String,
    help: String?,
    error: String?,
    warning: String?,
    labelTrailing: @Composable () -> Unit
) {
    var open by remember { mutableStateOf(false) }
    FieldFrame(label, help = help, error = error, warning = warning, required = spec.required, labelTrailing = labelTrailing) {
        ExposedDropdownMenuBox(expanded = open, onExpandedChange = { open = it }) {
            AppTextField(
                value = value,
                onValueChange = onValueChange,
                contentDescription = label,
                modifier = Modifier.menuAnchor(MenuAnchorType.PrimaryEditable),
                placeholder = hint.ifEmpty { null },
                isError = !error.isNullOrBlank(),
                visualTransformation = optionTransformation(spec, value),
                trailing = { Icon(Icons.Outlined.ArrowDropDown, "Suggestions", tint = MaterialTheme.colorScheme.onSurfaceVariant) }
            )
            ExposedDropdownMenu(
                expanded = open,
                onDismissRequest = { open = false },
                shape = MaterialTheme.shapes.medium,
                containerColor = MaterialTheme.colorScheme.surfaceContainer
            ) {
                spec.examples.forEach { example ->
                    AppMenuItem(
                        text = exampleName(example),
                        supporting = exampleDetail(example),
                        selected = example.value == value,
                        onClick = { open = false; onValueChange(example.value) }
                    )
                }
            }
        }
    }
}

@Composable
internal fun OptionKey(key: String, label: String, onRemove: (() -> Unit)? = null) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        if (!key.equals(label, ignoreCase = true)) {
            Text(
                key,
                style = MaterialTheme.typography.labelMedium,
                fontFamily = FontFamily.Monospace,
                color = appColors.textTertiary,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(start = 12.dp).widthIn(max = 160.dp)
            )
        }
        if (onRemove != null) RemoveButton(onRemove, Modifier.inTextLine())
    }
}

@Composable
private fun RemoveButton(onRemove: () -> Unit, modifier: Modifier = Modifier) =
    AppIconButton(Icons.Outlined.Close, "Remove option", onRemove, modifier)
