package com.mobilerclone.ui

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.NoteAdd
import androidx.compose.material.icons.outlined.Save
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.RectangleShape
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.mobilerclone.ui.components.AppDialog
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.AppMenuItem
import com.mobilerclone.ui.components.AppTopBar
import com.mobilerclone.ui.components.BackButton
import com.mobilerclone.ui.components.BarTitle
import com.mobilerclone.ui.components.DialogAction
import com.mobilerclone.ui.components.DialogText
import com.mobilerclone.ui.components.PrimaryButton
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.components.color
import com.mobilerclone.ui.explorer.LoadingBar
import com.mobilerclone.ui.explorer.counted
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.tabular

/** Edits a note or text file. The text fills the page between the bar and the status line. */
@Composable
fun TextEditorScreen(
    doc: EditorDocument,
    isSaving: Boolean,
    onContentChange: (String) -> Unit,
    onSave: (closeAfter: Boolean) -> Unit,
    onClose: () -> Unit
) {
    var monospace by remember { mutableStateOf(true) }
    var confirmDiscard by remember { mutableStateOf(false) }
    val scheme = MaterialTheme.colorScheme
    val close = { if (doc.isDirty) confirmDiscard = true else onClose() }
    BackHandler(onBack = close)
    // Without room for a file name beside it, the button moves down to the status line.
    val narrow = LocalConfiguration.current.screenWidthDp / LocalDensity.current.fontScale < 300f
    val saveButton = @Composable { PrimaryButton("Save", { onSave(false) }, enabled = !isSaving) }

    Surface(Modifier.fillMaxSize(), color = scheme.background) {
        Column {
            AppTopBar(
                title = doc.fileName,
                navigationIcon = {
                    BackButton(close, contentDescription = "Close editor")
                },
                menuContent = { close ->
                    AppMenuItem(
                        "Save and close",
                        { close(); onSave(true) },
                        icon = Icons.Outlined.Save,
                        enabled = !isSaving
                    )
                    AppMenuItem(
                        "Fixed-width font",
                        { close(); monospace = !monospace },
                        icon = AppIcons.Code,
                        selected = monospace
                    )
                },
                titleContent = {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        BarTitle(doc.fileName, "${doc.remote}:${doc.path}", Modifier.weight(1f))
                        if (!narrow) saveButton()
                    }
                }
            )
            Box(Modifier.weight(1f)) {
                TextField(
                    value = doc.content,
                    onValueChange = onContentChange,
                    modifier = Modifier.fillMaxSize().windowInsetsPadding(
                        WindowInsets.systemBars.union(WindowInsets.displayCutout).only(WindowInsetsSides.Horizontal)
                    ),
                    placeholder = { Text("Write your note here…", style = MaterialTheme.typography.bodyMedium) },
                    textStyle = MaterialTheme.typography.bodyMedium.copy(
                        fontFamily = if (monospace) FontFamily.Monospace else FontFamily.Default
                    ),
                    shape = RectangleShape,
                    colors = TextFieldDefaults.colors(
                        focusedContainerColor = Color.Transparent,
                        unfocusedContainerColor = Color.Transparent,
                        focusedIndicatorColor = Color.Transparent,
                        unfocusedIndicatorColor = Color.Transparent,
                        focusedPlaceholderColor = scheme.onSurfaceVariant,
                        unfocusedPlaceholderColor = scheme.onSurfaceVariant
                    )
                )
                if (isSaving) LoadingBar()
            }
            StatusLine(doc, isSaving, saveButton.takeIf { narrow })
        }
    }

    if (confirmDiscard) {
        AppDialog(
            title = "Save your changes?",
            onDismissRequest = { confirmDiscard = false },
            confirmLabel = "Save",
            onConfirm = {
                confirmDiscard = false
                onSave(true)
            },
            extraAction = DialogAction("Discard", {
                confirmDiscard = false
                onClose()
            }, danger = true)
        ) {
            DialogText("“${doc.fileName}” has changes that are not saved yet. If you discard them, they are lost.")
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun StatusLine(doc: EditorDocument, isSaving: Boolean, button: (@Composable () -> Unit)?) {
    val lines = remember(doc.content) { if (doc.content.isEmpty()) 0 else doc.content.count { it == '\n' } + 1 }
    val insets = WindowInsets.ime.union(
        WindowInsets.systemBars.union(WindowInsets.displayCutout).only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal)
    )
    val (icon, text, tone) = when {
        isSaving -> Triple(Icons.Outlined.Sync, "Saving…", Tone.INFO)
        doc.isDirty -> Triple(Icons.Outlined.Edit, "Not saved yet", Tone.WARN)
        doc.isNew -> Triple(NoteAddIcon, "New file", Tone.NEUTRAL)
        else -> Triple(Icons.Outlined.CheckCircle, "No changes", Tone.NEUTRAL)
    }
    Surface(color = MaterialTheme.colorScheme.surface) {
        Row(
            Modifier
                .fillMaxWidth()
                .windowInsetsPadding(insets)
                .heightIn(min = 40.dp)
                .padding(horizontal = Dimens.gutter, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            FlowRow(Modifier.weight(1f), horizontalArrangement = Arrangement.SpaceBetween) {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    Icon(icon, null, Modifier.size(18.dp), tint = tone.color())
                    Text(text, style = MaterialTheme.typography.labelLarge, color = tone.color())
                }
                Text(
                    "${counted(lines, "line")}, ${counted(doc.content.length, "character")}",
                    style = MaterialTheme.typography.bodyMedium.tabular(),
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            button?.invoke()
        }
    }
}

@Suppress("DEPRECATION")
private val NoteAddIcon = Icons.Outlined.NoteAdd
