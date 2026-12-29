package com.mobilerclone.upload

import com.mobilerclone.rclone.FileEntry
import kotlinx.serialization.Serializable

@Serializable
enum class UploadBatchStatus {
    PREPARING,
    QUEUED,
    UPLOADING,
    PAUSED,
    INTERRUPTED,
    COMPLETED,
    FAILED,
    CANCELLED
}

@Serializable
enum class UploadItemStatus {
    PENDING,
    STAGED,
    UPLOADING,
    COMPLETED,
    FAILED
}

@Serializable
enum class TransferBatchDirection {
    UPLOAD,
    DOWNLOAD
}

@Serializable
enum class UploadSourceKind {
    SAF_TREE,
    SAF_FILES,
    LOCAL_ENTRIES,
    REMOTE_ENTRIES
}

@Serializable
data class UploadBatchItem(
    val index: Int,
    val displayName: String,
    val relativePath: String,
    val remotePath: String,
    val sizeBytes: Long = 0L,
    val contentUri: String = "",
    val localSourcePath: String = "",
    val stagedPath: String = "",
    val status: UploadItemStatus = UploadItemStatus.PENDING,
    val attempts: Int = 0,
    val error: String = ""
)

@Serializable
data class UploadBatch(
    val id: String,
    val title: String,
    val sourceKind: UploadSourceKind,
    val direction: TransferBatchDirection = TransferBatchDirection.UPLOAD,
    val dstRemote: String,
    val dstDir: String,
    val remoteRoot: String,
    val srcRemote: String = "",
    val srcDir: String = "",
    val sourceTreeUri: String = "",
    val sourceFileUris: List<String> = emptyList(),
    val sourceLocalEntries: List<FileEntry> = emptyList(),
    val sourceRemoteEntries: List<FileEntry> = emptyList(),
    val destLocalDirPath: String = "",
    val destTreeUri: String = "",
    val status: UploadBatchStatus = UploadBatchStatus.PREPARING,
    val dirsToCreate: List<String> = emptyList(),
    val dirsPrepared: Boolean = false,
    val manifestPrepared: Boolean = false,
    val items: List<UploadBatchItem> = emptyList(),
    val totalFiles: Int = 0,
    val stagedFiles: Int = 0,
    val completedFiles: Int = 0,
    val failedFiles: Int = 0,
    val totalBytes: Long = 0L,
    val completedBytes: Long = 0L,
    val activeFileName: String = "",
    val activeFileIndex: Int = -1,
    val activeFileTransferredBytes: Long = 0L,
    val activeFileTotalBytes: Long = 0L,
    val speedBytesPerSec: Double = 0.0,
    val statusDetail: String = "",
    val lastError: String = "",
    val createdAtMillis: Long = System.currentTimeMillis(),
    val updatedAtMillis: Long = System.currentTimeMillis()
) {
    val isDownload: Boolean
        get() = direction == TransferBatchDirection.DOWNLOAD

    val verbPresent: String
        get() = if (isDownload) "Downloading" else "Uploading"

    val verbPast: String
        get() = if (isDownload) "downloaded" else "uploaded"

    val isActive: Boolean
        get() = status == UploadBatchStatus.PREPARING ||
            status == UploadBatchStatus.QUEUED ||
            status == UploadBatchStatus.UPLOADING

    val canResume: Boolean
        get() = status == UploadBatchStatus.PAUSED ||
            status == UploadBatchStatus.INTERRUPTED ||
            status == UploadBatchStatus.FAILED

    val isFinished: Boolean
        get() = status == UploadBatchStatus.COMPLETED ||
            status == UploadBatchStatus.CANCELLED

    val aggregateTransferredBytes: Long
        get() = (completedBytes + activeFileTransferredBytes).let { sum ->
            if (totalBytes > 0L) sum.coerceAtMost(totalBytes) else sum
        }

    val progressFraction: Float?
        get() = when {
            status == UploadBatchStatus.COMPLETED -> 1f
            status == UploadBatchStatus.PREPARING && totalFiles > 0 && !isDownload ->
                (stagedFiles.toFloat() / totalFiles.toFloat()).coerceIn(0f, 1f)
            totalBytes > 0L -> (aggregateTransferredBytes.toFloat() / totalBytes.toFloat()).coerceIn(0f, 1f)
            totalFiles > 0 -> (completedFiles.toFloat() / totalFiles.toFloat()).coerceIn(0f, 1f)
            else -> null
        }

    val etaSeconds: Long?
        get() = if (status == UploadBatchStatus.UPLOADING && totalBytes > aggregateTransferredBytes && speedBytesPerSec > 1.0) {
            ((totalBytes - aggregateTransferredBytes) / speedBytesPerSec).toLong().coerceAtLeast(1L)
        } else {
            null
        }
}
