package com.mobilerclone.ui.explorer

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.FilterAlt
import androidx.compose.material.icons.outlined.Label
import androidx.compose.material.icons.outlined.StarBorder
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.tags.FAVORITE
import com.mobilerclone.tags.TagCondition
import com.mobilerclone.tags.TagFilter
import com.mobilerclone.tags.TagTest
import com.mobilerclone.tags.sameTag
import com.mobilerclone.tags.tagNumber
import com.mobilerclone.tags.tagProblem
import com.mobilerclone.ui.ListedTags
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.TagShare
import com.mobilerclone.ui.components.AppChip
import com.mobilerclone.ui.components.AppDialog
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppTextField
import com.mobilerclone.ui.components.Banner
import com.mobilerclone.ui.components.BarAction
import com.mobilerclone.ui.components.ChoiceChips
import com.mobilerclone.ui.components.DialogAction
import com.mobilerclone.ui.components.DialogText
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.SelectField
import com.mobilerclone.ui.components.SwitchRow
import com.mobilerclone.ui.components.TonalButton
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors

@Suppress("DEPRECATION")
internal val TagIcon = Icons.Outlined.Label

internal fun tagLabel(tag: String): String = if (sameTag(tag, FAVORITE)) "Favorite" else tag

internal fun favoriteLabel(isFavorite: Boolean) = if (isFavorite) "Remove from favorites" else "Add to favorites"

/** The star of the bars, for one file or all that are selected. */
@Composable
internal fun favoriteAction(isFavorite: Boolean, onToggle: () -> Unit) = BarAction(
    if (isFavorite) Icons.Filled.Star else Icons.Outlined.StarBorder,
    favoriteLabel(isFavorite), onToggle,
    tint = if (isFavorite) appColors.star else null
)

/** The star at the end of a row. */
@Composable
internal fun FavoriteButton(isFavorite: Boolean, onToggle: () -> Unit) = AppIconButton(
    if (isFavorite) Icons.Filled.Star else Icons.Outlined.StarBorder,
    favoriteLabel(isFavorite),
    onToggle,
    modifier = Modifier.width(40.dp),
    tint = if (isFavorite) appColors.star else MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.6f)
)

/** Says that not everything is shown, for as long as that is so. */
@Composable
internal fun TagFilterBanner(state: MainUiState, shown: Int, controller: MainController, onChange: () -> Unit, modifier: Modifier = Modifier) {
    val filter = state.tags.filter ?: return
    Banner(
        title = "Filtered by ${filter.label}",
        message = "$shown of ${counted(state.filesWithoutTagFilter, "file")}",
        tone = Tone.WARN,
        icon = Icons.Outlined.FilterAlt,
        titleMaxLines = 2,
        onClick = onChange,
        trailing = { AppIconButton(Icons.Outlined.Close, "Show all files", { controller.tagging.setFilter(null) }) },
        modifier = modifier
    )
}

