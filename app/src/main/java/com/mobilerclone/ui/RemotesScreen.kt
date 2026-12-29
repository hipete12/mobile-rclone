package com.mobilerclone.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Login
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.outlined.Inventory2
import androidx.compose.material.icons.outlined.IosShare
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.NetworkCheck
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.ui.components.AppCard
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.AppMenu
import com.mobilerclone.ui.components.AppMenuItem
import com.mobilerclone.ui.components.AppTopBar
import com.mobilerclone.ui.components.Banner
import com.mobilerclone.ui.components.BarAction
import com.mobilerclone.ui.components.EqualGrid
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.IconTile
import com.mobilerclone.ui.components.PrimaryButton
import com.mobilerclone.ui.components.SectionHeader
import com.mobilerclone.ui.components.TonalButton
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.remotes.BackupDialog
import com.mobilerclone.ui.remotes.CryptDialog
import com.mobilerclone.ui.remotes.ExportConfDialog
import com.mobilerclone.ui.remotes.ImportConfDialog
import com.mobilerclone.ui.remotes.RemoteFormDialog
import com.mobilerclone.ui.remotes.RemoveRemoteDialog
import com.mobilerclone.ui.remotes.SecurityDialog
import com.mobilerclone.ui.remotes.missingBaseRemote
import com.mobilerclone.ui.remotes.remoteSummary
import com.mobilerclone.ui.remotes.remoteTypeIcon
import com.mobilerclone.ui.remotes.typeGlyph
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors
import kotlinx.coroutines.launch

