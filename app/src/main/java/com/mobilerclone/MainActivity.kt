package com.mobilerclone

import android.Manifest
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.OpenableColumns
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Cloud
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.SwapHoriz
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import com.mobilerclone.provider.RcloneStreamContentProvider
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.service.TransferAndStreamService
import com.mobilerclone.ui.AppTab
import com.mobilerclone.ui.ExplorerScreen
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.RemotesScreen
import com.mobilerclone.ui.TextEditorScreen
import com.mobilerclone.ui.TransfersScreen
import com.mobilerclone.ui.UiEvent
import com.mobilerclone.ui.theme.MobileRcloneTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File

class MainActivity : ComponentActivity() {
    private lateinit var controller: MainController

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val app = application as MobileRcloneApp
        controller = MainController(
            backend = app.backend,
            initializer = { app.ensureEngineInitialized() }
        )
        controller.start()

        setContent {
            MobileRcloneTheme {
                MobileRcloneRoot(
                    controller = controller,
                    hasAllFilesPermission = { hasAllFilesAccess() },
                    requestAllFilesPermission = { openAllFilesAccessSettings() },
                    onOpenExternalStream = { url, mimeType, fileName ->
                        TransferAndStreamService.notifyStreamActive(this, fileName)
                        launchViewIntent(Uri.parse(url), mimeType, "Stream $fileName with…")
                    },
                    onOpenProxyContent = { remote, entry ->
                        val uri = RcloneStreamContentProvider.buildUri(this, remote, entry.path, entry.name)
                        launchViewIntent(uri, entry.mimeType, "Open ${entry.name} with…", grantRead = true)
                    },
                    onDownloadAndOpen = { remote, entry ->
                        downloadAndOpenExternal(app, remote, entry)
                    },
                    onLaunchOAuth = { authUrl ->
                        runCatching {
                            CustomTabsIntent.Builder().build().launchUrl(this, Uri.parse(authUrl))
                        }.onFailure {
                            startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(authUrl)))
                        }
                    },
                    onTransfersStarted = {
                        runCatching { TransferAndStreamService.notifyTransfersActive(this) }
                    },
                    onShareText = { title, content ->
                        val shareIntent = Intent(Intent.ACTION_SEND).apply {
                            type = "text/plain"
                            putExtra(Intent.EXTRA_SUBJECT, title)
                            putExtra(Intent.EXTRA_TEXT, content)
                        }
                        startActivity(Intent.createChooser(shareIntent, "Export $title"))
                    }
                )
            }
        }
    }

    override fun onDestroy() {
        controller.dispose()
        super.onDestroy()
    }

    private fun hasAllFilesAccess(): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            true
        }
    }

    private fun openAllFilesAccessSettings() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val intent = Intent(
                Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                Uri.parse("package:$packageName")
            )
            runCatching { startActivity(intent) }.onFailure {
                startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
            }
        }
    }

    private fun launchViewIntent(uri: Uri, mimeType: String, chooserTitle: String, grantRead: Boolean = false) {
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, mimeType.ifBlank { "*/*" })
            if (grantRead) addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        runCatching {
            startActivity(Intent.createChooser(intent, chooserTitle))
        }.onFailure { err ->
            controller.clearMessages()
        }
    }

    private fun downloadAndOpenExternal(app: MobileRcloneApp, remote: String, entry: FileEntry) {
        val cacheDir = File(cacheDir, "open_cache").apply { mkdirs() }
        val safeName = entry.name.replace(Regex("[^A-Za-z0-9._-]"), "_")
        val destFile = File(cacheDir, "${System.currentTimeMillis()}_$safeName")

        kotlinx.coroutines.CoroutineScope(Dispatchers.IO).launch {
            runCatching {
                app.backend.downloadLocal(remote, entry.path, destFile.absolutePath)
                FileProvider.getUriForFile(this@MainActivity, "$packageName.fileprovider", destFile)
            }.onSuccess { uri ->
                withContext(Dispatchers.Main) {
                    launchViewIntent(uri, entry.mimeType, "Open ${entry.name} with…", grantRead = true)
                }
            }
        }
    }
}

