package com.mobilerclone

import android.app.Application
import android.os.Environment
import com.mobilerclone.cache.AndroidMediaCompressor
import com.mobilerclone.cache.FolderMediaCacheManager
import com.mobilerclone.rclone.NativeRcloneBackend
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.SecuritySummary
import com.mobilerclone.security.KeystoreSeedStore
import com.mobilerclone.ui.ImageThumbnailCache
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.io.File

class MobileRcloneApp : Application() {
    val backend: RcloneBackend by lazy { NativeRcloneBackend() }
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
    private val initMutex = Mutex()

    @Volatile
    var isEngineReady: Boolean = false
        private set

    @Volatile
    var securitySummary: SecuritySummary = SecuritySummary()
        private set

    override fun onCreate() {
        super.onCreate()
        instance = this
    }

    override fun onLowMemory() {
        super.onLowMemory()
        runCatching { thumbnailCache.clearMemoryCache() }
    }

    suspend fun ensureEngineInitialized() {
        if (isEngineReady) return
        initMutex.withLock {
            if (isEngineReady) return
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
