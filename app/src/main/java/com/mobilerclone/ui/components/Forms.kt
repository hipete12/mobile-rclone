package com.mobilerclone.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowDropDown
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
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
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors
import com.mobilerclone.ui.theme.tabular
import kotlin.math.roundToInt

/** Label above, [content] in the middle, [help] or [error] below: the frame of every form control. */
@Composable
fun FieldFrame(
    label: String,
    modifier: Modifier = Modifier,
    help: String? = null,
    error: String? = null,
    warning: String? = null,
    required: Boolean = false,
    labelTrailing: (@Composable () -> Unit)? = null,
    content: @Composable () -> Unit
) {
    Column(modifier.fillMaxWidth()) {
        Row(Modifier.fillMaxWidth().padding(bottom = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                if (required) "$label (required)" else label,
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onSurface,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.weight(1f)
            )
            labelTrailing?.invoke()
        }
        content()
        val note = error?.takeIf { it.isNotBlank() } ?: warning?.takeIf { it.isNotBlank() } ?: help?.takeIf { it.isNotBlank() }
        if (note != null) {
            Text(
                note,
                style = MaterialTheme.typography.bodySmall,
                color = when (note) {
                    error -> MaterialTheme.colorScheme.error
                    warning -> appColors.warn
                    else -> MaterialTheme.colorScheme.onSurfaceVariant
                },
                modifier = Modifier.padding(top = 6.dp)
            )
        }
    }
}

/** Full-width text input on a tonal fill with its label above and help, warning or error text below. */
@Composable
fun FormField(
    label: String,
    value: String,
    onValueChange: (String) -> Unit,
    modifier: Modifier = Modifier,
    help: String? = null,
    error: String? = null,
    warning: String? = null,
    required: Boolean = false,
    placeholder: String? = null,
    enabled: Boolean = true,
    readOnly: Boolean = false,
    singleLine: Boolean = true,
    minLines: Int = 1,
    maxLines: Int = if (singleLine) 1 else Int.MAX_VALUE,
    leadingIcon: ImageVector? = null,
    trailing: (@Composable () -> Unit)? = null,
    labelTrailing: (@Composable () -> Unit)? = null,
    textStyle: TextStyle = MaterialTheme.typography.bodyLarge,
    visualTransformation: VisualTransformation = VisualTransformation.None,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default
) {
    FieldFrame(label, modifier, help, error, warning, required, labelTrailing) {
        AppTextField(
            value = value,
            onValueChange = onValueChange,
            contentDescription = label,
            placeholder = placeholder,
            enabled = enabled,
            readOnly = readOnly,
            isError = !error.isNullOrBlank(),
            singleLine = singleLine,
            minLines = minLines,
            maxLines = maxLines,
            leadingIcon = leadingIcon,
            trailing = trailing,
            textStyle = textStyle,
            visualTransformation = visualTransformation,
            keyboardOptions = keyboardOptions,
            keyboardActions = keyboardActions
        )
    }
}

/** The input of [FormField] on its own, for search and filter boxes. [contentDescription] names it. */
@Composable
fun AppTextField(
    value: String,
    onValueChange: (String) -> Unit,
    contentDescription: String,
    modifier: Modifier = Modifier,
    placeholder: String? = null,
    enabled: Boolean = true,
    readOnly: Boolean = false,
    isError: Boolean = false,
    singleLine: Boolean = true,
    minLines: Int = 1,
    maxLines: Int = if (singleLine) 1 else Int.MAX_VALUE,
    leadingIcon: ImageVector? = null,
    trailing: (@Composable () -> Unit)? = null,
    textStyle: TextStyle = MaterialTheme.typography.bodyLarge,
    visualTransformation: VisualTransformation = VisualTransformation.None,
    keyboardOptions: KeyboardOptions = KeyboardOptions.Default,
    keyboardActions: KeyboardActions = KeyboardActions.Default
) {
    val scheme = MaterialTheme.colorScheme
    OutlinedTextField(
        value = value,
        onValueChange = onValueChange,
        modifier = modifier.fillMaxWidth().semantics { this.contentDescription = contentDescription },
        enabled = enabled,
        readOnly = readOnly,
        textStyle = textStyle,
        placeholder = placeholder?.let {
            { Text(it, style = textStyle, maxLines = if (singleLine) 1 else 3, overflow = TextOverflow.Ellipsis) }
        },
        leadingIcon = leadingIcon?.let { { Icon(it, null) } },
        trailingIcon = trailing,
        isError = isError,
        visualTransformation = visualTransformation,
        keyboardOptions = keyboardOptions,
        keyboardActions = keyboardActions,
        singleLine = singleLine,
        minLines = minLines,
        maxLines = maxLines,
        shape = MaterialTheme.shapes.small,
        colors = OutlinedTextFieldDefaults.colors(
            focusedContainerColor = scheme.surfaceContainerHighest,
            unfocusedContainerColor = scheme.surfaceContainerHighest,
            errorContainerColor = scheme.surfaceContainerHighest,
            disabledContainerColor = scheme.surfaceContainerHighest.copy(alpha = 0.5f),
            unfocusedBorderColor = Color.Transparent,
            disabledBorderColor = Color.Transparent,
            disabledTextColor = scheme.onSurfaceVariant,
            focusedPlaceholderColor = scheme.onSurfaceVariant,
            unfocusedPlaceholderColor = scheme.onSurfaceVariant
        )
    )
}

