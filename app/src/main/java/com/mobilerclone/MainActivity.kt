package com.mobilerclone

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.isSystemInDarkTheme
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
import com.mobilerclone.ui.ImageViewerScreen
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.ProgressDetailDialog
import com.mobilerclone.ui.RemotesScreen
import com.mobilerclone.ui.TextEditorScreen
import com.mobilerclone.ui.TransfersScreen
import com.mobilerclone.ui.UiEvent
import com.mobilerclone.ui.theme.AppThemeMode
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

    @Volatile
    private var leftActivityWhileStreaming = false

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

        val savedUseBuiltinImageViewer = prefs.getBoolean(KEY_USE_BUILTIN_IMAGE_VIEWER, true)
        val savedThemeMode = prefs.getString(KEY_THEME_MODE, null)
            ?.let { raw -> runCatching { AppThemeMode.valueOf(raw) }.getOrNull() }
            ?: AppThemeMode.SYSTEM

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
            },
            uploadQueueManager = app.uploadQueueManager,
            initialUseBuiltinImageViewer = savedUseBuiltinImageViewer,
            onUseBuiltinImageViewerChanged = { enabled ->
                prefs.edit().putBoolean(KEY_USE_BUILTIN_IMAGE_VIEWER, enabled).apply()
            },
            initialThemeMode = savedThemeMode,
            onThemeModeChanged = { mode ->
                prefs.edit().putString(KEY_THEME_MODE, mode.name).apply()
            }
        )
        controller.start()

        setContent {
            val state by controller.state.collectAsState()
            val isDark = state.themeMode.resolveDark(isSystemInDarkTheme())
            LaunchedEffect(isDark) {
                WindowCompat.getInsetsController(window, window.decorView).apply {
                    isAppearanceLightStatusBars = !isDark
                    isAppearanceLightNavigationBars = !isDark
                }
            }
            MobileRcloneTheme(darkTheme = isDark) {
                MobileRcloneRoot(
                    controller = controller,
                    thumbnailCache = app.thumbnailCache,
                    hasAllFilesPermission = { hasAllFilesAccess() },
                    requestAllFilesPermission = { openAllFilesAccessSettings() },
                    onOpenExternalStream = { url, mimeType, fileName, token, alwaysChoose ->
                        TransferAndStreamService.notifyStreamActive(this, fileName, token)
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

    override fun onStop() {
        if (::controller.isInitialized && controller.state.value.activeStream != null) {
            leftActivityWhileStreaming = true
        }
        super.onStop()
    }

    override fun onResume() {
        super.onResume()
        if (::controller.isInitialized && leftActivityWhileStreaming) {
            leftActivityWhileStreaming = false
            controller.stopActiveStream(silent = true)
            TransferAndStreamService.stopStream(this)
        }
    }

    override fun onDestroy() {
        if (::controller.isInitialized) {
            controller.stopActiveStream(silent = true)
        }
        TransferAndStreamService.stopStream(this)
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
        private const val KEY_USE_BUILTIN_IMAGE_VIEWER = "use_builtin_image_viewer"
        private const val KEY_THEME_MODE = "theme_mode"
    }
}

@Composable
private fun MobileRcloneRoot(
    controller: MainController,
    thumbnailCache: ImageThumbnailCache,
    hasAllFilesPermission: () -> Boolean,
    requestAllFilesPermission: () -> Unit,
    onOpenExternalStream: (url: String, mimeType: String, fileName: String, token: String, alwaysChoose: Boolean) -> Unit,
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
    var pendingDownloadEntries by remember { mutableStateOf<List<FileEntry>>(emptyList()) }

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

    // Multi-file system picker: staged & uploaded via process-scoped resumable UploadQueueManager
    val uploadFilesLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isNotEmpty()) {
            controller.enqueueSafFiles(uris.map { it.toString() })
        }
    }

    // System folder picker (OpenDocumentTree): prepared & uploaded via process-scoped resumable UploadQueueManager
    val uploadFolderLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { treeUri ->
        if (treeUri != null) {
            controller.enqueueSafFolder(treeUri.toString())
        }
    }

    // System destination folder picker for bulk downloads (folders + files)
    val downloadFolderLauncher = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { treeUri ->
        val entries = pendingDownloadEntries
        pendingDownloadEntries = emptyList()
        if (treeUri != null && entries.isNotEmpty()) {
            controller.downloadRemoteEntries(entries, destTreeUri = treeUri.toString())
        }
    }

    LaunchedEffect(controller) {
        controller.events.collect { event ->
            when (event) {
                is UiEvent.OpenStreamUrl ->
                    onOpenExternalStream(
                        event.registration.url,
                        event.registration.mimeType,
                        event.registration.fileName,
                        event.registration.token,
                        event.alwaysChoose
                    )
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

    // Handle Android Back button cleanly inside progress detail, image viewer, explorer folders, fullscreen grid, and editor.
    BackHandler(
        enabled = state.progressDetailTarget != null ||
            state.imageViewer != null ||
            state.editorDoc != null ||
            isImmersiveGrid ||
            (state.activeTab == AppTab.EXPLORER && state.currentPath.isNotEmpty())
    ) {
        when {
            state.progressDetailTarget != null -> controller.closeProgressDetail()
            state.imageViewer != null -> controller.closeImageViewer()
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

    state.imageViewer?.let { viewer ->
        ImageViewerScreen(
            viewer = viewer,
            state = state,
            controller = controller,
            thumbnailCache = thumbnailCache,
            onClose = { controller.closeImageViewer() }
        )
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

    val hasActiveTransfers = state.transfers.any { it.status == "running" || it.status == "pending" } ||
        state.uploadBatches.any { it.isActive }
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
                            val running = state.transfers.count { it.status == "running" } +
                                state.uploadBatches.count { it.isActive }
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
                    onPickUploadFolder = { uploadFolderLauncher.launch(null) },
                    onPickDownloadFolder = { entries ->
                        pendingDownloadEntries = entries
                        downloadFolderLauncher.launch(null)
                    }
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

    state.progressDetailTarget?.let { target ->
        ProgressDetailDialog(
            target = target,
            state = state,
            controller = controller,
            onOpenCacheSettings = {
                controller.closeProgressDetail()
                controller.selectTab(AppTab.EXPLORER)
            },
            onDismiss = { controller.closeProgressDetail() }
        )
    }
}
