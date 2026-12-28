package com.mobilerclone

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.DocumentsContract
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
import androidx.compose.foundation.layout.WindowInsets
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
import androidx.compose.material3.ScaffoldDefaults
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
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
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.provider.RcloneStreamContentProvider
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.service.TransferAndStreamService
import com.mobilerclone.ui.AppTab
import com.mobilerclone.ui.ExplorerScreen
import com.mobilerclone.ui.ExplorerViewMode
import com.mobilerclone.ui.GridViewConfig
import com.mobilerclone.ui.ImageThumbnailCache
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.RemotesScreen
import com.mobilerclone.ui.TextEditorScreen
import com.mobilerclone.ui.TransfersScreen
import com.mobilerclone.ui.UiEvent
import com.mobilerclone.ui.theme.MobileRcloneTheme
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.io.File

class MainActivity : ComponentActivity() {
    private lateinit var controller: MainController
    private val activityScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val prefsJson = Json { ignoreUnknownKeys = true; encodeDefaults = true }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)

        val app = application as MobileRcloneApp
        val prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE)
        val savedGridConfig = GridViewConfig(
            columns = prefs.getInt(KEY_GRID_COLUMNS, GridViewConfig.DEFAULT_COLUMNS),
            spacingDp = prefs.getInt(KEY_GRID_SPACING_DP, GridViewConfig.DEFAULT_SPACING_DP),
            showLabels = prefs.getBoolean(KEY_GRID_SHOW_LABELS, true)
        ).normalized()
        val savedMediaCacheConfig = prefs.getString(KEY_MEDIA_CACHE_CONFIG_JSON, null)
            ?.let { raw -> runCatching { prefsJson.decodeFromString<MediaCacheConfig>(raw) }.getOrNull() }
            ?.normalized()
            ?: MediaCacheConfig()

        controller = MainController(
            backend = app.backend,
            initializer = { app.ensureEngineInitialized() },
            initialGridConfig = savedGridConfig,
            onGridConfigChanged = { cfg ->
                prefs.edit()
                    .putInt(KEY_GRID_COLUMNS, cfg.columns)
                    .putInt(KEY_GRID_SPACING_DP, cfg.spacingDp)
                    .putBoolean(KEY_GRID_SHOW_LABELS, cfg.showLabels)
                    .apply()
            },
            mediaCacheManager = app.mediaCacheManager,
            initialMediaCacheConfig = savedMediaCacheConfig,
            onMediaCacheConfigChanged = { cfg ->
                prefs.edit()
                    .putString(KEY_MEDIA_CACHE_CONFIG_JSON, prefsJson.encodeToString(cfg))
                    .apply()
            }
        )
        controller.start()

        setContent {
            MobileRcloneTheme {
                MobileRcloneRoot(
                    controller = controller,
                    thumbnailCache = app.thumbnailCache,
                    hasAllFilesPermission = { hasAllFilesAccess() },
                    requestAllFilesPermission = { openAllFilesAccessSettings() },
                    onOpenExternalStream = { url, mimeType, fileName, alwaysChoose ->
                        TransferAndStreamService.notifyStreamActive(this, fileName)
                        launchViewIntent(
                            uri = Uri.parse(url),
                            mimeType = mimeType,
                            chooserTitle = "Stream $fileName with…",
                            grantRead = false,
                            forceChooser = alwaysChoose
                        )
                    },
                    onOpenProxyContent = { remote, entry, alwaysChoose ->
                        val uri = RcloneStreamContentProvider.buildUri(this, remote, entry.path, entry.name)
                        launchViewIntent(
                            uri = uri,
                            mimeType = entry.mimeType,
                            chooserTitle = "Open ${entry.name} with…",
                            grantRead = true,
                            forceChooser = alwaysChoose
                        )
                    },
                    onDownloadAndOpen = { remote, entry, alwaysChoose ->
                        downloadAndOpenExternal(app, remote, entry, alwaysChoose)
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
        activityScope.cancel()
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

    /**
     * Launches an external app for the given URI.
     * When [forceChooser] is false (default tap), launches the raw ACTION_VIEW intent so Android's
     * native ResolverActivity displays the "Always / Just once" default-app choice.
     * When [forceChooser] is true ("Open with…"), wraps in Intent.createChooser to let the user
     * pick a different app even if a default was previously set.
     */
    private fun launchViewIntent(
        uri: Uri,
        mimeType: String,
        chooserTitle: String,
        grantRead: Boolean = false,
        forceChooser: Boolean = false
    ) {
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, mimeType.ifBlank { "*/*" })
            if (grantRead) {
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
        }
        try {
            if (forceChooser) {
                startActivity(Intent.createChooser(intent, chooserTitle))
            } else {
                startActivity(intent)
            }
        } catch (_: ActivityNotFoundException) {
            controller.postError("No installed app found to open $mimeType")
        } catch (err: Exception) {
            controller.postError(err.message ?: "Unable to open file with external app")
        }
    }

    private fun downloadAndOpenExternal(
        app: MobileRcloneApp,
        remote: String,
        entry: FileEntry,
        alwaysChoose: Boolean
    ) {
        val cacheDir = File(cacheDir, "open_cache").apply { mkdirs() }
        val destFile = File(cacheDir, RcloneConfigHelper.cacheKeyFileName(remote, entry))

        activityScope.launch {
            runCatching {
                val alreadyCached = destFile.exists() && destFile.length() > 0 &&
                    (entry.size <= 0 || destFile.length() == entry.size)
                if (!alreadyCached) {
                    withContext(Dispatchers.Main) {
                        controller.postStatus("Loading ${entry.name}…")
                    }
                    trimOpenCacheIfNeeded(cacheDir, maxBytes = 250L * 1024 * 1024)
                    val pollJob = activityScope.launch {
                        while (true) {
                            controller.refreshTransfers()
                            kotlinx.coroutines.delay(500)
                        }
                    }
                    try {
                        app.backend.downloadLocalTracked(remote, entry.path, destFile.absolutePath)
                    } finally {
                        pollJob.cancel()
                        controller.refreshTransfers()
                    }
                }
                if (!destFile.exists() || (entry.size > 0 && destFile.length() == 0L)) {
                    throw IllegalStateException("Downloaded file is empty")
                }
                FileProvider.getUriForFile(this@MainActivity, "$packageName.fileprovider", destFile)
            }.onSuccess { uri ->
                withContext(Dispatchers.Main) {
                    launchViewIntent(
                        uri = uri,
                        mimeType = entry.mimeType,
                        chooserTitle = "Open ${entry.name} with…",
                        grantRead = true,
                        forceChooser = alwaysChoose
                    )
                }
            }.onFailure { err ->
                destFile.delete()
                withContext(Dispatchers.Main) {
                    controller.postError("Failed to load ${entry.name}: ${err.message}")
                }
            }
        }
    }

    private fun trimOpenCacheIfNeeded(dir: File, maxBytes: Long) {
        val files = dir.listFiles()?.sortedBy { it.lastModified() } ?: return
        var total = files.sumOf { it.length() }
        for (f in files) {
            if (total <= maxBytes) break
            val len = f.length()
            if (f.delete()) total -= len
        }
    }

    companion object {
        private const val PREFS_NAME = "mobile_rclone_prefs"
        private const val KEY_GRID_COLUMNS = "grid_columns"
        private const val KEY_GRID_SPACING_DP = "grid_spacing_dp"
        private const val KEY_GRID_SHOW_LABELS = "grid_show_labels"
        private const val KEY_MEDIA_CACHE_CONFIG_JSON = "media_cache_config_json"
    }
}

private data class SafTreeFile(
    val uri: Uri,
    val relativePath: String,
    val isDir: Boolean
)

private fun collectSafTreeEntries(context: Context, treeUri: Uri): Pair<String, List<SafTreeFile>> {
    val rootDocId = DocumentsContract.getTreeDocumentId(treeUri)
    val rootUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, rootDocId)
    val rootName = queryDisplayName(context, rootUri) ?: rootDocId.substringAfterLast('/').substringAfterLast(':')
    val collected = mutableListOf<SafTreeFile>()

    fun walk(parentDocId: String, relPrefix: String) {
        val childrenUri = DocumentsContract.buildChildDocumentsUriUsingTree(treeUri, parentDocId)
        val projection = arrayOf(
            DocumentsContract.Document.COLUMN_DOCUMENT_ID,
            DocumentsContract.Document.COLUMN_DISPLAY_NAME,
            DocumentsContract.Document.COLUMN_MIME_TYPE
        )
        context.contentResolver.query(childrenUri, projection, null, null, null)?.use { cursor ->
            val idCol = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DOCUMENT_ID)
            val nameCol = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_DISPLAY_NAME)
            val mimeCol = cursor.getColumnIndexOrThrow(DocumentsContract.Document.COLUMN_MIME_TYPE)
            while (cursor.moveToNext()) {
                val docId = cursor.getString(idCol) ?: continue
                val name = cursor.getString(nameCol) ?: continue
                val mime = cursor.getString(mimeCol).orEmpty()
                val rel = RcloneConfigHelper.joinPath(relPrefix, name)
                val docUri = DocumentsContract.buildDocumentUriUsingTree(treeUri, docId)
                if (mime == DocumentsContract.Document.MIME_TYPE_DIR) {
                    collected += SafTreeFile(docUri, rel, isDir = true)
                    walk(docId, rel)
                } else {
                    collected += SafTreeFile(docUri, rel, isDir = false)
                }
            }
        }
    }

    walk(rootDocId, "")
    return rootName to collected
}

