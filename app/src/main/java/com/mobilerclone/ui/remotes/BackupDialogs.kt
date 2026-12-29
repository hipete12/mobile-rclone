package com.mobilerclone.ui.remotes

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.components.AppDialog
import com.mobilerclone.ui.components.ChoiceChips
import com.mobilerclone.ui.components.DialogText
import com.mobilerclone.ui.components.FormField
import com.mobilerclone.ui.components.FullScreenDialog
import com.mobilerclone.ui.components.SwitchRow
import com.mobilerclone.ui.components.TonalButton
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.theme.Dimens
import kotlinx.coroutines.launch

/** Result of the last export: text and whether it worked. */
private data class Outcome(val text: String, val ok: Boolean)

@Composable
private fun OutcomeNote(outcome: Outcome) = Note(outcome.text, if (outcome.ok) Tone.SECURE else Tone.DANGER)

@Composable
internal fun ImportConfDialog(
    initialText: String,
    onPickFile: () -> Unit,
    onDismiss: () -> Unit,
    onImport: (content: String, merge: Boolean) -> Unit
) {
    var confText by remember(initialText) { mutableStateOf(initialText) }
    var merge by remember { mutableStateOf(true) }
    val preview = remember(confText) { RcloneConfigHelper.previewRcloneConf(confText) }

    FullScreenDialog(
        title = "Import rclone.conf",
        onDismissRequest = onDismiss,
        confirmLabel = "Import",
        confirmEnabled = confText.isNotBlank(),
        onConfirm = { onImport(confText, merge) }
    ) {
        DialogText("Copy the remotes of an existing rclone setup into the encrypted vault.")
        TonalButton("Open file", onPickFile, Modifier.fillMaxWidth(), icon = Icons.Outlined.FolderOpen)
        FormField(
            label = "Contents of rclone.conf",
            value = confText,
            onValueChange = { confText = it },
            placeholder = "Paste the text here, or open the file",
            singleLine = false,
            minLines = 6,
            maxLines = 12,
            textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace)
        )
        if (preview.isNotEmpty()) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(
                    if (preview.size == 1) "1 remote found" else "${preview.size} remotes found",
                    style = MaterialTheme.typography.labelLarge
                )
                preview.forEach { section ->
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Icon(
                            typeGlyph(section.type), null,
                            Modifier.size(Dimens.iconSmall), tint = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                        Column(Modifier.weight(1f)) {
                            Text(
                                section.name,
                                style = MaterialTheme.typography.bodyMedium,
                                fontWeight = FontWeight.Medium,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                typeName(section.type),
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                    }
                }
            }
        }
        SwitchRow(
            title = "Keep the remotes I already have",
            checked = merge,
            onCheckedChange = { merge = it },
            supporting = if (merge) {
                "Only remotes with the same name are replaced."
            } else {
                "Everything in the vault is replaced with the imported remotes."
            }
        )
    }
}

/** Shares the settings as a plain rclone.conf. */
@Composable
internal fun ExportConfDialog(
    controller: MainController,
    onDismiss: () -> Unit,
    onShareText: (title: String, content: String) -> Unit
) {
    val scope = rememberCoroutineScope()
    var outcome by remember { mutableStateOf<Outcome?>(null) }
    AppDialog(
        title = "Export rclone.conf",
        onDismissRequest = onDismiss,
        dismissLabel = "Close",
        confirmLabel = "Export",
        onConfirm = {
            scope.launch {
                runCatching { controller.backend.exportConf() }
                    .onSuccess { conf ->
                        onShareText("rclone.conf", conf)
                        outcome = Outcome("rclone.conf is ready to share.", true)
                    }
                    .onFailure { outcome = Outcome(it.message ?: "The export failed.", false) }
            }
        }
    ) {
        DialogText("Shares all remotes as a standard configuration file that rclone can read on any computer.")
        Note("The file is not encrypted. Anyone who has it can use your remotes. To keep a copy, make an encrypted backup instead.", Tone.WARN)
        outcome?.let { OutcomeNote(it) }
    }
}

private enum class BackupMode(val label: String) { CREATE("Create"), RESTORE("Restore") }

/** Makes or restores a backup of all remotes that is protected with a passphrase. */
@Composable
internal fun BackupDialog(
    controller: MainController,
    onDismiss: () -> Unit,
    onShareText: (title: String, content: String) -> Unit
) {
    val scope = rememberCoroutineScope()
    var mode by remember { mutableStateOf(BackupMode.CREATE) }
    var passphrase by remember { mutableStateOf("") }
    var backupText by remember { mutableStateOf("") }
    var outcome by remember { mutableStateOf<Outcome?>(null) }
    val creating = mode == BackupMode.CREATE

    FullScreenDialog(
        title = "Encrypted backup",
        onDismissRequest = onDismiss,
        dismissLabel = "Close",
        confirmLabel = if (creating) "Create backup" else "Restore",
        confirmEnabled = if (creating) passphrase.length >= 8 else passphrase.isNotBlank() && backupText.isNotBlank(),
        onConfirm = {
            if (creating) {
                scope.launch {
                    runCatching { controller.backend.exportPqVault(passphrase) }
                        .onSuccess { b64 ->
                            onShareText("mobile-rclone.pqrclone", b64)
                            outcome = Outcome("The backup is ready to share.", true)
                        }
                        .onFailure { outcome = Outcome(it.message ?: "The backup failed.", false) }
                }
            } else {
                controller.importPqVault(passphrase, backupText, true)
                onDismiss()
            }
        }
    ) {
        ChoiceChips(
            options = BackupMode.entries,
            selected = mode,
            onSelect = { mode = it; outcome = null },
            optionLabel = { it.label }
        )
        DialogText(
            if (creating) {
                "Puts all remotes into one encrypted .pqrclone text that you can keep or restore on another device, computers included."
            } else {
                "Brings back the remotes from a .pqrclone backup. Remotes you already have stay, unless the backup has one with the same name."
            }
        )
        if (!creating) {
            FormField(
                label = "Backup",
                value = backupText,
                onValueChange = { backupText = it },
                placeholder = "Paste the backup text here",
                singleLine = false,
                minLines = 4,
                maxLines = 8,
                textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = FontFamily.Monospace)
            )
        }
        FormField(
            label = "Passphrase",
            value = passphrase,
            onValueChange = { passphrase = it },
            visualTransformation = PasswordVisualTransformation(),
            help = if (creating) {
                "At least 8 characters. You need it to restore the backup, and it can't be recovered."
            } else {
                "The one you chose when you made the backup."
            }
        )
        outcome?.let { OutcomeNote(it) }
    }
}
