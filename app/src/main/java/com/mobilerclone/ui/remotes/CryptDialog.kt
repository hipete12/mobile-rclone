package com.mobilerclone.ui.remotes

import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Key
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.CryptSetupRequest
import com.mobilerclone.rclone.EntropyEstimate
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.components.AppMenu
import com.mobilerclone.ui.components.AppMenuItem
import com.mobilerclone.ui.components.ChoiceChips
import com.mobilerclone.ui.components.DialogText
import com.mobilerclone.ui.components.FieldFrame
import com.mobilerclone.ui.components.FormField
import com.mobilerclone.ui.components.FullScreenDialog
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.SelectField
import com.mobilerclone.ui.components.SwitchRow
import com.mobilerclone.ui.components.Tone
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

private enum class NameEncryption(val value: String, val label: String, val help: String) {
    STANDARD("standard", "Encrypted", "Names are encrypted. Very long names may not fit on some services."),
    OBFUSCATE("obfuscate", "Obfuscated", "Names are only scrambled, not encrypted."),
    OFF("off", "Off", "Names stay readable. Only the contents are encrypted.")
}

/** Sets up a remote that encrypts everything before it is stored in a folder of another remote. */
@Composable
internal fun CryptDialog(
    availableRemotes: List<RemoteInfo>,
    initialBaseRemote: String,
    controller: MainController,
    onDismiss: () -> Unit,
    onCreate: (CryptSetupRequest) -> Unit
) {
    val scope = rememberCoroutineScope()
    var cryptName by remember {
        mutableStateOf("$initialBaseRemote-crypt".takeIf(RcloneConfigHelper::isValidRemoteName) ?: "vault-crypt")
    }
    var baseRemote by remember { mutableStateOf(initialBaseRemote) }
    var subPath by remember { mutableStateOf("vault") }
    var password by remember { mutableStateOf("") }
    var salt by remember { mutableStateOf("") }
    var nameEncryption by remember { mutableStateOf(NameEncryption.STANDARD) }
    var encryptDirs by remember { mutableStateOf(true) }
    var strength by remember { mutableStateOf<EntropyEstimate?>(null) }

    LaunchedEffect(password) {
        strength = if (password.isEmpty()) {
            null
        } else {
            runCatching { controller.backend.estimateEntropy(password) }.getOrNull()
        }
    }

    fun generate(bits: Int, onSecret: (String) -> Unit) {
        scope.launch {
            runCatching { controller.backend.generateSecret(bits) }.onSuccess { onSecret(it.secret) }
        }
    }

    val nameError = if (cryptName.isNotBlank() && !RcloneConfigHelper.isValidRemoteName(cryptName)) {
        "Use letters, digits, dots, dashes and underscores, and start with a letter or digit."
    } else {
        null
    }

    FullScreenDialog(
        title = "New encrypted remote",
        onDismissRequest = onDismiss,
        confirmLabel = "Create",
        confirmEnabled = cryptName.isNotBlank() && nameError == null && baseRemote.isNotBlank() && password.isNotBlank(),
        onConfirm = {
            val cleanSub = subPath.trim().trimStart('/')
            val target = if (cleanSub.isEmpty()) "$baseRemote:" else "$baseRemote:$cleanSub"
            onCreate(
                CryptSetupRequest(
                    name = cryptName.trim(),
                    targetRemote = target,
                    password = password,
                    salt = salt,
                    filenameEncryption = nameEncryption.value,
                    directoryNameEncryption = encryptDirs
                )
            )
        }
    ) {
        DialogText("Files you put into this remote are encrypted on this device, then stored in a folder of another remote.")
        FormField(
            label = "Name",
            value = cryptName,
            onValueChange = { cryptName = it },
            placeholder = "For example vault",
            error = nameError
        )
        SelectField(
            label = "Store the encrypted files in",
            value = baseRemote,
            options = availableRemotes.filterNot { it.isCrypt }.map { it.name },
            onSelect = { baseRemote = it },
            optionLabel = { it },
            optionDetail = { option -> availableRemotes.firstOrNull { it.name == option }?.let(::remoteSummary) }
        )
        FormField(
            label = "Folder on that remote",
            value = subPath,
            onValueChange = { subPath = it },
            placeholder = "For example bucket/vault",
            help = "Leave empty to use the whole remote."
        )

        val secretStyle = MaterialTheme.typography.bodyLarge.copy(fontFamily = FontFamily.Monospace)
        Column {
            FormField(
                label = "Password",
                value = password,
                onValueChange = { password = it },
                required = true,
                textStyle = secretStyle,
                labelTrailing = {
                    GenerateButton { bits -> generate(bits) { password = it } }
                }
            )
            val estimate = strength
            if (estimate == null) {
                Text(
                    "Without this password nobody can read the files, including you.",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 6.dp)
                )
            } else {
                val (tone, word) = when {
                    estimate.pqBits >= 128 -> Tone.SECURE to "Strong"
                    estimate.pqBits >= 64 -> Tone.WARN to "Fair"
                    else -> Tone.DANGER to "Weak"
                }
                Note(
                    "$word: ${estimate.classicalBits.roundToInt()} bits of entropy, " +
                        "${estimate.pqBits.roundToInt()} against quantum computers",
                    tone,
                    Modifier.padding(top = 6.dp)
                )
            }
        }
        FormField(
            label = "Salt (recommended)",
            value = salt,
            onValueChange = { salt = it },
            textStyle = secretStyle,
            help = "A second password that makes the first one harder to guess. Keep it as safe.",
            labelTrailing = {
                GhostButton(
                    "Generate", { generate(256) { salt = it } },
                    modifier = Modifier.inTextLine(), icon = Icons.Outlined.Key
                )
            }
        )

        FieldFrame("File names", help = nameEncryption.help) {
            ChoiceChips(
                options = NameEncryption.entries,
                selected = nameEncryption,
                onSelect = { nameEncryption = it },
                optionLabel = { it.label }
            )
        }
        SwitchRow("Encrypt folder names", encryptDirs, { encryptDirs = it })
    }
}

@Composable
private fun GenerateButton(onGenerate: (bits: Int) -> Unit) {
    var open by remember { mutableStateOf(false) }
    Box {
        GhostButton("Generate", { open = true }, Modifier.inTextLine(), icon = Icons.Outlined.Key)
        AppMenu(expanded = open, onDismissRequest = { open = false }) {
            listOf(256, 512).forEach { bits ->
                AppMenuItem("$bits-bit password", { open = false; onGenerate(bits) })
            }
        }
    }
}
