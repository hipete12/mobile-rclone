package com.mobilerclone.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Cloud
import androidx.compose.material.icons.filled.CloudQueue
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Dns
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.EnhancedEncryption
import androidx.compose.material.icons.filled.FileOpen
import androidx.compose.material.icons.filled.FolderOpen
import androidx.compose.material.icons.filled.Http
import androidx.compose.material.icons.filled.Key
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.NetworkCheck
import androidx.compose.material.icons.filled.PhoneAndroid
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Security
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Storage
import androidx.compose.material.icons.filled.VerifiedUser
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ExposedDropdownMenuBox
import androidx.compose.material3.ExposedDropdownMenuDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.MenuAnchorType
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.BackendOptionSpec
import com.mobilerclone.rclone.BackendSchema
import com.mobilerclone.rclone.BackendTemplate
import com.mobilerclone.rclone.CryptSetupRequest
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.rclone.ValidationResult
import kotlinx.coroutines.launch

private data class QuickProviderTile(
    val title: String,
    val subtitle: String,
    val icon: ImageVector,
    val onClick: () -> Unit
)

@OptIn(ExperimentalMaterial3Api::class, ExperimentalLayoutApi::class)
@Composable
fun RemotesScreen(
    state: MainUiState,
    controller: MainController,
    importedConfText: String?,
    onClearImportedConfText: () -> Unit,
    onPickRcloneConfFile: () -> Unit,
    onShareExportedText: (title: String, content: String) -> Unit
) {
    val scope = rememberCoroutineScope()
    var showSecurityDialog by remember { mutableStateOf(false) }
    var editRemoteTarget by remember { mutableStateOf<Pair<String?, Map<String, String>>?>(null) }
    var showCryptDialog by remember { mutableStateOf<String?>(null) }
    var showImportConfDialog by remember { mutableStateOf(false) }
    var showExportVaultDialog by remember { mutableStateOf(false) }
    var deleteConfirmRemote by remember { mutableStateOf<RemoteInfo?>(null) }

    val configuredRemoteNames = remember(state.remotes) {
        state.remotes.map { it.name.lowercase() }.toSet()
    }
    val cryptCount = remember(state.remotes) {
        state.remotes.count { it.isCrypt }
    }

    LaunchedEffect(importedConfText) {
        if (!importedConfText.isNullOrBlank()) {
            showImportConfDialog = true
        }
    }

    Scaffold(
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        topBar = {
            Surface(
                color = MaterialTheme.colorScheme.surfaceContainerLow,
                tonalElevation = 1.dp
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .statusBarsPadding()
                        .height(48.dp)
                        .padding(start = 14.dp, end = 6.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Remotes",
                            style = MaterialTheme.typography.titleMedium,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        val subtitle = buildString {
                            append("${state.remotes.size} configured")
                            if (cryptCount > 0) append(" • $cryptCount crypt")
                            append(" • PQ Vault")
                        }
                        Text(
                            text = subtitle,
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                    IconButton(onClick = { showSecurityDialog = true }, modifier = Modifier.size(38.dp)) {
                        Icon(Icons.Default.Security, contentDescription = "Post-Quantum Security Info", modifier = Modifier.size(20.dp))
                    }
                    IconButton(onClick = { showImportConfDialog = true }, modifier = Modifier.size(38.dp)) {
                        Icon(Icons.Default.FileOpen, contentDescription = "Import rclone.conf", modifier = Modifier.size(20.dp))
                    }
                    IconButton(onClick = { showExportVaultDialog = true }, modifier = Modifier.size(38.dp)) {
                        Icon(Icons.Default.Share, contentDescription = "Export / PQ Vault", modifier = Modifier.size(20.dp))
                    }
                }
            }
        }
    ) { padding ->
        val quickTiles = remember(state.remotes) {
            val defaultBase = state.remotes.firstOrNull { !it.isCrypt }?.name ?: "local"
            listOf(
                QuickProviderTile("S3 / R2 / MinIO", "Object storage & custom endpoint", Icons.Default.Storage) {
                    editRemoteTarget = null to mapOf("type" to "s3")
                },
                QuickProviderTile("WebDAV / Nextcloud", "HTTPS self-hosted server", Icons.Default.Http) {
                    editRemoteTarget = null to mapOf("type" to "webdav")
                },
                QuickProviderTile("Google Drive", "OAuth cloud storage", Icons.Default.CloudQueue) {
                    editRemoteTarget = null to mapOf("type" to "drive")
                },
                QuickProviderTile("Crypt Wrapper", "Zero-knowledge layer on remote", Icons.Default.EnhancedEncryption) {
                    showCryptDialog = defaultBase
                },
                QuickProviderTile("SFTP / SSH", "Private key or password server", Icons.Default.Dns) {
                    editRemoteTarget = null to mapOf("type" to "sftp")
                },
                QuickProviderTile("Import rclone.conf", "Paste or pick config file", Icons.Default.FileOpen) {
                    showImportConfDialog = true
                }
            )
        }

        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
            contentPadding = PaddingValues(horizontal = 10.dp, vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            // Compact Post-Quantum Hybrid Vault status strip
            item(key = "pq_vault_strip", contentType = "vault_banner") {
                Surface(
                    onClick = { showSecurityDialog = true },
                    color = MaterialTheme.colorScheme.secondaryContainer,
                    shape = RoundedCornerShape(12.dp),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 12.dp, vertical = 9.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Surface(
                            shape = CircleShape,
                            color = MaterialTheme.colorScheme.onSecondaryContainer.copy(alpha = 0.12f),
                            modifier = Modifier.size(30.dp)
                        ) {
                            Box(contentAlignment = Alignment.Center) {
                                Icon(
                                    imageVector = Icons.Default.VerifiedUser,
                                    contentDescription = null,
                                    tint = MaterialTheme.colorScheme.onSecondaryContainer,
                                    modifier = Modifier.size(16.dp)
                                )
                            }
                        }
                        Spacer(Modifier.width(10.dp))
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                text = "Post-Quantum Hybrid Config Vault",
                                style = MaterialTheme.typography.titleSmall,
                                fontWeight = FontWeight.SemiBold,
                                color = MaterialTheme.colorScheme.onSecondaryContainer,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                            Text(
                                text = "ML-KEM-1024 + X25519 • Zero plaintext on disk",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSecondaryContainer.copy(alpha = 0.85f),
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis
                            )
                        }
                        Spacer(Modifier.width(6.dp))
                        Text(
                            text = "Details",
                            style = MaterialTheme.typography.labelSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = MaterialTheme.colorScheme.onSecondaryContainer,
                            maxLines = 1,
                            softWrap = false
                        )
                    }
                }
            }

            // Compact single-row quick action buttons
            item(key = "remote_actions_row", contentType = "actions_row") {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Button(
                        onClick = { editRemoteTarget = null to emptyMap() },
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
                        modifier = Modifier
                            .weight(1f)
                            .height(38.dp)
                    ) {
                        Icon(Icons.Default.Add, contentDescription = null, modifier = Modifier.size(17.dp))
                        Spacer(Modifier.width(5.dp))
                        Text("Add Remote", style = MaterialTheme.typography.labelLarge, maxLines = 1, softWrap = false)
                    }
                    OutlinedButton(
                        onClick = {
                            val defaultBase = state.remotes.firstOrNull { !it.isCrypt }?.name ?: "local"
                            showCryptDialog = defaultBase
                        },
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
                        modifier = Modifier.height(38.dp)
                    ) {
                        Icon(Icons.Default.EnhancedEncryption, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(5.dp))
                        Text("Crypt", style = MaterialTheme.typography.labelLarge, maxLines = 1, softWrap = false)
                    }
                    OutlinedButton(
                        onClick = { showImportConfDialog = true },
                        contentPadding = PaddingValues(horizontal = 12.dp, vertical = 0.dp),
                        modifier = Modifier.height(38.dp)
                    ) {
                        Icon(Icons.Default.FileOpen, contentDescription = null, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(5.dp))
                        Text("Import", style = MaterialTheme.typography.labelLarge, maxLines = 1, softWrap = false)
                    }
                }
            }

            item(key = "configured_header", contentType = "section_header") {
                Text(
                    text = "Configured Remotes (${state.remotes.size})",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 2.dp, start = 2.dp)
                )
            }

            items(state.remotes, key = { it.name }, contentType = { "remote_card" }) { remote ->
                val missingBaseRemote = remember(remote, configuredRemoteNames) {
                    if (remote.isCrypt && remote.targetRemote.contains(':')) {
                        val base = remote.targetRemote.substringBefore(':').trim()
                        if (base.isNotEmpty() && !base.startsWith("/") && base.lowercase() !in configuredRemoteNames) {
                            base
                        } else null
                    } else null
                }
                var showMenu by remember(remote.name) { mutableStateOf(false) }

                val (iconBg, iconFg) = when {
                    remote.isDefaultLocal -> MaterialTheme.colorScheme.tertiaryContainer to MaterialTheme.colorScheme.onTertiaryContainer
                    remote.isCrypt -> MaterialTheme.colorScheme.secondaryContainer to MaterialTheme.colorScheme.onSecondaryContainer
                    else -> MaterialTheme.colorScheme.primaryContainer to MaterialTheme.colorScheme.onPrimaryContainer
                }
                val kindTag = when {
                    remote.isDefaultLocal -> "LOCAL"
                    remote.isCrypt -> "CRYPT"
                    else -> remote.type.uppercase()
                }
                val subtitleText = buildString {
                    append(remote.type.uppercase())
                    if (remote.targetRemote.isNotBlank()) append(" → ${remote.targetRemote}")
                    if (remote.endpoint.isNotBlank()) append(" • ${remote.endpoint}")
                }

                Card(
                    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
                    shape = RoundedCornerShape(12.dp),
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .clickable { controller.openRemote(remote.name, "") }
                ) {
                    Column(
                        modifier = Modifier.padding(horizontal = 12.dp, vertical = 10.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Surface(
                                shape = CircleShape,
                                color = iconBg,
                                modifier = Modifier.size(34.dp)
                            ) {
                                Box(contentAlignment = Alignment.Center) {
                                    Icon(
                                        imageVector = when {
                                            remote.isDefaultLocal -> Icons.Default.PhoneAndroid
                                            remote.isCrypt -> Icons.Default.Lock
                                            else -> Icons.Default.Cloud
                                        },
                                        contentDescription = null,
                                        tint = iconFg,
                                        modifier = Modifier.size(18.dp)
                                    )
                                }
                            }
                            Spacer(Modifier.width(10.dp))
                            Column(modifier = Modifier.weight(1f)) {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text(
                                        text = remote.name,
                                        style = MaterialTheme.typography.titleSmall,
                                        fontWeight = FontWeight.SemiBold,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                        modifier = Modifier.weight(1f, fill = false)
                                    )
                                    Spacer(Modifier.width(6.dp))
                                    Surface(
                                        color = iconBg.copy(alpha = 0.7f),
                                        shape = RoundedCornerShape(5.dp)
                                    ) {
                                        Text(
                                            text = kindTag,
                                            style = MaterialTheme.typography.labelSmall,
                                            color = iconFg,
                                            maxLines = 1,
                                            softWrap = false,
                                            modifier = Modifier.padding(horizontal = 6.dp, vertical = 1.dp)
                                        )
                                    }
                                }
                                Text(
                                    text = subtitleText,
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                            Spacer(Modifier.width(6.dp))
                            FilledTonalButton(
                                onClick = { controller.openRemote(remote.name, "") },
                                contentPadding = PaddingValues(horizontal = 10.dp, vertical = 0.dp),
                                modifier = Modifier.height(32.dp)
                            ) {
                                Icon(Icons.Default.FolderOpen, contentDescription = null, modifier = Modifier.size(15.dp))
                                Spacer(Modifier.width(4.dp))
                                Text("Browse", style = MaterialTheme.typography.labelSmall, fontWeight = FontWeight.SemiBold, maxLines = 1, softWrap = false)
                            }
                            Box {
                                IconButton(
                                    onClick = { showMenu = true },
                                    modifier = Modifier.size(34.dp)
                                ) {
                                    Icon(Icons.Default.MoreVert, contentDescription = "Remote actions", modifier = Modifier.size(19.dp))
                                }
                                DropdownMenu(
                                    expanded = showMenu,
                                    onDismissRequest = { showMenu = false }
                                ) {
                                    DropdownMenuItem(
                                        leadingIcon = { Icon(Icons.Default.NetworkCheck, null, modifier = Modifier.size(18.dp)) },
                                        text = { Text("Test Connection") },
                                        onClick = {
                                            showMenu = false
                                            controller.testRemote(remote.name)
                                        }
                                    )
                                    DropdownMenuItem(
                                        leadingIcon = { Icon(Icons.Default.Edit, null, modifier = Modifier.size(18.dp)) },
                                        text = { Text("Edit Configuration") },
                                        onClick = {
                                            showMenu = false
                                            scope.launch {
                                                val cfg = runCatching { controller.backend.getRemoteConfig(remote.name, true) }
                                                    .getOrDefault(emptyMap())
                                                editRemoteTarget = remote.name to cfg
                                            }
                                        }
                                    )
                                    if (!remote.isCrypt) {
                                        DropdownMenuItem(
                                            leadingIcon = { Icon(Icons.Default.Lock, null, modifier = Modifier.size(18.dp)) },
                                            text = { Text("Encrypt with Crypt") },
                                            onClick = {
                                                showMenu = false
                                                showCryptDialog = remote.name
                                            }
                                        )
                                    }
                                    if (!remote.isDefaultLocal) {
                                        HorizontalDivider()
                                        DropdownMenuItem(
                                            leadingIcon = {
                                                Icon(
                                                    Icons.Default.Delete,
                                                    null,
                                                    tint = MaterialTheme.colorScheme.error,
                                                    modifier = Modifier.size(18.dp)
                                                )
                                            },
                                            text = { Text("Remove Remote", color = MaterialTheme.colorScheme.error) },
                                            onClick = {
                                                showMenu = false
                                                deleteConfirmRemote = remote
                                            }
                                        )
                                    }
                                }
                            }
                        }

                        if (missingBaseRemote != null) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Icon(
                                    Icons.Default.Warning,
                                    contentDescription = null,
                                    tint = MaterialTheme.colorScheme.error,
                                    modifier = Modifier.size(15.dp)
                                )
                                Spacer(Modifier.width(6.dp))
                                Text(
                                    text = "Target remote \"$missingBaseRemote\" missing — tap menu → Edit to fix",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.error,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis
                                )
                            }
                        }
                    }
                }
            }

            // Structured Quick Connect Provider grid to remove unused whitespace and speed up setup
            item(key = "quick_connect_header", contentType = "section_header") {
                Text(
                    text = "Quick Connect Provider",
                    style = MaterialTheme.typography.labelMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(top = 6.dp, start = 2.dp)
                )
            }

            val tilePairs = quickTiles.chunked(2)
            items(tilePairs, key = { pair -> pair.joinToString("_") { it.title } }, contentType = { "quick_pair" }) { pair ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    pair.forEach { tile ->
                        Card(
                            onClick = tile.onClick,
                            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainerLow),
                            shape = RoundedCornerShape(12.dp),
                            modifier = Modifier.weight(1f)
                        ) {
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 10.dp, vertical = 10.dp),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Surface(
                                    shape = CircleShape,
                                    color = MaterialTheme.colorScheme.primary.copy(alpha = 0.12f),
                                    modifier = Modifier.size(30.dp)
                                ) {
                                    Box(contentAlignment = Alignment.Center) {
                                        Icon(
                                            imageVector = tile.icon,
                                            contentDescription = null,
                                            tint = MaterialTheme.colorScheme.primary,
                                            modifier = Modifier.size(16.dp)
                                        )
                                    }
                                }
                                Spacer(Modifier.width(8.dp))
                                Column(modifier = Modifier.weight(1f)) {
                                    Text(
                                        text = tile.title,
                                        style = MaterialTheme.typography.titleSmall,
                                        fontWeight = FontWeight.Medium,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                    Text(
                                        text = tile.subtitle,
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                }
                            }
                        }
                    }
                    if (pair.size == 1) {
                        Spacer(Modifier.weight(1f))
                    }
                }
            }
        }
    }

    if (showSecurityDialog) {
        val sec = state.security
        AlertDialog(
            onDismissRequest = { showSecurityDialog = false },
            title = { Text("Post-Quantum Security Stack") },
            text = {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text("• Config Vault KEM: ${sec.vaultKem}", style = MaterialTheme.typography.bodySmall)
                    Text("• Config Vault AEAD: ${sec.vaultAead}", style = MaterialTheme.typography.bodySmall)
                    Text("• Portable Export KDF: ${sec.exportKdf}", style = MaterialTheme.typography.bodySmall)
                    Text("• Cloud Transport TLS: ${sec.transportTls}", style = MaterialTheme.typography.bodySmall)
                    Text("• Remote Crypt: ${sec.remoteCryptCipher}", style = MaterialTheme.typography.bodySmall)
                    Text("• Plaintext rclone.conf on disk: ${if (sec.plaintextOnDisk) "YES" else "NEVER"}", fontWeight = FontWeight.SemiBold)
                }
            },
            confirmButton = {
                TextButton(onClick = { showSecurityDialog = false }) { Text("Done") }
            }
        )
    }

    editRemoteTarget?.let { (existingName, existingConfig) ->
        AddOrEditRemoteDialog(
            existingName = existingName,
            existingConfig = existingConfig,
            templates = state.templates,
            controller = controller,
            onDismiss = { editRemoteTarget = null },
            onSave = { name, type, params, obscureKeys ->
                editRemoteTarget = null
                controller.saveRemote(name, type, params, obscureKeys)
            }
        )
    }

    showCryptDialog?.let { defaultBase ->
        SetupCryptDialog(
            availableRemotes = state.remotes,
            initialBaseRemote = defaultBase,
            controller = controller,
            onDismiss = { showCryptDialog = null },
            onCreate = { req ->
                showCryptDialog = null
                controller.setupCryptRemote(req)
            }
        )
    }

    if (showImportConfDialog) {
        ImportRcloneConfDialog(
            initialText = importedConfText.orEmpty(),
            onPickFile = onPickRcloneConfFile,
            onDismiss = {
                showImportConfDialog = false
                onClearImportedConfText()
            },
            onImport = { text, merge ->
                showImportConfDialog = false
                onClearImportedConfText()
                controller.importRcloneConf(text, merge)
            }
        )
    }

    if (showExportVaultDialog) {
        ExportAndPqVaultDialog(
            controller = controller,
            onDismiss = { showExportVaultDialog = false },
            onShareText = onShareExportedText
        )
    }

    deleteConfirmRemote?.let { target ->
        AlertDialog(
            onDismissRequest = { deleteConfirmRemote = null },
            title = { Text("Remove ${target.name}?") },
            text = { Text("This removes the remote configuration from mobile-rclone. Files on the remote server are NOT deleted.") },
            confirmButton = {
                TextButton(onClick = {
                    deleteConfirmRemote = null
                    controller.deleteRemote(target.name)
                }) { Text("Remove", color = MaterialTheme.colorScheme.error) }
            },
            dismissButton = {
                TextButton(onClick = { deleteConfirmRemote = null }) { Text("Cancel") }
            }
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun AddOrEditRemoteDialog(
    existingName: String?,
    existingConfig: Map<String, String>,
    templates: List<BackendTemplate>,
    controller: MainController,
    onDismiss: () -> Unit,
    onSave: (name: String, type: String, params: Map<String, String>, obscureKeys: List<String>) -> Unit
) {
    var name by remember { mutableStateOf(existingName.orEmpty()) }
    var selectedType by remember { mutableStateOf(existingConfig["type"] ?: templates.firstOrNull()?.type ?: "s3") }
    var backendMenuExpanded by remember { mutableStateOf(false) }

    val template = templates.firstOrNull { it.type == selectedType }

    // All configured key -> value entries for this remote (both primary and added options).
    var valuesMap by remember(selectedType, existingConfig) {
        val init = linkedMapOf<String, String>()
        template?.fields?.forEach { spec ->
            val v = existingConfig[spec.key] ?: spec.defaultValue
            if (v.isNotEmpty()) init[spec.key] = v
        }
        existingConfig.forEach { (k, v) ->
            if (k != "type" && v.isNotEmpty()) init[k] = v
        }
        mutableStateOf(init)
    }

    // Track additional option keys explicitly added by the user (or present in existingConfig outside primary fields).
    val primaryTemplateKeys = remember(selectedType, template) {
        template?.fields?.map { it.key }?.toSet().orEmpty()
    }
    val addedExtraKeys = remember(selectedType, existingConfig) {
        mutableStateListOf<String>().apply {
            existingConfig.keys
                .filter { it != "type" && it !in primaryTemplateKeys }
                .sorted()
                .forEach { add(it) }
        }
    }

    // Live rclone fs.Registry schema for (selectedType, activeProvider).
    var schema by remember { mutableStateOf<BackendSchema?>(null) }
    var isLoadingSchema by remember { mutableStateOf(false) }
    var validation by remember { mutableStateOf<ValidationResult?>(null) }
    var showAddOptionPicker by remember { mutableStateOf(false) }

    val activeProvider = remember(schema?.providerKey, valuesMap, selectedType) {
        val pKey = schema?.providerKey?.takeIf { it.isNotBlank() }
            ?: when (selectedType) {
                "s3" -> "provider"
                "webdav" -> "vendor"
                else -> ""
            }
        if (pKey.isNotEmpty()) valuesMap[pKey].orEmpty() else ""
    }

    LaunchedEffect(selectedType, activeProvider) {
        if (selectedType.isBlank()) {
            schema = null
            return@LaunchedEffect
        }
        isLoadingSchema = true
        schema = runCatching { controller.backend.backendOptions(selectedType, activeProvider) }.getOrNull()
        isLoadingSchema = false
    }

    LaunchedEffect(selectedType, valuesMap) {
        if (selectedType.isBlank()) {
            validation = null
            return@LaunchedEffect
        }
        validation = runCatching { controller.backend.validateRemote(selectedType, valuesMap) }.getOrNull()
    }

    val specByName = remember(schema) {
        schema?.allOptions?.associateBy { it.name }.orEmpty()
    }

    // Primary keys: either template fields or the backend's top basic options if it's a custom/untemplated backend.
    val primaryKeys = remember(selectedType, template, schema) {
        if (template != null && template.fields.isNotEmpty()) {
            template.fields.map { it.key }
        } else {
            schema?.basicOptions?.take(8)?.map { it.name }.orEmpty()
        }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(if (existingName == null) "Add Remote" else "Edit $existingName") },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Remote Name") },
                    enabled = existingName == null,
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )

                // Backend Type Dropdown
                ExposedDropdownMenuBox(
                    expanded = backendMenuExpanded,
                    onExpandedChange = { backendMenuExpanded = it }
                ) {
                    val displayLabel = template?.let { "${it.type} — ${it.displayName}" } ?: selectedType
                    OutlinedTextField(
                        value = displayLabel,
                        onValueChange = {},
                        readOnly = true,
                        label = { Text("Remote Type / Provider") },
                        trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = backendMenuExpanded) },
                        modifier = Modifier
                            .menuAnchor(MenuAnchorType.PrimaryNotEditable)
                            .fillMaxWidth()
                    )
                    ExposedDropdownMenu(
                        expanded = backendMenuExpanded,
                        onDismissRequest = { backendMenuExpanded = false }
                    ) {
                        templates.forEach { t ->
                            DropdownMenuItem(
                                text = {
                                    Column {
                                        Text("${t.type} — ${t.displayName}", fontWeight = FontWeight.Medium)
                                        Text(t.category, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                                    }
                                },
                                onClick = {
                                    selectedType = t.type
                                    backendMenuExpanded = false
                                }
                            )
                        }
                    }
                }

                if (isLoadingSchema) {
                    LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                }

                schema?.description?.takeIf { it.isNotBlank() }?.let { desc ->
                    Text(
                        text = desc,
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }

                // Primary fields with live rclone schema dropdowns, toggles, and help captions
                primaryKeys.forEach { key ->
                    val templateSpec = template?.fields?.firstOrNull { it.key == key }
                    val regSpec = specByName[key]
                    val effectiveSpec = regSpec ?: BackendOptionSpec(
                        name = key,
                        help = templateSpec?.placeholder.orEmpty(),
                        type = "string",
                        default = templateSpec?.defaultValue.orEmpty(),
                        required = templateSpec?.required ?: false,
                        isPassword = templateSpec?.obscure ?: false,
                        sensitive = templateSpec?.secret ?: false
                    )
                    val fieldError = validation?.fieldErrors?.get(key)

                    OptionInputRow(
                        spec = effectiveSpec,
                        displayLabel = templateSpec?.label ?: key,
                        value = valuesMap[key].orEmpty(),
                        errorText = fieldError,
                        removable = false,
                        onValueChange = { newVal ->
                            valuesMap = LinkedHashMap(valuesMap).apply {
                                if (newVal.isEmpty()) remove(key) else put(key, newVal)
                            }
                        },
                        onRemove = {}
                    )
                }

                // In-app OAuth2 Chrome Custom Tabs button for OAuth cloud providers
                if (template?.supportsOAuth == true) {
                    OutlinedButton(
                        onClick = {
                            val (endpoint, scope) = when (selectedType) {
                                "drive" -> "https://accounts.google.com/o/oauth2/auth" to "https://www.googleapis.com/auth/drive"
                                "onedrive" -> "https://login.microsoftonline.com/common/oauth2/v2.0/authorize" to "Files.ReadWrite.All offline_access"
                                "dropbox" -> "https://www.dropbox.com/oauth2/authorize" to ""
                                else -> "" to ""
                            }
                            val cid = valuesMap["client_id"].orEmpty().ifBlank { "mobile-rclone-client" }
                            if (endpoint.isNotBlank()) {
                                controller.startOAuthFlow(
                                    provider = selectedType,
                                    authEndpoint = endpoint,
                                    clientId = cid,
                                    scopeStr = scope,
                                    extraParams = mapOf("access_type" to "offline", "prompt" to "consent")
                                ) { code ->
                                    valuesMap = LinkedHashMap(valuesMap).apply {
                                        put("token", "{\"auth_code\":\"$code\"}")
                                    }
                                }
                            }
                        },
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Icon(Icons.Default.Key, null)
                        Spacer(Modifier.width(6.dp))
                        Text("Sign in via Chrome Custom Tabs (OAuth2)")
                    }
                }

                HorizontalDivider()

                // Provider-aware Additional Options section (dropdown picker replacing blind text entry)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = "Additional Options",
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold
                        )
                        val availCount = (schema?.allOptions?.count { it.name !in primaryKeys && it.name !in addedExtraKeys } ?: 0)
                        Text(
                            text = if (activeProvider.isNotBlank()) {
                                "$availCount accepted options for $selectedType ($activeProvider)"
                            } else {
                                "$availCount accepted options for $selectedType"
                            },
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant
                        )
                    }
                    OutlinedButton(onClick = { showAddOptionPicker = true }) {
                        Icon(Icons.Default.Add, null, modifier = Modifier.size(18.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("Add Option")
                    }
                }

                addedExtraKeys.forEach { key ->
                    val regSpec = specByName[key]
                    val isUnknown = validation?.unknownKeys?.contains(key) == true
                    val fieldError = validation?.fieldErrors?.get(key)
                    val spec = regSpec ?: BackendOptionSpec(
                        name = key,
                        help = if (isUnknown) "Not in rclone's known schema for $selectedType" else "Custom option",
                        type = "string"
                    )
                    OptionInputRow(
                        spec = spec,
                        displayLabel = key,
                        value = valuesMap[key].orEmpty(),
                        errorText = fieldError,
                        warningText = if (isUnknown) "Unrecognized variable for $selectedType" else null,
                        removable = true,
                        onValueChange = { newVal ->
                            valuesMap = LinkedHashMap(valuesMap).apply {
                                if (newVal.isEmpty()) remove(key) else put(key, newVal)
                            }
                        },
                        onRemove = {
                            addedExtraKeys.remove(key)
                            valuesMap = LinkedHashMap(valuesMap).apply { remove(key) }
                        }
                    )
                }

                // Validation summary warnings (e.g., provider mismatch or unknown keys)
                val warnings = validation?.warnings.orEmpty()
                if (warnings.isNotEmpty()) {
                    Card(
                        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer.copy(alpha = 0.45f)),
                        modifier = Modifier.fillMaxWidth()
                    ) {
                        Column(modifier = Modifier.padding(10.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                            warnings.take(3).forEach { w ->
                                Text("• $w", style = MaterialTheme.typography.bodySmall)
                            }
                        }
                    }
                }
            }
        },
        confirmButton = {
            val hasBlockingErrors = validation?.valid == false
            TextButton(
                enabled = name.isNotBlank() && selectedType.isNotBlank() && !hasBlockingErrors,
                onClick = {
                    val merged = linkedMapOf<String, String>()
                    valuesMap.forEach { (k, v) ->
                        if (k.isNotBlank() && v.isNotBlank()) merged[k.trim()] = v.trim()
                    }
                    val obscureKeys = buildList {
                        template?.fields?.filter { it.obscure }?.forEach { add(it.key) }
                        schema?.allOptions?.filter { it.isPassword }?.forEach { add(it.name) }
                    }.distinct()
                    onSave(name.trim(), selectedType.trim(), merged, obscureKeys)
                }
            ) { Text("Save") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        }
    )

    if (showAddOptionPicker) {
        val availableOptions = remember(schema, primaryKeys, addedExtraKeys.toList()) {
            val used = primaryKeys.toSet() + addedExtraKeys.toSet()
            schema?.allOptions?.filter { it.name !in used }.orEmpty()
        }
        OptionPickerDialog(
            backendType = selectedType,
            providerName = activeProvider,
            options = availableOptions,
            onDismiss = { showAddOptionPicker = false },
            onSelectOption = { opt ->
                showAddOptionPicker = false
                if (opt.name !in addedExtraKeys && opt.name !in primaryKeys) {
                    addedExtraKeys.add(opt.name)
                    if (opt.default.isNotBlank() && !valuesMap.containsKey(opt.name)) {
                        valuesMap = LinkedHashMap(valuesMap).apply { put(opt.name, opt.default) }
                    }
                }
            },
            onAddCustomKey = { customKey ->
                val clean = customKey.trim()
                showAddOptionPicker = false
                if (clean.isNotEmpty() && clean !in addedExtraKeys && clean !in primaryKeys) {
                    addedExtraKeys.add(clean)
                }
            }
        )
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun OptionInputRow(
    spec: BackendOptionSpec,
    displayLabel: String,
    value: String,
    errorText: String? = null,
    warningText: String? = null,
    removable: Boolean,
    onValueChange: (String) -> Unit,
    onRemove: () -> Unit
) {
    Column(modifier = Modifier.fillMaxWidth()) {
        val labelText = buildString {
            append(displayLabel)
            if (spec.required) append(" *")
            if (spec.type.isNotBlank() && spec.type != "string") append(" (${spec.type})")
        }

        if (spec.type == "bool") {
            val checked = when (value.lowercase()) {
                "true", "1", "yes" -> true
                "false", "0", "no" -> false
                else -> spec.default.equals("true", ignoreCase = true)
            }
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(labelText, style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.Medium)
                    if (spec.help.isNotBlank()) {
                        Text(
                            spec.help,
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
                Switch(
                    checked = checked,
                    onCheckedChange = { onValueChange(it.toString()) }
                )
                if (removable) {
                    IconButton(onClick = onRemove) {
                        Icon(Icons.Default.Close, contentDescription = "Remove option")
                    }
                }
            }
        } else if (spec.examples.isNotEmpty()) {
            var expanded by remember { mutableStateOf(false) }
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                ExposedDropdownMenuBox(
                    expanded = expanded,
                    onExpandedChange = { expanded = it },
                    modifier = Modifier.weight(1f)
                ) {
                    OutlinedTextField(
                        value = value,
                        onValueChange = { if (!spec.exclusive) onValueChange(it) },
                        readOnly = spec.exclusive,
                        label = { Text(labelText) },
                        placeholder = { if (spec.default.isNotBlank()) Text("Default: ${spec.default}") },
                        isError = errorText != null,
                        singleLine = true,
                        trailingIcon = { ExposedDropdownMenuDefaults.TrailingIcon(expanded = expanded) },
                        modifier = Modifier
                            .menuAnchor(
                                if (spec.exclusive) MenuAnchorType.PrimaryNotEditable else MenuAnchorType.PrimaryEditable
                            )
                            .fillMaxWidth()
                    )
                    ExposedDropdownMenu(
                        expanded = expanded,
                        onDismissRequest = { expanded = false }
                    ) {
                        spec.examples.forEach { ex ->
                            DropdownMenuItem(
                                text = {
                                    Column {
                                        Text(ex.value.ifBlank { "(empty / default)" }, fontWeight = FontWeight.Medium)
                                        if (ex.help.isNotBlank()) {
                                            Text(
                                                ex.help,
                                                style = MaterialTheme.typography.bodySmall,
                                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                                maxLines = 2,
                                                overflow = TextOverflow.Ellipsis
                                            )
                                        }
                                    }
                                },
                                onClick = {
                                    onValueChange(ex.value)
                                    expanded = false
                                }
                            )
                        }
                    }
                }
                if (removable) {
                    IconButton(onClick = onRemove) {
                        Icon(Icons.Default.Close, contentDescription = "Remove option")
                    }
                }
            }
            if (spec.help.isNotBlank() && errorText == null) {
                Text(
                    spec.help,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 2.dp)
                )
            }
        } else {
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically
            ) {
                OutlinedTextField(
                    value = value,
                    onValueChange = onValueChange,
                    label = { Text(labelText) },
                    placeholder = { if (spec.default.isNotBlank()) Text("Default: ${spec.default}") },
                    isError = errorText != null,
                    singleLine = true,
                    visualTransformation = if ((spec.sensitive || spec.isPassword) && value != "***") {
                        PasswordVisualTransformation()
                    } else {
                        VisualTransformation.None
                    },
                    modifier = Modifier.weight(1f)
                )
                if (removable) {
                    IconButton(onClick = onRemove) {
                        Icon(Icons.Default.Close, contentDescription = "Remove option")
                    }
                }
            }
            if (spec.help.isNotBlank() && errorText == null) {
                Text(
                    spec.help,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.padding(top = 2.dp)
                )
            }
        }

        if (errorText != null) {
            Text(
                text = errorText,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.error,
                modifier = Modifier.padding(top = 2.dp)
            )
        } else if (warningText != null) {
            Text(
                text = warningText,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.tertiary,
                modifier = Modifier.padding(top = 2.dp)
            )
        }
    }
}