@Composable
private fun MobileRcloneRoot(
    controller: MainController,
    hasAllFilesPermission: () -> Boolean,
    requestAllFilesPermission: () -> Unit,
    onOpenExternalStream: (url: String, mimeType: String, fileName: String) -> Unit,
    onOpenProxyContent: (remote: String, entry: FileEntry) -> Unit,
    onDownloadAndOpen: (remote: String, entry: FileEntry) -> Unit,
    onLaunchOAuth: (authUrl: String) -> Unit,
    onTransfersStarted: () -> Unit,
    onShareText: (title: String, content: String) -> Unit
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val state by controller.state.collectAsState()
    val snackbarHostState = remember { SnackbarHostState() }
    var importedConfText by remember { mutableStateOf<String?>(null) }

    // Request notification permission on Android 13+ for foreground transfer/streaming notifications.
    val notifLauncher = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {}
    LaunchedEffect(Unit) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            notifLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }

    // File picker for importing rclone.conf
    val confPickerLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            scope.launch(Dispatchers.IO) {
                val text = runCatching {
                    context.contentResolver.openInputStream(uri)?.bufferedReader()?.use { it.readText() }
                }.getOrNull()
                if (!text.isNullOrBlank()) {
                    withContext(Dispatchers.Main) { importedConfText = text }
                }
            }
        }
    }

    // File picker for uploading a local file into the current remote folder
    val uploadPickerLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) {
            scope.launch(Dispatchers.IO) {
                val displayName = context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
                    ?.use { cursor ->
                        if (cursor.moveToFirst()) cursor.getString(0) else null
                    } ?: "upload_${System.currentTimeMillis()}"
                val tmp = File(context.cacheDir, "upload_${System.currentTimeMillis()}_$displayName")
                runCatching {
                    context.contentResolver.openInputStream(uri)?.use { input ->
                        tmp.outputStream().use { output -> input.copyTo(output) }
                    }
                    val targetPath = RcloneConfigHelper.joinPath(state.currentPath, displayName)
                    controller.backend.uploadLocal(tmp.absolutePath, state.currentRemote, targetPath)
                }
                tmp.delete()
                withContext(Dispatchers.Main) { controller.refreshCurrentDirectory() }
            }
        }
    }

    LaunchedEffect(controller) {
        controller.events.collect { event ->
            when (event) {
                is UiEvent.OpenStreamUrl ->
                    onOpenExternalStream(event.registration.url, event.registration.mimeType, event.registration.fileName)
                is UiEvent.OpenProxyContent ->
                    onOpenProxyContent(event.remote, event.entry)
                is UiEvent.DownloadAndOpen ->
                    onDownloadAndOpen(event.remote, event.entry)
                is UiEvent.LaunchOAuthBrowser ->
                    onLaunchOAuth(event.authUrl)
                is UiEvent.TransfersStarted ->
                    onTransfersStarted()
            }
        }
    }

    LaunchedEffect(state.statusMessage, state.errorMessage) {
        val msg = state.errorMessage ?: state.statusMessage
        if (!msg.isNullOrBlank()) {
            snackbarHostState.showSnackbar(msg)
            controller.clearMessages()
        }
    }

    // Handle Android Back button cleanly inside explorer folders and editor.
    BackHandler(enabled = state.editorDoc != null || (state.activeTab == AppTab.EXPLORER && state.currentPath.isNotEmpty())) {
        if (state.editorDoc != null) {
            controller.closeEditor()
        } else {
            controller.navigateUp()
        }
    }

    if (state.isInitializing) {
        Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                CircularProgressIndicator()
                Text("Unlocking Post-Quantum rclone Vault…", modifier = Modifier.padding(top = 12.dp))
            }
        }
        return
    }

    state.editorDoc?.let { doc ->
        TextEditorScreen(
            doc = doc,
            isSaving = state.isSavingEditor,
            onContentChange = { controller.updateEditorContent(it) },
            onSave = { closeAfter -> controller.saveEditorDocument(closeAfter) },
            onClose = { controller.closeEditor() }
        )
        return
    }

    Scaffold(
        snackbarHost = { SnackbarHost(snackbarHostState) },
        bottomBar = {
            NavigationBar {
                NavigationBarItem(
                    selected = state.activeTab == AppTab.EXPLORER,
                    onClick = { controller.selectTab(AppTab.EXPLORER) },
                    icon = { Icon(Icons.Default.Folder, contentDescription = null) },
                    label = { Text("Files") }
                )
                NavigationBarItem(
                    selected = state.activeTab == AppTab.REMOTES,
                    onClick = { controller.selectTab(AppTab.REMOTES) },
                    icon = { Icon(Icons.Default.Cloud, contentDescription = null) },
                    label = { Text("Remotes") }
                )
                NavigationBarItem(
                    selected = state.activeTab == AppTab.TRANSFERS,
                    onClick = { controller.selectTab(AppTab.TRANSFERS) },
                    icon = { Icon(Icons.Default.SwapHoriz, contentDescription = null) },
                    label = {
                        val running = state.transfers.count { it.status == "running" }
                        Text(if (running > 0) "Transfers ($running)" else "Transfers")
                    }
                )
            }
        }
    ) { outerPadding ->
        Box(modifier = Modifier.padding(outerPadding)) {
            when (state.activeTab) {
                AppTab.EXPLORER -> ExplorerScreen(
                    state = state,
                    controller = controller,
                    needsStoragePermission = !hasAllFilesPermission(),
                    onRequestStoragePermission = requestAllFilesPermission,
                    onPickUploadFile = { uploadPickerLauncher.launch(arrayOf("*/*")) }
                )
                AppTab.REMOTES -> RemotesScreen(
                    state = state,
                    controller = controller,
                    importedConfText = importedConfText,
                    onClearImportedConfText = { importedConfText = null },
                    onPickRcloneConfFile = { confPickerLauncher.launch(arrayOf("*/*")) },
                    onShareExportedText = onShareText
                )
                AppTab.TRANSFERS -> TransfersScreen(
                    state = state,
                    controller = controller
                )
            }
        }
    }
}
