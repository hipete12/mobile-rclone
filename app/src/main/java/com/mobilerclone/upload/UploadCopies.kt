package com.mobilerclone.upload

import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.cache.MediaCacheManifest
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.StateFlow

/** What the media cache tells about the small copies of uploaded pictures. */
class UploadCopies(
    val config: StateFlow<MediaCacheConfig>,
    /** Whether copies of uploaded pictures are still to be made. */
    val isWorking: StateFlow<Boolean>,
    /** Remote, folder and what has a copy there, after every change. */
    val manifests: Flow<Triple<String, String, MediaCacheManifest>>
)

/** Counts the pictures of an upload that get a copy, and those that have one. */
internal fun countCopies(batch: UploadBatch, copies: UploadCopies?): UploadBatch {
    val config = copies?.config?.value
    if (config == null || !batch.followsCopies || batch.isDownload) return batch
    val folders = HashMap<String, Boolean>()
    val pictures = batch.items.filter { item ->
        // The normal caching looks after files that were there before.
        !item.unchanged && item.status != UploadItemStatus.FAILED &&
            RcloneConfigHelper.isImageEntry(FileEntry(item.remotePath.substringAfterLast('/'), item.remotePath)) &&
            !RcloneConfigHelper.isInsideMediaCachePath(item.remotePath) &&
            folders.getOrPut(RcloneConfigHelper.parentPath(item.remotePath)) {
                config.caches(batch.dstRemote, RcloneConfigHelper.parentPath(item.remotePath))
            }
    }
    val cached = pictures.count { it.isCached && it.status == UploadItemStatus.COMPLETED }
    return batch.copy(
        picturesToCache = pictures.size,
        picturesCached = cached,
        isCaching = batch.status == UploadBatchStatus.COMPLETED && cached < pictures.size && copies.isWorking.value
    )
}

/** Marks the files of an upload that are in [manifest], the one of [folder]. */
internal fun markCached(batch: UploadBatch, folder: String, manifest: MediaCacheManifest): UploadBatch {
    var changed = false
    val items = batch.items.map { item ->
        if (item.isCached || RcloneConfigHelper.parentPath(item.remotePath) != folder) return@map item
        val copy = manifest.entries[item.remotePath.substringAfterLast('/')]
        // With another size it is the copy of a file that was there before.
        val isCopy = copy != null && copy.cachedFileName.isNotBlank() &&
            (item.sizeBytes <= 0L || copy.sourceSize == item.sizeBytes)
        if (isCopy) item.copy(isCached = true).also { changed = true } else item
    }
    return if (changed) batch.copy(items = items) else batch
}