@Composable
private fun OptionPickerDialog(
    backendType: String,
    providerName: String,
    options: List<BackendOptionSpec>,
    onDismiss: () -> Unit,
    onSelectOption: (BackendOptionSpec) -> Unit,
    onAddCustomKey: (String) -> Unit
) {
    var query by remember { mutableStateOf("") }
    var filterMode by remember { mutableStateOf("all") } // "all", "basic", "advanced"
    var showCustomInput by remember { mutableStateOf(false) }
    var customKey by remember { mutableStateOf("") }

    val filtered = remember(options, query, filterMode) {
        val q = query.trim().lowercase()
        options.filter { opt ->
            val matchesTab = when (filterMode) {
                "basic" -> !opt.advanced
                "advanced" -> opt.advanced
                else -> true
            }
            val matchesQuery = q.isEmpty() ||
                opt.name.lowercase().contains(q) ||
                opt.help.lowercase().contains(q)
            matchesTab && matchesQuery
        }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = {
            Column {
                Text("Add Option for $backendType")
                if (providerName.isNotBlank()) {
                    Text(
                        "Provider: $providerName",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }
        },
        text = {
            Column(
                modifier = Modifier.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = { Text("Search accepted variables…") },
                    leadingIcon = { Icon(Icons.Default.Search, null) },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    FilterChip(
                        selected = filterMode == "all",
                        onClick = { filterMode = "all" },
                        label = { Text("All (${options.size})") }
                    )
                    FilterChip(
                        selected = filterMode == "basic",
                        onClick = { filterMode = "basic" },
                        label = { Text("Common") }
                    )
                    FilterChip(
                        selected = filterMode == "advanced",
                        onClick = { filterMode = "advanced" },
                        label = { Text("Advanced") }
                    )
                }

                LazyColumn(
                    modifier = Modifier
                        .fillMaxWidth()
                        .heightIn(max = 320.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    if (filtered.isEmpty()) {
                        item {
                            Text(
                                "No matching rclone options found.",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                modifier = Modifier.padding(vertical = 12.dp)
                            )
                        }
                    } else {
                        items(filtered, key = { it.name }) { opt ->
                            Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable { onSelectOption(opt) }
                                    .padding(vertical = 8.dp, horizontal = 4.dp)
                            ) {
                                Row(verticalAlignment = Alignment.CenterVertically) {
                                    Text(
                                        text = opt.name,
                                        fontWeight = FontWeight.SemiBold,
                                        fontFamily = FontFamily.Monospace,
                                        modifier = Modifier.weight(1f)
                                    )
                                    Text(
                                        text = buildString {
                                            append(opt.type)
                                            if (opt.advanced) append(" • adv")
                                        },
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.primary
                                    )
                                }
                                if (opt.help.isNotBlank()) {
                                    Text(
                                        text = opt.help,
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                        maxLines = 2,
                                        overflow = TextOverflow.Ellipsis
                                    )
                                }
                                if (opt.default.isNotBlank()) {
                                    Text(
                                        text = "Default: ${opt.default}",
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.secondary
                                    )
                                }
                            }
                            HorizontalDivider(thickness = 0.5.dp)
                        }
                    }
                }

                if (!showCustomInput) {
                    TextButton(onClick = { showCustomInput = true }) {
                        Text("Need an unlisted custom variable?")
                    }
                } else {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        OutlinedTextField(
                            value = customKey,
                            onValueChange = { customKey = it },
                            label = { Text("Custom key") },
                            singleLine = true,
                            modifier = Modifier.weight(1f)
                        )
                        TextButton(
                            enabled = customKey.isNotBlank(),
                            onClick = { onAddCustomKey(customKey) }
                        ) { Text("Add") }
                    }
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Close") }
        }
    )
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun SetupCryptDialog(
    availableRemotes: List<RemoteInfo>,
    initialBaseRemote: String,
    controller: MainController,
    onDismiss: () -> Unit,
    onCreate: (CryptSetupRequest) -> Unit
) {
    val scope = rememberCoroutineScope()
    var cryptName by remember { mutableStateOf("${initialBaseRemote}-crypt") }
    var baseRemote by remember { mutableStateOf(initialBaseRemote) }
    var subPath by remember { mutableStateOf("vault") }
    var password by remember { mutableStateOf("") }
    var salt by remember { mutableStateOf("") }
    var fnEncryption by remember { mutableStateOf("standard") }
    var encryptDirs by remember { mutableStateOf(true) }
    var pqEntropyLabel by remember { mutableStateOf("Generate 256-bit or 512-bit CSPRNG secret for post-quantum margin") }

    LaunchedEffect(password) {
        if (password.isNotEmpty()) {
            runCatching { controller.backend.estimateEntropy(password) }
                .onSuccess { est ->
                    pqEntropyLabel = "Strength: ~${est.classicalBits.toInt()}-bit classical / ~${est.pqBits.toInt()}-bit post-quantum (Grover)"
                }
        }
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Setup Crypt Remote") },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                OutlinedTextField(
                    value = cryptName,
                    onValueChange = { cryptName = it },
                    label = { Text("New Crypt Remote Name") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Text("Underlying Remote", style = MaterialTheme.typography.labelMedium)
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    availableRemotes.filterNot { it.isCrypt }.forEach { r ->
                        FilterChip(
                            selected = baseRemote == r.name,
                            onClick = { baseRemote = r.name },
                            label = { Text(r.name) }
                        )
                    }
                }
                OutlinedTextField(
                    value = subPath,
                    onValueChange = { subPath = it },
                    label = { Text("Encrypted Subfolder (optional)") },
                    placeholder = { Text("bucket/vault or Encrypted") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                OutlinedTextField(
                    value = password,
                    onValueChange = { password = it },
                    label = { Text("Primary Password *") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    OutlinedButton(onClick = {
                        scope.launch {
                            runCatching { controller.backend.generateSecret(256) }
                                .onSuccess { password = it.secret }
                        }
                    }) { Text("Gen 256-bit") }
                    OutlinedButton(onClick = {
                        scope.launch {
                            runCatching { controller.backend.generateSecret(512) }
                                .onSuccess { password = it.secret }
                        }
                    }) { Text("Gen 512-bit PQ") }
                }
                Text(
                    pqEntropyLabel,
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.secondary
                )

                OutlinedTextField(
                    value = salt,
                    onValueChange = { salt = it },
                    label = { Text("Salt Password / password2 (recommended)") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                OutlinedButton(onClick = {
                    scope.launch {
                        runCatching { controller.backend.generateSecret(256) }
                            .onSuccess { salt = it.secret }
                    }
                }) { Text("Generate 256-bit Salt") }

                Text("Filename Encryption", style = MaterialTheme.typography.labelMedium)
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    listOf("standard", "obfuscate", "off").forEach { mode ->
                        FilterChip(
                            selected = fnEncryption == mode,
                            onClick = { fnEncryption = mode },
                            label = { Text(mode) }
                        )
                    }
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text("Encrypt directory names", modifier = Modifier.weight(1f))
                    Switch(checked = encryptDirs, onCheckedChange = { encryptDirs = it })
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = cryptName.isNotBlank() && baseRemote.isNotBlank() && password.isNotBlank(),
                onClick = {
                    val cleanSub = subPath.trim().trimStart('/')
                    val target = if (cleanSub.isEmpty()) "$baseRemote:" else "$baseRemote:$cleanSub"
                    onCreate(
                        CryptSetupRequest(
                            name = cryptName.trim(),
                            targetRemote = target,
                            password = password,
                            salt = salt,
                            filenameEncryption = fnEncryption,
                            directoryNameEncryption = encryptDirs
                        )
                    )
                }
            ) { Text("Create Crypt") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        }
    )
}

@Composable
private fun ImportRcloneConfDialog(
    initialText: String,
    onPickFile: () -> Unit,
    onDismiss: () -> Unit,
    onImport: (content: String, merge: Boolean) -> Unit
) {
    var confText by remember(initialText) { mutableStateOf(initialText) }
    var merge by remember { mutableStateOf(true) }
    val preview = remember(confText) { RcloneConfigHelper.previewRcloneConf(confText) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Import rclone.conf") },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                OutlinedButton(onClick = onPickFile, modifier = Modifier.fillMaxWidth()) {
                    Icon(Icons.Default.FileOpen, null)
                    Spacer(Modifier.width(6.dp))
                    Text("Choose rclone.conf File")
                }
                OutlinedTextField(
                    value = confText,
                    onValueChange = { confText = it },
                    label = { Text("Or paste rclone.conf contents") },
                    minLines = 6,
                    maxLines = 12,
                    textStyle = MaterialTheme.typography.bodySmall.copy(fontFamily = FontFamily.Monospace),
                    modifier = Modifier.fillMaxWidth()
                )
                if (preview.isNotEmpty()) {
                    Text(
                        "Detected ${preview.size} remote(s): " +
                            preview.joinToString(", ") { "${it.name} (${it.type})" },
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.secondary
                    )
                }
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text("Merge with existing remotes", modifier = Modifier.weight(1f))
                    Switch(checked = merge, onCheckedChange = { merge = it })
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = confText.isNotBlank(),
                onClick = { onImport(confText, merge) }
            ) { Text("Import") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
        }
    )
}

@Composable
private fun ExportAndPqVaultDialog(
    controller: MainController,
    onDismiss: () -> Unit,
    onShareText: (title: String, content: String) -> Unit
) {
    val scope = rememberCoroutineScope()
    var passphrase by remember { mutableStateOf("") }
    var importVaultB64 by remember { mutableStateOf("") }
    var message by remember { mutableStateOf<String?>(null) }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text("Export & Post-Quantum Vault") },
        text = {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .verticalScroll(rememberScrollState()),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                Text(
                    "Export a passphrase-protected Argon2id + XChaCha20-Poly1305 backup (.pqrclone) or standard rclone.conf.",
                    style = MaterialTheme.typography.bodySmall
                )
                OutlinedTextField(
                    value = passphrase,
                    onValueChange = { passphrase = it },
                    label = { Text("Vault Passphrase") },
                    visualTransformation = PasswordVisualTransformation(),
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )
                Button(
                    enabled = passphrase.length >= 8,
                    onClick = {
                        scope.launch {
                            runCatching { controller.backend.exportPqVault(passphrase) }
                                .onSuccess { b64 ->
                                    onShareText("mobile-rclone.pqrclone", b64)
                                    message = "Encrypted PQ vault ready to share."
                                }
                                .onFailure { message = it.message }
                        }
                    },
                    modifier = Modifier.fillMaxWidth()
                ) { Text("Export Encrypted PQ Vault") }

                OutlinedButton(
                    onClick = {
                        scope.launch {
                            runCatching { controller.backend.exportConf() }
                                .onSuccess { conf ->
                                    onShareText("rclone.conf", conf)
                                    message = "Standard rclone.conf ready to share."
                                }
                                .onFailure { message = it.message }
                        }
                    },
                    modifier = Modifier.fillMaxWidth()
                ) { Text("Export Plain rclone.conf") }

                HorizontalDivider()
                OutlinedTextField(
                    value = importVaultB64,
                    onValueChange = { importVaultB64 = it },
                    label = { Text("Restore PQ Vault (paste Base64)") },
                    minLines = 3,
                    maxLines = 5,
                    modifier = Modifier.fillMaxWidth()
                )
                OutlinedButton(
                    enabled = passphrase.isNotBlank() && importVaultB64.isNotBlank(),
                    onClick = {
                        controller.importPqVault(passphrase, importVaultB64, true)
                        onDismiss()
                    },
                    modifier = Modifier.fillMaxWidth()
                ) { Text("Decrypt & Restore PQ Vault") }

                message?.let { Text(it, style = MaterialTheme.typography.bodySmall) }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text("Close") }
        }
    )
}