private fun queryDisplayName(context: Context, uri: Uri): String? {
    return runCatching {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)
            ?.use { cursor -> if (cursor.moveToFirst()) cursor.getString(0) else null }
    }.getOrNull()
}

@Composable
private fun MobileRcloneRoot(
    controller: MainController,
    thumbnailCache: ImageThumbnailCache,
    hasAllFilesPermission: () -> Boolean,
    requestAllFilesPermission: () -> Unit,
    onOpenExternalStream: (url: String, mimeType: String, fileName: String, alwaysChoose: Boolean) -> Unit,
    onOpenProxyContent: (remote: String, entry: FileEntry, alwaysChoose: Boolean) -> Unit,
    onDownloadAndOpen: (remote: String, entry: FileEntry, alwaysChoose: Boolean) -> Unit,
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

    // Multi-file system picker for uploading one or more files into the current remote folder
    val uploadFilesLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) {
            val dstRemote = state.currentRemote
            val dstDir = state.currentPath
            scope.launch(Dispatchers.IO) {
                var uploaded = 0
                var firstErr: String? = null
                withContext(Dispatchers.Main) {
                    controller.postStatus("Uploading ${uris.size} file(s)…")
                    onTransfersStarted()
                }
                val pollJob = scope.launch {
                    while (true) {
                        controller.refreshTransfers()
                        kotlinx.coroutines.delay(500)
                    }
                }
                try {
                    for (uri in uris) {
                        val displayName = queryDisplayName(context, uri) ?: "upload_${System.currentTimeMillis()}"
                        val tmp = File(context.cacheDir, "upload_${System.currentTimeMillis()}_${displayName.replace(Regex("[^A-Za-z0-9._-]"), "_")}")
                        runCatching {
                            context.contentResolver.openInputStream(uri)?.use { input ->
                                tmp.outputStream().use { output -> input.copyTo(output) }
                            } ?: throw IllegalStateException("Could not open selected file")
                            val targetPath = RcloneConfigHelper.joinPath(dstDir, displayName)
                            controller.backend.uploadLocalTracked(tmp.absolutePath, dstRemote, targetPath)
                            uploaded++
                        }.onFailure { err ->
                            if (firstErr == null) firstErr = err.message
                        }
                        tmp.delete()
                    }
                } finally {
                    pollJob.cancel()
                }
                withContext(Dispatchers.Main) {
                    controller.refreshTransfers()
                    if (firstErr != null) {
                        controller.postError("Uploaded $uploaded/${uris.size} file(s): $firstErr")
                    } else {
                        controller.postStatus("Uploaded $uploaded file(s) to $dstRemote")
                    }
                    controller.refreshCurrentDirectory()
                }
            }
        }
    }

    // System folder picker (OpenDocumentTree) for recursively uploading an entire folder
    val uploadFolderLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { treeUri ->
        if (treeUri != null) {
            val dstRemote = state.currentRemote
            val dstDir = state.currentPath
            scope.launch(Dispatchers.IO) {
                val pollJob = scope.launch {
                    while (true) {
                        controller.refreshTransfers()
                        kotlinx.coroutines.delay(500)
                    }
                }
                try {
                    runCatching {
                        val (folderName, entries) = collectSafTreeEntries(context, treeUri)
                        val remoteRoot = RcloneConfigHelper.joinPath(dstDir, folderName)
                        withContext(Dispatchers.Main) {
                            controller.postStatus("Uploading folder \"$folderName\" (${entries.count { !it.isDir }} files)…")
                            onTransfersStarted()
                        }
                        controller.backend.mkdir(dstRemote, remoteRoot)
                        var uploadedFiles = 0
                        for (item in entries) {
                            val targetPath = RcloneConfigHelper.joinPath(remoteRoot, item.relativePath)
                            if (item.isDir) {
                                controller.backend.mkdir(dstRemote, targetPath)
                            } else {
                                val safeTmpName = item.relativePath.substringAfterLast('/').replace(Regex("[^A-Za-z0-9._-]"), "_")
                                val tmp = File(context.cacheDir, "upload_${System.currentTimeMillis()}_$safeTmpName")
                                try {
                                    context.contentResolver.openInputStream(item.uri)?.use { input ->
                                        tmp.outputStream().use { output -> input.copyTo(output) }
                                    } ?: continue
                                    controller.backend.uploadLocalTracked(tmp.absolutePath, dstRemote, targetPath)
                                    uploadedFiles++
                                } finally {
                                    tmp.delete()
                                }
                            }
                        }
                        folderName to uploadedFiles
                    }.onSuccess { (folderName, count) ->
                        withContext(Dispatchers.Main) {
                            controller.refreshTransfers()
                            controller.postStatus("Uploaded folder \"$folderName\" ($count files)")
                            controller.refreshCurrentDirectory()
                        }
                    }.onFailure { err ->
                        withContext(Dispatchers.Main) {
                            controller.refreshTransfers()
                            controller.postError("Folder upload failed: ${err.message}")
                        }
                    }
                } finally {
                    pollJob.cancel()
                }
            }
        }
    }

    LaunchedEffect(controller) {
        controller.events.collect { event ->
            when (event) {
                is UiEvent.OpenStreamUrl ->
                    onOpenExternalStream(event.registration.url, event.registration.mimeType, event.registration.fileName, event.alwaysChoose)
                is UiEvent.OpenProxyContent ->
                    onOpenProxyContent(event.remote, event.entry, event.alwaysChoose)
                is UiEvent.DownloadAndOpen ->
                    onDownloadAndOpen(event.remote, event.entry, event.alwaysChoose)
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

    val isImmersiveGrid = state.activeTab == AppTab.EXPLORER &&
        state.viewMode == ExplorerViewMode.GRID &&
        state.isGridFullScreen &&
        state.editorDoc == null

    // Toggle Android immersive system bars when entering/exiting fullscreen grid viewer.
    DisposableEffect(isImmersiveGrid) {
        val activity = context as? ComponentActivity
        val window = activity?.window
        if (window != null) {
            val insetsController = WindowCompat.getInsetsController(window, window.decorView)
            insetsController.systemBarsBehavior =
                WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            if (isImmersiveGrid) {
                insetsController.hide(WindowInsetsCompat.Type.systemBars())
            } else {
                insetsController.show(WindowInsetsCompat.Type.systemBars())
            }
        }
        onDispose {
            if (isImmersiveGrid && window != null) {
                WindowCompat.getInsetsController(window, window.decorView)
                    .show(WindowInsetsCompat.Type.systemBars())
            }
        }
    }

    // Handle Android Back button cleanly inside explorer folders, fullscreen grid, and editor.
    BackHandler(
        enabled = state.editorDoc != null ||
            isImmersiveGrid ||
            (state.activeTab == AppTab.EXPLORER && state.currentPath.isNotEmpty())
    ) {
        when {
            state.editorDoc != null -> controller.closeEditor()
            state.activeTab == AppTab.EXPLORER && state.currentPath.isNotEmpty() -> controller.navigateUp()
            isImmersiveGrid -> controller.setGridFullScreen(false)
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

    val hasActiveTransfers = state.transfers.any { it.status == "running" || it.status == "pending" }
    LaunchedEffect(hasActiveTransfers) {
        while (hasActiveTransfers) {
            kotlinx.coroutines.delay(750)
            controller.refreshTransfers()
        }
    }

    Scaffold(
        snackbarHost = { SnackbarHost(snackbarHostState) },
        contentWindowInsets = if (isImmersiveGrid) WindowInsets(0, 0, 0, 0) else ScaffoldDefaults.contentWindowInsets,
        bottomBar = {
            if (!isImmersiveGrid) {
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
        }
    ) { outerPadding ->
        Box(modifier = Modifier.padding(outerPadding)) {
            when (state.activeTab) {
                AppTab.EXPLORER -> ExplorerScreen(
                    state = state,
                    controller = controller,
                    thumbnailCache = thumbnailCache,
                    needsStoragePermission = !hasAllFilesPermission(),
                    onRequestStoragePermission = requestAllFilesPermission,
                    onPickUploadFiles = { uploadFilesLauncher.launch(arrayOf("*/*")) },
                    onPickUploadFolder = { uploadFolderLauncher.launch(null) }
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
