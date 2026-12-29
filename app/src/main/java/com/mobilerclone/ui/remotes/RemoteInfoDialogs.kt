package com.mobilerclone.ui.remotes

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.HorizontalDivider
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.rclone.SecuritySummary
import com.mobilerclone.ui.components.AppDialog
import com.mobilerclone.ui.components.DetailRow
import com.mobilerclone.ui.components.DialogText

@Composable
internal fun SecurityDialog(security: SecuritySummary, onDismiss: () -> Unit) {
    AppDialog(
        title = "How your data is protected",
        onDismissRequest = onDismiss,
        confirmLabel = null,
        dismissLabel = "Close"
    ) {
        DialogText(
            "All remotes, with their passwords and keys, are kept in an encrypted vault that also withstands attacks by quantum computers."
        )
        val rows = listOf(
            "Vault key exchange" to security.vaultKem,
            "Vault encryption" to security.vaultAead,
            "Backup passphrase" to security.exportKdf,
            "Connections" to security.transportTls,
            "Encrypted remotes" to security.remoteCryptCipher,
            "Plain text on disk" to if (security.plaintextOnDisk) "Yes" else "Never"
        )
        Column {
            rows.forEachIndexed { index, (label, value) ->
                if (index > 0) HorizontalDivider()
                DetailRow(label, value.ifBlank { "Unknown" }, Modifier.padding(vertical = 8.dp))
            }
        }
    }
}

@Composable
internal fun RemoveRemoteDialog(remote: RemoteInfo, onDismiss: () -> Unit, onRemove: () -> Unit) {
    AppDialog(
        title = "Remove this remote?",
        onDismissRequest = onDismiss,
        confirmLabel = "Remove",
        destructive = true,
        onConfirm = onRemove
    ) {
        RemoteHeading(remote)
        DialogText("Its settings are deleted from the encrypted vault on this device. The files on the server stay where they are.")
    }
}