/**
 * Looks like [FormField] and opens a menu with [options]. Long values end with an ellipsis. Pass
 * `value = null` with [valueText] to show something that is not among the options.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun <T> SelectField(
    label: String,
    value: T?,
    options: List<T>,
    onSelect: (T) -> Unit,
    optionLabel: (T) -> String,
    modifier: Modifier = Modifier,
    optionDetail: (T) -> String? = { null },
    valueText: String = value?.let(optionLabel).orEmpty(),
    placeholder: String = "Choose",
    help: String? = null,
    error: String? = null,
    warning: String? = null,
    required: Boolean = false,
    enabled: Boolean = true,
    labelTrailing: (@Composable () -> Unit)? = null
) {
    var open by remember { mutableStateOf(false) }
    val scheme = MaterialTheme.colorScheme
    FieldFrame(label, modifier, help, error, warning, required, labelTrailing) {
        ExposedDropdownMenuBox(expanded = open, onExpandedChange = { if (enabled) open = it }) {
            Row(
                modifier = Modifier
                    .menuAnchor(MenuAnchorType.PrimaryNotEditable, enabled)
                    .fillMaxWidth()
                    .clip(MaterialTheme.shapes.small)
                    .background(scheme.surfaceContainerHighest)
                    .heightIn(min = 56.dp)
                    .padding(start = 16.dp, end = 12.dp)
                    .semantics { contentDescription = label },
                verticalAlignment = Alignment.CenterVertically
            ) {
                Text(
                    valueText.ifEmpty { placeholder },
                    style = MaterialTheme.typography.bodyLarge,
                    color = if (valueText.isEmpty() || !enabled) scheme.onSurfaceVariant else scheme.onSurface,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f)
                )
                Icon(Icons.Outlined.ArrowDropDown, null, tint = scheme.onSurfaceVariant)
            }
            ExposedDropdownMenu(
                expanded = open,
                onDismissRequest = { open = false },
                shape = MaterialTheme.shapes.medium,
                containerColor = scheme.surfaceContainer
            ) {
                options.forEach { option ->
                    AppMenuItem(
                        text = optionLabel(option),
                        supporting = optionDetail(option),
                        selected = option == value,
                        onClick = { open = false; onSelect(option) }
                    )
                }
            }
        }
    }
}

/** Title and explanation left, switch right; the whole row toggles. */
@Composable
fun SwitchRow(
    title: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    supporting: String? = null,
    enabled: Boolean = true
) {
    Row(
        modifier = modifier
            .fillMaxWidth()
            .toggleable(checked, enabled = enabled, role = Role.Switch, onValueChange = onCheckedChange)
            .heightIn(min = 56.dp)
            .padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically
    ) {
        Column(Modifier.weight(1f)) {
            Text(
                title,
                style = MaterialTheme.typography.bodyLarge,
                color = MaterialTheme.colorScheme.onSurface.copy(alpha = if (enabled) 1f else 0.38f)
            )
            if (!supporting.isNullOrEmpty()) {
                Text(
                    supporting,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = if (enabled) 1f else 0.38f)
                )
            }
        }
        Spacer(Modifier.width(16.dp))
        Switch(
            checked = checked,
            onCheckedChange = null,
            enabled = enabled,
            colors = SwitchDefaults.colors(
                checkedTrackColor = appColors.accentFill,
                checkedThumbColor = appColors.onAccentFill,
                uncheckedThumbColor = MaterialTheme.colorScheme.outline,
                uncheckedTrackColor = MaterialTheme.colorScheme.surfaceContainerHighest
            )
        )
    }
}

