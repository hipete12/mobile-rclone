package com.mobilerclone

import android.app.Application
import android.os.Environment
import android.webkit.MimeTypeMap
import com.mobilerclone.cache.AndroidMediaCompressor
import com.mobilerclone.cache.CachePause
import com.mobilerclone.cache.FolderMediaCacheManager
import com.mobilerclone.rclone.NativeRcloneBackend
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.SecuritySummary
import com.mobilerclone.rclone.TransferLimits
import com.mobilerclone.security.KeystoreSeedStore
import com.mobilerclone.service.TransferAndStreamService
import com.mobilerclone.tags.TagKeeper
import com.mobilerclone.ui.ImageThumbnailCache
import com.mobilerclone.upload.AndroidUploadSourceBridge
import com.mobilerclone.upload.UploadCopies
import com.mobilerclone.upload.UploadListener
import com.mobilerclone.upload.UploadQueueManager
import java.io.File
import kotlin.concurrent.thread
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

class MobileRcloneApp : Application() {
    val backend: RcloneBackend by lazy { NativeRcloneBackend() }

    private val jobScope = CoroutineScope(SupervisorJob() + Dispatchers.Default)

    /** Here and not in the activity, because jobs also go on without one. */
    val jobs: BackgroundJobs by lazy {
        val prefs = getSharedPreferences(PREFS_NAME, MODE_PRIVATE)
        val saved = JobSettings(
            suspended = prefs.getBoolean(KEY_JOBS_SUSPENDED, false),
            waitForWifi = prefs.getBoolean(KEY_JOBS_WAIT_FOR_WIFI, true)
        )
        BackgroundJobs(saved) { settings ->
            prefs.edit()
                .putBoolean(KEY_JOBS_SUSPENDED, settings.suspended)
                .putBoolean(KEY_JOBS_WAIT_FOR_WIFI, settings.waitForWifi)
                .apply()
        }.also { it.watchConnection(this) }
    }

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
        ).also { manager ->
            // Undispatched, so that nothing starts before the first answer.
            jobScope.launch(start = CoroutineStart.UNDISPATCHED) {
                jobs.hold.collect { hold ->
                    manager.backgroundScheduler.setPaused(CachePause.SUSPENDED, hold == JobHold.SUSPENDED)
                    manager.backgroundScheduler.setPaused(CachePause.MOBILE_DATA, hold == JobHold.MOBILE_DATA)
                }
            }
        }
    }
    val tagKeeper: TagKeeper by lazy { TagKeeper(backend, CoroutineScope(SupervisorJob() + Dispatchers.IO)) }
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
            },
            listener = object : UploadListener {
                private val scheduler get() = mediaCacheManager.backgroundScheduler

                override fun onUploaded(remote: String, path: String, file: File, temporary: Boolean, isNew: Boolean) =
                    scheduler.addUploaded(remote, path, file, temporary, isNew)

                override fun onUploadsFinished(remote: String) = scheduler.finishUploads(remote)
            },
            copies = mediaCacheManager.backgroundScheduler.run { UploadCopies(currentConfig, isCachingUploads, manifestUpdates) },
            tagKeeper = tagKeeper,
            hold = jobs.hold
        ).also { it.setTransferLimits(transferLimits) }
    }

    /** Here and not in the activity, because transfers also go on without one. */
    var transferLimits: TransferLimits
        get() = getSharedPreferences(PREFS_NAME, MODE_PRIVATE).run {
            TransferLimits(
                uploads = getInt(KEY_PARALLEL_UPLOADS, TransferLimits.DEFAULT),
                downloads = getInt(KEY_PARALLEL_DOWNLOADS, TransferLimits.DEFAULT)
            ).normalized()
        }
        set(limits) = getSharedPreferences(PREFS_NAME, MODE_PRIVATE).edit()
            .putInt(KEY_PARALLEL_UPLOADS, limits.uploads)
            .putInt(KEY_PARALLEL_DOWNLOADS, limits.downloads)
            .apply()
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
                val vaultFile = File(noBackupFilesDir, "rclone.pqvault")
                val hadVault = vaultFile.length() > 0
                val existingSeed = runCatching { seedStore.loadSeedJsonOrEmpty() }.getOrElse { err ->
                    // A new key would not open the remotes that are stored already.
                    if (hadVault) throw IllegalStateException("The key for your remotes can't be read: ${err.message}", err)
                    ""
                }
                val defaultLocalRoot = runCatching {
                    Environment.getExternalStorageDirectory()?.absolutePath
                }.getOrNull()?.takeIf { it.isNotBlank() } ?: filesDir.absolutePath

                val res = backend.init(
                    vaultPath = vaultFile.absolutePath,
                    keypairSeedJson = existingSeed,
                    defaultLocalRoot = defaultLocalRoot
                )
                if (existingSeed.isBlank() && res.keypairSeedJson.isNotBlank()) {
                    try {
                        seedStore.saveSeedJson(res.keypairSeedJson)
                    } catch (err: Exception) {
                        // Nobody could open it later on.
                        if (!hadVault) vaultFile.delete()
                        throw err
                    }
                }
                securitySummary = res.security
                runCatching { backend.setTransferLimits(transferLimits) }
                runCatching { backend.holdTransfers(jobs.hold.value) }
                jobScope.launch { followHold() }
                isEngineReady = true
            }
        }
        uploadQueueManager.onEngineReady()
    }

    private suspend fun followHold() {
        var before: JobHold? = null
        jobs.hold.collect { hold ->
            runCatching { backend.holdTransfers(hold) }
            // The service has ended while everything was suspended.
            if (before == JobHold.SUSPENDED && hasTransfers()) {
                runCatching { TransferAndStreamService.notifyTransfersActive(this) }
            }
            before = hold
        }
    }

    private suspend fun hasTransfers() = uploadQueueManager.hasActiveBatches() ||
        runCatching { backend.listTransfers().any { it.isUnfinished } }.getOrDefault(false)

    fun ensureEngineInitializedBlocking() {
        if (!isEngineReady) {
            runBlocking { ensureEngineInitialized() }
        }
    }

    companion object {
        const val PREFS_NAME = "mobile_rclone_prefs"
        private const val KEY_PARALLEL_UPLOADS = "parallel_uploads"
        private const val KEY_PARALLEL_DOWNLOADS = "parallel_downloads"
        private const val KEY_JOBS_SUSPENDED = "jobs_suspended"
        private const val KEY_JOBS_WAIT_FOR_WIFI = "jobs_wait_for_wifi"

        @Volatile
        lateinit var instance: MobileRcloneApp
            private set
    }
}