/** Shows the tags of these files, and adds or removes them. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun TagDialog(files: List<FileEntry>, tags: ListedTags, controller: MainController, onDismiss: () -> Unit) {
    var name by remember { mutableStateOf("") }
    var problem by remember { mutableStateOf<String?>(null) }
    val single = files.singleOrNull()
    val error = files.firstNotNullOfOrNull { tags.errors[RcloneConfigHelper.parentPath(it.path)] }
    fun add(tag: String) {
        problem = tagProblem(tag)
        if (problem != null) return
        controller.tagging.set(files, tag, on = true)
        name = ""
    }
    AppDialog(
        title = if (single != null) "Tags" else "Tags of ${files.size} files",
        onDismissRequest = onDismiss,
        confirmLabel = "Done",
        dismissLabel = null,
        onConfirm = {
            // Typed, and not added yet.
            if (name.isNotBlank() && error == null) add(name)
            if (problem == null) onDismiss()
        }
    ) {
        if (single != null) {
            Text(single.name, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 2, overflow = TextOverflow.Ellipsis)
        }
        if (error != null) {
            Text(error, style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.error)
            DialogText("Nothing is changed, so that what the file says is not lost.")
            return@AppDialog
        }
        val shown = listOf(FAVORITE) + tags.listed.filterNot { sameTag(it, FAVORITE) }
        Column {
            for (tag in shown) {
                if (single != null) {
                    val value = tags.value(single, tag)
                    SwitchRow(
                        tagLabel(tag), value > 0.0, { controller.tagging.set(files, tag, it) },
                        supporting = if (value > 0.0 && value < 1.0) "Value ${tagNumber(value)}" else null
                    )
                } else {
                    SharedTag(tag, tags.share(files, tag), tags.count(files, tag), files.size) { controller.tagging.set(files, tag, it) }
                }
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            AppTextField(
                value = name,
                onValueChange = { name = it; problem = null },
                contentDescription = "New tag",
                placeholder = "New tag",
                isError = problem != null,
                modifier = Modifier.weight(1f),
                keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
                keyboardActions = KeyboardActions(onDone = { add(name) })
            )
            TonalButton("Add", { add(name) }, enabled = name.isNotBlank())
        }
        problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error) }
        val suggested = tags.suggested.filterNot { sameTag(it, FAVORITE) }
        if (suggested.isNotEmpty()) {
            Text(
                "From other folders",
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(top = 4.dp).semantics { heading() }
            )
            FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                for (tag in suggested) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        AppChip(tag, selected = false, onClick = { add(tag) }, icon = Icons.Outlined.Add, modifier = Modifier.weight(1f, fill = false))
                        AppIconButton(
                            Icons.Outlined.Close, "Don't suggest $tag", { controller.tagging.forgetSuggestion(tag) },
                            modifier = Modifier.width(32.dp)
                        )
                    }
                }
            }
        }
    }
}

/** A tag that some of several files have. It can be added and removed whatever they have now. */
@Composable
private fun SharedTag(tag: String, share: TagShare, count: Int, total: Int, onSet: (Boolean) -> Unit) {
    Row(Modifier.fillMaxWidth().heightIn(min = 56.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(tagLabel(tag), style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                when (share) {
                    TagShare.ALL -> "On all of them"
                    TagShare.SOME -> "On $count of $total"
                    TagShare.NONE -> "On none"
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant
            )
        }
        GhostButton("Remove", { onSet(false) })
        TonalButton("Add", { onSet(true) })
    }
}

private enum class Test(val label: String) { HAS("has it"), HAS_NOT("does not have it"), ABOVE("is above"), BELOW("is below") }

private data class Draft(val tag: String, val test: Test = Test.HAS, val limit: String = "0.5") {
    /** Null when it is no number from 0 to 1. */
    val number: Double? get() = limit.trim().replace(',', '.').toDoubleOrNull()?.takeIf { it in 0.0..1.0 }
    val needsNumber: Boolean get() = test == Test.ABOVE || test == Test.BELOW

    fun toCondition() = TagCondition(
        tag,
        when (test) {
            Test.HAS -> TagTest.Has
            Test.HAS_NOT -> TagTest.HasNot
            Test.ABOVE -> TagTest.Above(number ?: 0.0)
            Test.BELOW -> TagTest.Below(number ?: 0.0)
        }
    )

    companion object {
        fun of(condition: TagCondition) = when (val test = condition.test) {
            TagTest.Has -> Draft(condition.tag)
            TagTest.HasNot -> Draft(condition.tag, Test.HAS_NOT)
            is TagTest.Above -> Draft(condition.tag, Test.ABOVE, tagNumber(test.limit))
            is TagTest.Below -> Draft(condition.tag, Test.BELOW, tagNumber(test.limit))
        }
    }
}

/** One tap on a tag is enough, and several conditions can be combined. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun TagFilterDialog(tags: ListedTags, onDismiss: () -> Unit, onApply: (TagFilter?) -> Unit) {
    val filter = tags.filter
    val names = (tags.listed + filter?.conditions.orEmpty().map { it.tag }).distinctBy { it.lowercase() }
    val single = filter?.singleTag
    var drafts by remember { mutableStateOf(if (filter != null && single == null) filter.conditions.map(Draft::of) else null) }
    var any by remember { mutableStateOf(filter?.any ?: false) }
    var onlyKnown by remember { mutableStateOf(filter?.onlyKnown ?: false) }
    val showAll = if (filter != null) DialogAction("Show all files", { onApply(null) }) else null

    val conditions = drafts
    if (names.isEmpty() || conditions == null) {
        AppDialog(
            title = "Filter by tags",
            onDismissRequest = onDismiss,
            confirmLabel = null,
            extraAction = showAll,
            dismissLabel = if (names.isEmpty()) "Close" else "Cancel"
        ) {
            if (names.isEmpty()) {
                DialogText("No file here has a tag yet. Tap the star of a file, or choose “Tags…” in its menu.")
            } else {
                FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    names.forEach { tag ->
                        AppChip(
                            tagLabel(tag), selected = single != null && sameTag(tag, single),
                            onClick = { onApply(TagFilter.has(tag)) },
                            icon = if (sameTag(tag, FAVORITE)) Icons.Filled.Star else null
                        )
                    }
                }
                GhostButton("Values and several tags…", { drafts = listOf(Draft(single ?: names.first())) })
            }
        }
        return
    }

    AppDialog(
        title = "Filter by tags",
        onDismissRequest = onDismiss,
        confirmLabel = "Filter",
        confirmEnabled = conditions.isNotEmpty() && conditions.all { !it.needsNumber || it.number != null },
        extraAction = showAll,
        onConfirm = { onApply(TagFilter(conditions.map { it.toCondition() }, any && conditions.size > 1, onlyKnown)) }
    ) {
        conditions.forEachIndexed { i, draft ->
            fun change(next: Draft) { drafts = conditions.toMutableList().also { it[i] = next } }
            SelectField(
                if (i == 0) "Show files whose tag" else if (any) "or whose tag" else "and whose tag",
                draft.tag, names, { change(draft.copy(tag = it)) }, ::tagLabel,
                labelTrailing = if (conditions.size > 1) {
                    { AppIconButton(Icons.Outlined.Close, "Remove condition", { drafts = conditions.filterIndexed { at, _ -> at != i } }) }
                } else {
                    null
                }
            )
            ChoiceChips(Test.entries, draft.test, { change(draft.copy(test = it)) }, Test::label)
            if (draft.needsNumber) {
                Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                    AppTextField(
                        value = draft.limit,
                        onValueChange = { change(draft.copy(limit = it)) },
                        contentDescription = "Value",
                        isError = draft.number == null,
                        modifier = Modifier.width(96.dp),
                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Decimal, imeAction = ImeAction.Done)
                    )
                    DialogText(if (draft.number == null) "Enter a number from 0 to 1." else "A value from 0 to 1", Modifier.weight(1f))
                }
            }
        }
        GhostButton("Add a condition", { drafts = conditions + Draft(names.first()) }, icon = Icons.Outlined.Add)
        if (conditions.size > 1) {
            ChoiceChips(listOf(false, true), any, { any = it }, { if (it) "One is enough" else "All must fit" })
        }
        SwitchRow(
            "Only files with a value", onlyKnown, { onlyKnown = it },
            supporting = "A file that was never given one counts as 0. This leaves such files out."
        )
    }
}

/** A small star on a picture. */
@Composable
internal fun FavoriteMark(modifier: Modifier = Modifier) =
    Icon(Icons.Filled.Star, "Favorite", modifier.size(Dimens.iconSmall), tint = appColors.star)