private data class Service(val icon: ImageVector, val title: String, val text: String, val onClick: () -> Unit)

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
    var showExportDialog by remember { mutableStateOf(false) }
    var showBackupDialog by remember { mutableStateOf(false) }
    var deleteConfirmRemote by remember { mutableStateOf<RemoteInfo?>(null) }

    val configuredRemoteNames = remember(state.remotes) { state.remotes.map { it.name.lowercase() }.toSet() }
    val cryptCount = remember(state.remotes) { state.remotes.count { it.isCrypt } }

    LaunchedEffect(importedConfText) {
        if (!importedConfText.isNullOrBlank()) {
            showImportConfDialog = true
        }
    }

    val addRemote = { editRemoteTarget = null to emptyMap() }
    val addType = { type: String -> editRemoteTarget = null to mapOf("type" to type) }
    val addCrypt = { showCryptDialog = state.remotes.firstOrNull { !it.isCrypt }?.name ?: "local" }
    val editRemote = { remote: RemoteInfo ->
        scope.launch {
            val cfg = runCatching { controller.backend.getRemoteConfig(remote.name, true) }.getOrDefault(emptyMap())
            editRemoteTarget = remote.name to cfg
        }
        Unit
    }
    val services = listOf(
        Service(typeGlyph("s3"), "S3, R2, MinIO", "S3-compatible buckets") { addType("s3") },
        Service(typeGlyph("webdav"), "WebDAV, Nextcloud", "Self-hosted server") { addType("webdav") },
        Service(typeGlyph("drive"), "Google Drive", "Sign in with Google") { addType("drive") },
        Service(typeGlyph("sftp"), "SFTP", "Any server with SSH") { addType("sftp") },
        Service(AppIcons.Crypt, "Encrypted remote", "Encrypts your files", addCrypt),
        Service(Icons.AutoMirrored.Outlined.Login, "Import rclone.conf", "Bring existing remotes") { showImportConfDialog = true }
    )
    val wide = LocalConfiguration.current.screenWidthDp >= Dimens.wideLayout.value

    Scaffold(
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        topBar = {
            AppTopBar(
                title = "Remotes",
                subtitle = "${state.remotes.size} configured" + if (cryptCount > 0) ", $cryptCount encrypted" else "",
                actions = listOf(
                    BarAction(Icons.AutoMirrored.Outlined.Login, "Import rclone.conf", { showImportConfDialog = true }, alwaysInMenu = true),
                    BarAction(Icons.Outlined.IosShare, "Export rclone.conf", { showExportDialog = true }, alwaysInMenu = true),
                    BarAction(Icons.Outlined.Inventory2, "Encrypted backup", { showBackupDialog = true }, alwaysInMenu = true),
                    BarAction(AppIcons.Vault, "Security details", { showSecurityDialog = true }, alwaysInMenu = true)
                )
            )
        }
    ) { padding ->
        BoxWithConstraints(Modifier.fillMaxSize().padding(padding)) {
            val columns = ((maxWidth - Dimens.gutter * 2 + 8.dp) / (288.dp + 8.dp)).toInt().coerceAtLeast(1)
            val rows = remember(state.remotes, columns) { state.remotes.chunked(columns) }
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(horizontal = Dimens.gutter, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                item("vault") {
                    Banner(
                        title = "Encrypted vault is on",
                        message = "Remote settings and passwords are only stored encrypted.",
                        tone = Tone.SECURE,
                        actionLabel = "Details",
                        onAction = { showSecurityDialog = true },
                        onClick = { showSecurityDialog = true }
                    )
                }
                if (!wide) {
                    item("actions") { AddButtons(addRemote, addCrypt) }
                }
                item("remotes_header") {
                    SectionHeader(
                        title = "Your remotes",
                        contentPadding = PaddingValues(top = 8.dp),
                        trailing = if (!wide) null else {
                            {
                                TonalButton("Encrypted remote", addCrypt, icon = AppIcons.Crypt)
                                PrimaryButton("Add remote", addRemote, icon = Icons.Outlined.Add)
                            }
                        }
                    )
                }
                items(rows, key = { "remote:" + it.first().name }, contentType = { "remotes" }) { row ->
                    // The cards of a row share the height of the tallest one.
                    Row(Modifier.height(IntrinsicSize.Max), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        row.forEach { remote ->
                            RemoteCard(
                                modifier = Modifier.weight(1f).fillMaxHeight(),
                                remote = remote,
                                missingBase = remember(remote, configuredRemoteNames) { missingBaseRemote(remote, configuredRemoteNames) },
                                onBrowse = { controller.openRemote(remote.name, "") },
                                onTest = { controller.testRemote(remote.name) },
                                onEdit = { editRemote(remote) },
                                onEncrypt = { showCryptDialog = remote.name },
                                onRemove = { deleteConfirmRemote = remote }
                            )
                        }
                        repeat(columns - row.size) { Spacer(Modifier.weight(1f)) }
                    }
                }
                item("services_header") {
                    SectionHeader("Connect a service", contentPadding = PaddingValues(top = 16.dp))
                }
                item("services") { ServiceGrid(services) }
            }
        }
    }

    if (showSecurityDialog) SecurityDialog(state.security) { showSecurityDialog = false }

    editRemoteTarget?.let { (existingName, existingConfig) ->
        RemoteFormDialog(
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
        CryptDialog(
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
        ImportConfDialog(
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

    if (showExportDialog) ExportConfDialog(controller, { showExportDialog = false }, onShareExportedText)

    if (showBackupDialog) BackupDialog(controller, { showBackupDialog = false }, onShareExportedText)

    deleteConfirmRemote?.let { target ->
        RemoveRemoteDialog(
            remote = target,
            onDismiss = { deleteConfirmRemote = null },
            onRemove = {
                deleteConfirmRemote = null
                controller.deleteRemote(target.name)
            }
        )
    }
}

/** The primary button beside or, where the texts would not fit, above the one for an encrypted remote. */
@Composable
private fun AddButtons(onAdd: () -> Unit, onAddEncrypted: () -> Unit) {
    val roomy = LocalConfiguration.current.screenWidthDp / LocalDensity.current.fontScale >= 350f
    if (roomy) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            PrimaryButton("Add remote", onAdd, Modifier.weight(1f), icon = Icons.Outlined.Add)
            TonalButton("Encrypted remote", onAddEncrypted)
        }
    } else {
        Column {
            PrimaryButton("Add remote", onAdd, Modifier.fillMaxWidth(), icon = Icons.Outlined.Add)
            TonalButton("Encrypted remote", onAddEncrypted, Modifier.fillMaxWidth(), icon = AppIcons.Crypt)
        }
    }
}

@Composable
private fun RemoteCard(
    remote: RemoteInfo,
    missingBase: String?,
    onBrowse: () -> Unit,
    onTest: () -> Unit,
    onEdit: () -> Unit,
    onEncrypt: () -> Unit,
    onRemove: () -> Unit,
    modifier: Modifier = Modifier
) {
    AppCard(
        onClick = onBrowse,
        contentPadding = PaddingValues(start = 12.dp),
        modifier = modifier.semantics { onClick(label = "Browse files", action = null) }
    ) {
        Row(Modifier.heightIn(min = 64.dp), verticalAlignment = Alignment.CenterVertically) {
            IconTile(remoteTypeIcon(remote))
            Column(Modifier.weight(1f).padding(start = 12.dp, top = 10.dp, bottom = 10.dp)) {
                Text(
                    remote.name,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                Text(
                    remoteSummary(remote),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
            }
            RemoteMenu(remote, onBrowse, onTest, onEdit, onEncrypt, onRemove)
        }
        if (missingBase != null) {
            Row(
                Modifier.padding(end = 4.dp, bottom = 8.dp),
                verticalAlignment = Alignment.CenterVertically
            ) {
                Box(Modifier.width(Dimens.iconContainer), contentAlignment = Alignment.Center) {
                    Icon(Icons.Outlined.WarningAmber, null, Modifier.size(Dimens.iconSmall), tint = appColors.warn)
                }
                Text(
                    "The remote \"$missingBase\" that holds its files is missing.",
                    style = MaterialTheme.typography.bodySmall,
                    color = appColors.warn,
                    modifier = Modifier.weight(1f).padding(start = 12.dp, end = 4.dp)
                )
                GhostButton("Edit", onEdit)
            }
        }
    }
}

@Composable
private fun RemoteMenu(
    remote: RemoteInfo,
    onBrowse: () -> Unit,
    onTest: () -> Unit,
    onEdit: () -> Unit,
    onEncrypt: () -> Unit,
    onRemove: () -> Unit
) {
    var open by remember(remote.name) { mutableStateOf(false) }
    fun choose(action: () -> Unit): () -> Unit = { open = false; action() }
    Box {
        AppIconButton(Icons.Outlined.MoreVert, "Remote actions", { open = true })
        AppMenu(expanded = open, onDismissRequest = { open = false }) {
            AppMenuItem("Browse files", choose(onBrowse), icon = Icons.Outlined.FolderOpen)
            AppMenuItem("Test connection", choose(onTest), icon = Icons.Outlined.NetworkCheck)
            AppMenuItem("Edit", choose(onEdit), icon = Icons.Outlined.Edit)
            if (!remote.isCrypt) {
                AppMenuItem("Add encrypted remote here", choose(onEncrypt), icon = AppIcons.Crypt)
            }
            if (!remote.isDefaultLocal) {
                HorizontalDivider(Modifier.padding(vertical = 4.dp))
                AppMenuItem("Remove", choose(onRemove), icon = Icons.Outlined.Delete, danger = true)
            }
        }
    }
}

/** Equal tiles in as many columns as give full rows and room for the texts. */
@Composable
private fun ServiceGrid(services: List<Service>) {
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val total = maxWidth
        val spacing = 8.dp
        fun cellWidth(columns: Int) = (total - spacing * (columns - 1)) / columns
        val wanted = 136.dp * LocalDensity.current.fontScale
        val columns = listOf(6, 3, 2).firstOrNull { cellWidth(it) >= wanted } ?: 1
        EqualGrid(services, minCellWidth = cellWidth(columns) - 1.dp, spacing = spacing) { service, modifier ->
            ServiceTile(service, inRow = columns == 1, modifier)
        }
    }
}

@Composable
private fun ServiceTile(service: Service, inRow: Boolean, modifier: Modifier) {
    val texts = @Composable {
        Text(service.title, style = MaterialTheme.typography.titleSmall, maxLines = 2, overflow = TextOverflow.Ellipsis)
        Text(
            service.text,
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 2,
            overflow = TextOverflow.Ellipsis
        )
    }
    AppCard(modifier = modifier, onClick = service.onClick, contentPadding = PaddingValues(12.dp)) {
        val icon = @Composable { Icon(service.icon, null, Modifier.size(Dimens.icon), tint = MaterialTheme.colorScheme.primary) }
        if (inRow) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                icon()
                Spacer(Modifier.width(16.dp))
                Column { texts() }
            }
        } else {
            Column(Modifier.fillMaxHeight()) {
                icon()
                Column(Modifier.padding(top = 8.dp)) { texts() }
            }
        }
    }
}