/** Label left, current value right in equal-width digits, slider below over the full width. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SliderRow(
    label: String,
    valueText: String,
    value: Float,
    onValueChange: (Float) -> Unit,
    valueRange: ClosedFloatingPointRange<Float>,
    modifier: Modifier = Modifier,
    steps: Int = 0,
    help: String? = null,
    enabled: Boolean = true,
    error: String? = null,
    warning: String? = null,
    valueField: (@Composable () -> Unit)? = null,
    onValueChangeFinished: (() -> Unit)? = null
) {
    val scheme = MaterialTheme.colorScheme
    Column(modifier.fillMaxWidth()) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(label, style = MaterialTheme.typography.labelLarge, color = scheme.onSurface, modifier = Modifier.weight(1f))
            if (valueField == null) {
                Text(valueText, style = MaterialTheme.typography.labelLarge.tabular(), color = scheme.onSurfaceVariant, maxLines = 1)
            }
        }
        val colors = SliderDefaults.colors(
            thumbColor = scheme.primary,
            activeTrackColor = scheme.primary,
            inactiveTrackColor = scheme.surfaceContainerHighest,
            activeTickColor = Color.Transparent,
            inactiveTickColor = Color.Transparent
        )
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Slider(
                value = value,
                onValueChange = onValueChange,
                valueRange = valueRange,
                steps = steps,
                enabled = enabled,
                onValueChangeFinished = onValueChangeFinished,
                colors = colors,
                modifier = Modifier.weight(1f).semantics { contentDescription = label; stateDescription = valueText },
                thumb = { Box(Modifier.size(20.dp).clip(androidx.compose.foundation.shape.CircleShape).background(scheme.primary)) },
                track = { state ->
                    SliderDefaults.Track(
                        sliderState = state,
                        modifier = Modifier.heightIn(max = 6.dp),
                        colors = colors,
                        enabled = enabled,
                        drawStopIndicator = null,
                        thumbTrackGapSize = 0.dp,
                        trackInsideCornerSize = 0.dp
                    )
                }
            )
            valueField?.invoke()
        }
        if (error != null) {
            Text(error, style = MaterialTheme.typography.bodySmall, color = scheme.error)
        } else if (warning != null) {
            Text(warning, style = MaterialTheme.typography.bodySmall, color = appColors.warn)
        }
        if (!help.isNullOrEmpty()) {
            Text(help, style = MaterialTheme.typography.bodySmall, color = scheme.onSurfaceVariant)
        }
    }
}

/** A low box for a short number, beside its slider. */
@Composable
private fun NumberBox(
    value: String,
    onValueChange: (String) -> Unit,
    contentDescription: String,
    isError: Boolean,
    keyboardOptions: KeyboardOptions,
    keyboardActions: KeyboardActions
) {
    val scheme = MaterialTheme.colorScheme
    var focused by remember { mutableStateOf(false) }
    val border = if (isError) scheme.error else if (focused) scheme.primary else Color.Transparent
    BasicTextField(
        value = value,
        onValueChange = onValueChange,
        modifier = Modifier.width(72.dp).onFocusChanged { focused = it.isFocused }
            .semantics { this.contentDescription = contentDescription },
        textStyle = MaterialTheme.typography.bodyLarge.tabular().copy(color = scheme.onSurface, textAlign = TextAlign.Center),
        singleLine = true,
        cursorBrush = SolidColor(scheme.primary),
        keyboardOptions = keyboardOptions,
        keyboardActions = keyboardActions,
        decorationBox = { input ->
            Box(
                Modifier
                    .heightIn(min = Dimens.controlHeight)
                    .background(scheme.surfaceContainerHighest, MaterialTheme.shapes.small)
                    .border(2.dp, border, MaterialTheme.shapes.small)
                    .padding(horizontal = 8.dp),
                contentAlignment = Alignment.Center
            ) { input() }
        }
    )
}

