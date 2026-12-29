package com.mobilerclone

import android.app.Application
import android.os.Environment
import android.webkit.MimeTypeMap
import com.mobilerclone.cache.AndroidMediaCompressor
import com.mobilerclone.cache.FolderMediaCacheManager
import com.mobilerclone.rclone.NativeRcloneBackend
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.SecuritySummary
import com.mobilerclone.security.KeystoreSeedStore
import com.mobilerclone.service.TransferAndStreamService
import com.mobilerclone.ui.ImageThumbnailCache
import com.mobilerclone.upload.AndroidUploadSourceBridge
import com.mobilerclone.upload.UploadQueueManager
import java.io.File
import kotlin.concurrent.thread
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

class MobileRcloneApp : Application() {
    val backend: RcloneBackend by lazy { NativeRcloneBackend() }

    /** Files that were downloaded to open them. */
    val openCacheDir: File get() = File(cacheDir, "open_cache")
    val thumbnailCache: ImageThumbnailCache by lazy {
        ImageThumbnailCache(
            backend = backend,
            cacheRootDir = cacheDir,
            localStorageRoot = runCatching { Environment.getExternalStorageDirectory() }.getOrNull()
        )
    }
    val mediaCacheManager: FolderMediaCacheManager by lazy {
        FolderMediaCacheManager(
            backend = backend,
            compressor = AndroidMediaCompressor(this),
            workRootDir = cacheDir,
            localStorageRoot = runCatching { Environment.getExternalStorageDirectory() }.getOrNull()
        )
    }
    val uploadQueueManager: UploadQueueManager by lazy {
        UploadQueueManager(
            backend = backend,
            sourceBridge = AndroidUploadSourceBridge(
                context = this,
                localStorageRoot = runCatching { Environment.getExternalStorageDirectory() }.getOrNull()
            ),
            storageRootDir = filesDir,
            onNeedForegroundService = {
                runCatching { TransferAndStreamService.notifyTransfersActive(this) }
            }
        )
    }
    private val initMutex = Mutex()
    private val sessionLock = Any()

    @Volatile
    private var sessionController: com.mobilerclone.ui.MainController? = null

    @Volatile
    private var taskWasRemoved: Boolean = false

    @Volatile
    var isEngineReady: Boolean = false
        private set

    @Volatile
    var securitySummary: SecuritySummary = SecuritySummary()
        private set

    fun acquireSessionController(
        forceFreshStart: Boolean,
        restoreState: com.mobilerclone.ui.SessionNavSnapshot?,
        factory: () -> com.mobilerclone.ui.MainController
    ): Pair<com.mobilerclone.ui.MainController, Boolean> {
        synchronized(sessionLock) {
            val existing = sessionController
            if (existing != null && !forceFreshStart) {
                return existing to false
            }
            existing?.dispose()
            val fresh = factory()
            sessionController = fresh
            fresh.start(if (forceFreshStart) null else restoreState)
            return fresh to true
        }
    }

    fun markTaskRemovedAndResetUi() {
        synchronized(sessionLock) {
            taskWasRemoved = true
            sessionController?.dispose()
            sessionController = null
        }
    }

    /** Tells the open screen that a stream is over. */
    fun onStreamEnded(token: String) {
        sessionController?.onStreamEnded(token)
    }

    fun consumeTaskRemoved(): Boolean {
        synchronized(sessionLock) {
            val removed = taskWasRemoved
            taskWasRemoved = false
            return removed
        }
    }

    fun resetUiSession() {
        synchronized(sessionLock) {
            sessionController?.dispose()
            sessionController = null
        }
    }

    override fun onCreate() {
        super.onCreate()
        instance = this
        thread(name = "open-cache-cleanup") { deleteOpenedMedia() }
    }

    /** Videos and sound files that were loaded for another app are large. Nothing uses them after a restart. */
    private fun deleteOpenedMedia() {
        for (file in openCacheDir.listFiles().orEmpty()) {
            val type = MimeTypeMap.getSingleton().getMimeTypeFromExtension(file.extension.lowercase()).orEmpty()
            if (type.startsWith("video/") || type.startsWith("audio/")) file.delete()
        }
    }

    override fun onLowMemory() {
        super.onLowMemory()
        runCatching { thumbnailCache.clearMemoryCache() }
    }

    suspend fun ensureEngineInitialized() {
        if (isEngineReady) {
            uploadQueueManager.onEngineReady()
            return
        }
        initMutex.withLock {
            if (!isEngineReady) {
                val seedStore = KeystoreSeedStore(this)
                val existingSeed = runCatching { seedStore.loadSeedJsonOrEmpty() }.getOrDefault("")
                val vaultFile = File(noBackupFilesDir, "rclone.pqvault")
                val defaultLocalRoot = runCatching {
                    Environment.getExternalStorageDirectory()?.absolutePath
                }.getOrNull()?.takeIf { it.isNotBlank() } ?: filesDir.absolutePath

                val res = backend.init(
                    vaultPath = vaultFile.absolutePath,
                    keypairSeedJson = existingSeed,
                    defaultLocalRoot = defaultLocalRoot
                )
                if (existingSeed.isBlank() && res.keypairSeedJson.isNotBlank()) {
                    seedStore.saveSeedJson(res.keypairSeedJson)
                }
                securitySummary = res.security
                isEngineReady = true
            }
        }
        uploadQueueManager.onEngineReady()
    }

    fun ensureEngineInitializedBlocking() {
        if (!isEngineReady) {
            runBlocking { ensureEngineInitialized() }
        }
    }

    companion object {
        @Volatile
        lateinit var instance: MobileRcloneApp
            private set
    }
}
