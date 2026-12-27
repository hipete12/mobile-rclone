package com.mobilerclone.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Cloud
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.EnhancedEncryption
import androidx.compose.material.icons.filled.FileOpen
import androidx.compose.material.icons.filled.Key
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.PhoneAndroid
import androidx.compose.material.icons.filled.Security
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.VerifiedUser
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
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
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.BackendTemplate
import com.mobilerclone.rclone.CryptSetupRequest
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.RemoteInfo
import kotlinx.coroutines.launch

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
    var showCryptDialog by remember { mutableStateOf<String?>(null) } // prefilled base remote
    var showImportConfDialog by remember { mutableStateOf(false) }
    var showExportVaultDialog by remember { mutableStateOf(false) }
    var deleteConfirmRemote by remember { mutableStateOf<RemoteInfo?>(null) }

    LaunchedEffect(importedConfText) {
        if (!importedConfText.isNullOrBlank()) {
            showImportConfDialog = true
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text("Remotes & Vault") },
                actions = {
                    IconButton(onClick = { showSecurityDialog = true }) {
                        Icon(Icons.Default.Security, contentDescription = "Post-Quantum Security Info")
                    }
                    IconButton(onClick = { showImportConfDialog = true }) {
                        Icon(Icons.Default.FileOpen, contentDescription = "Import rclone.conf")
                    }
                    IconButton(onClick = { showExportVaultDialog = true }) {
                        Icon(Icons.Default.Share, contentDescription = "Export / PQ Vault")
                    }
                }
            )
        }
    ) { padding ->
        LazyColumn(
            modifier = Modifier
                .fillMaxSize()
                .padding(padding),
            contentPadding = PaddingValues(12.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            // Post-quantum vault summary card
            item {
                Card(
                    onClick = { showSecurityDialog = true },
                    colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.secondaryContainer),
                    modifier = Modifier.fillMaxWidth()
                ) {
                    Row(
                        modifier = Modifier.padding(14.dp),
                        verticalAlignment = Alignment.CenterVertically
                    ) {
                        Icon(
                            Icons.Default.VerifiedUser,
                            contentDescription = null,
                            tint = MaterialTheme.colorScheme.onSecondaryContainer
                        )
                        Spacer(Modifier.width(12.dp))
                        Column(modifier = Modifier.weight(1f)) {
                            Text(
                                "Post-Quantum Hybrid Config Vault Active",
                                fontWeight = FontWeight.SemiBold,
                                color = MaterialTheme.colorScheme.onSecondaryContainer
                            )
                            Text(
                                "ML-KEM-1024 + X25519 + XChaCha20-Poly1305 • Keystore AES-256-GCM • Zero plaintext on disk",
                                style = MaterialTheme.typography.bodySmall,
                                color = MaterialTheme.colorScheme.onSecondaryContainer
                            )
                        }
                    }
                }
            }

            // Quick action buttons
            item {
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp)
                ) {
                    Button(onClick = { editRemoteTarget = null to emptyMap() }) {
                        Icon(Icons.Default.Add, null)
                        Spacer(Modifier.width(6.dp))
                        Text("Add Remote")
                    }
                    OutlinedButton(onClick = {
                        val defaultBase = state.remotes.firstOrNull { !it.isCrypt }?.name ?: "local"
                        showCryptDialog = defaultBase
                    }) {
                        Icon(Icons.Default.EnhancedEncryption, null)
                        Spacer(Modifier.width(6.dp))
                        Text("Setup Crypt")
                    }
                    OutlinedButton(onClick = { showImportConfDialog = true }) {
                        Icon(Icons.Default.FileOpen, null)
                        Spacer(Modifier.width(6.dp))
                        Text("Import rclone.conf")
                    }
                }
            }

            items(state.remotes, key = { it.name }) { remote ->
                Card(modifier = Modifier.fillMaxWidth()) {
                    Column(modifier = Modifier.padding(14.dp)) {
                        Row(
                            modifier = Modifier.fillMaxWidth(),
                            verticalAlignment = Alignment.CenterVertically
                        ) {
                            Icon(
                                imageVector = when {
                                    remote.isDefaultLocal -> Icons.Default.PhoneAndroid
                                    remote.isCrypt -> Icons.Default.Lock
                                    else -> Icons.Default.Cloud
                                },
                                contentDescription = null,
                                tint = if (remote.isCrypt) MaterialTheme.colorScheme.secondary else MaterialTheme.colorScheme.primary
                            )
                            Spacer(Modifier.width(10.dp))
                            Column(modifier = Modifier.weight(1f)) {
                                Text(remote.name, style = MaterialTheme.typography.titleMedium, fontWeight = FontWeight.SemiBold)
                                Text(
                                    text = buildString {
                                        append(remote.type.uppercase())
                                        if (remote.targetRemote.isNotBlank()) append(" → ${remote.targetRemote}")
                                        if (remote.endpoint.isNotBlank()) append(" • ${remote.endpoint}")
                                    },
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }
                        }
                        Spacer(Modifier.height(10.dp))
                        FlowRow(
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                            verticalArrangement = Arrangement.spacedBy(6.dp)
                        ) {
                            AssistChip(
                                onClick = { controller.openRemote(remote.name, "") },
                                label = { Text("Browse") }
                            )
                            AssistChip(
                                onClick = { controller.testRemote(remote.name) },
                                label = { Text("Test") }
                            )
                            AssistChip(
                                onClick = {
                                    scope.launch {
                                        val cfg = runCatching { controller.backend.getRemoteConfig(remote.name, true) }
                                            .getOrDefault(emptyMap())
                                        editRemoteTarget = remote.name to cfg
                                    }
                                },
                                leadingIcon = { Icon(Icons.Default.Edit, null) },
                                label = { Text("Edit") }
                            )
                            if (!remote.isCrypt) {
                                AssistChip(
                                    onClick = { showCryptDialog = remote.name },
                                    leadingIcon = { Icon(Icons.Default.Lock, null) },
                                    label = { Text("Encrypt (Crypt)") }
                                )
                            }
                            if (!remote.isDefaultLocal) {
                                AssistChip(
                                    onClick = { deleteConfirmRemote = remote },
                                    leadingIcon = { Icon(Icons.Default.Delete, null) },
                                    label = { Text("Remove") }
                                )
                            }
                        }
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

@OptIn(ExperimentalLayoutApi::class)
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
    val template = templates.firstOrNull { it.type == selectedType }

    var fieldValues by remember(selectedType, existingConfig) {
        val init = linkedMapOf<String, String>()
        template?.fields?.forEach { spec ->
            init[spec.key] = existingConfig[spec.key] ?: spec.defaultValue
        }
        mutableStateOf(init)
    }

    val knownKeys = template?.fields?.map { it.key }?.toSet().orEmpty() + "type"
    val extraPairs = remember(selectedType, existingConfig) {
        mutableStateListOf<Pair<String, String>>().apply {
            existingConfig.filterKeys { it !in knownKeys }.forEach { (k, v) -> add(k to v) }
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
                verticalArrangement = Arrangement.spacedBy(8.dp)
            ) {
                OutlinedTextField(
                    value = name,
                    onValueChange = { name = it },
                    label = { Text("Remote Name") },
                    enabled = existingName == null,
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )

                Text("Backend Type", style = MaterialTheme.typography.labelMedium)
                FlowRow(
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp)
                ) {
                    templates.forEach { t ->
                        FilterChip(
                            selected = selectedType == t.type,
                            onClick = { selectedType = t.type },
                            label = { Text(t.type) }
                        )
                    }
                }
                OutlinedTextField(
                    value = selectedType,
                    onValueChange = { selectedType = it.trim() },
                    label = { Text("Custom rclone backend type") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth()
                )

                template?.fields?.forEach { spec ->
                    val current = fieldValues[spec.key].orEmpty()
                    OutlinedTextField(
                        value = current,
                        onValueChange = { v ->
                            fieldValues = LinkedHashMap(fieldValues).apply { put(spec.key, v) }
                        },
                        label = { Text(if (spec.required) "${spec.label} *" else spec.label) },
                        placeholder = { if (spec.placeholder.isNotBlank()) Text(spec.placeholder) },
                        singleLine = true,
                        visualTransformation = if (spec.secret && current != "***") {
                            PasswordVisualTransformation()
                        } else {
                            VisualTransformation.None
                        },
                        modifier = Modifier.fillMaxWidth()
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
                            val cid = fieldValues["client_id"].orEmpty().ifBlank { "mobile-rclone-client" }
                            if (endpoint.isNotBlank()) {
                                controller.startOAuthFlow(
                                    provider = selectedType,
                                    authEndpoint = endpoint,
                                    clientId = cid,
                                    scopeStr = scope,
                                    extraParams = mapOf("access_type" to "offline", "prompt" to "consent")
                                ) { code ->
                                    fieldValues = LinkedHashMap(fieldValues).apply {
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
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        "Custom Extra Options",
                        style = MaterialTheme.typography.labelMedium,
                        modifier = Modifier.weight(1f)
                    )
                    TextButton(onClick = { extraPairs.add("" to "") }) {
                        Text("+ Add option")
                    }
                }
                extraPairs.forEachIndexed { idx, (k, v) ->
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(6.dp)
                    ) {
                        OutlinedTextField(
                            value = k,
                            onValueChange = { extraPairs[idx] = it to v },
                            label = { Text("Key") },
                            singleLine = true,
                            modifier = Modifier.weight(1f)
                        )
                        OutlinedTextField(
                            value = v,
                            onValueChange = { extraPairs[idx] = k to it },
                            label = { Text("Value") },
                            singleLine = true,
                            modifier = Modifier.weight(1f)
                        )
                    }
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = name.isNotBlank() && selectedType.isNotBlank(),
                onClick = {
                    val merged = linkedMapOf<String, String>()
                    fieldValues.forEach { (k, v) -> if (v.isNotBlank()) merged[k] = v }
                    extraPairs.forEach { (k, v) ->
                        if (k.isNotBlank() && v.isNotBlank()) merged[k.trim()] = v.trim()
                    }
                    val obscureKeys = template?.fields?.filter { it.obscure }?.map { it.key }.orEmpty()
                    onSave(name.trim(), selectedType.trim(), merged, obscureKeys)
                }
            ) { Text("Save") }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text("Cancel") }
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