/** The number in [text], or null when it is not a whole number within [range]. */
fun parseCount(text: String, range: IntRange): Int? = text.trim().toIntOrNull()?.takeIf { it in range }

/**
 * Slider for a count, with a box that also takes numbers beyond the end of the slider, up to the end
 * of [range]. Read the number with [parseCount]. [many] is the warning for numbers beyond the slider.
 */
@Composable
fun NumberRow(
    label: String,
    text: String,
    onTextChange: (String) -> Unit,
    range: IntRange,
    sliderMax: Int,
    many: String,
    modifier: Modifier = Modifier,
    help: String? = null
) {
    val number = parseCount(text, range)
    val focus = LocalFocusManager.current
    // The slider stays where it was while the box holds something else than a number.
    var position by remember { mutableIntStateOf(number ?: range.first) }
    if (number != null) position = number
    SliderRow(
        label = label,
        valueText = "$position",
        value = position.coerceAtMost(sliderMax).toFloat(),
        onValueChange = {
            val chosen = it.roundToInt()
            // The slider also reports its own end when it shows a larger number.
            if (chosen != position.coerceAtMost(sliderMax)) onTextChange("$chosen")
        },
        valueRange = range.first.toFloat()..sliderMax.toFloat(),
        modifier = modifier,
        steps = sliderMax - range.first - 1,
        help = help,
        error = if (number == null) "Enter a whole number from ${range.first} to ${range.last}." else null,
        warning = many.takeIf { position > sliderMax },
        valueField = {
            NumberBox(
                value = text,
                onValueChange = onTextChange,
                contentDescription = "$label, number",
                isError = number == null,
                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number, imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { focus.clearFocus() })
            )
        }
    )
}

/**
 * Pick one of a few [options]. Chips wrap onto further lines, so that none is ever cut off. The
 * selected one has a check mark (or keeps its [optionIcon]).
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun <T> ChoiceChips(
    options: List<T>,
    selected: T,
    onSelect: (T) -> Unit,
    optionLabel: (T) -> String,
    modifier: Modifier = Modifier,
    optionIcon: (T) -> ImageVector? = { null },
    enabled: Boolean = true
) {
    FlowRow(modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        options.forEach { option ->
            AppChip(
                text = optionLabel(option),
                selected = option == selected,
                onClick = { onSelect(option) },
                icon = optionIcon(option),
                enabled = enabled
            )
        }
    }
}

/** A single choice or filter chip, for rows that scroll or mix with other controls. */
@Composable
fun AppChip(
    text: String,
    selected: Boolean,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    icon: ImageVector? = null,
    enabled: Boolean = true
) {
    val scheme = MaterialTheme.colorScheme
    val glyph = icon ?: if (selected) Icons.Outlined.Check else null
    FilterChip(
        selected = selected,
        onClick = onClick,
        label = { Text(text, style = MaterialTheme.typography.labelLarge, maxLines = 1, overflow = TextOverflow.Ellipsis) },
        modifier = modifier.heightIn(min = 36.dp),
        enabled = enabled,
        leadingIcon = glyph?.let { { Icon(it, null, Modifier.size(18.dp)) } },
        shape = MaterialTheme.shapes.small,
        colors = FilterChipDefaults.filterChipColors(
            containerColor = scheme.surfaceContainerHighest,
            labelColor = scheme.onSurfaceVariant,
            iconColor = scheme.onSurfaceVariant,
            selectedContainerColor = scheme.primaryContainer,
            selectedLabelColor = scheme.onPrimaryContainer,
            selectedLeadingIconColor = scheme.onPrimaryContainer
        ),
        border = null
    )
}

/**
 * The switch of the picture viewer and the video player between the [small] copy in the media cache
 * and the original. It starts where the title of the bar above it does.
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun CopySwitch(small: Boolean, onSwitch: (Boolean) -> Unit, modifier: Modifier = Modifier) {
    FlowRow(modifier.padding(start = 56.dp, end = 4.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        AppChip("Small copy", small, { onSwitch(true) })
        AppChip("Original", !small, { onSwitch(false) })
    }
}
