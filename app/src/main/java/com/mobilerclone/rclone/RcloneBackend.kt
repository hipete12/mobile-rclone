package com.mobilerclone.rclone

import com.mobilerclone.JobHold

class RcloneException(message: String) : Exception(message)

/**
 * High-level asynchronous interface to the embedded rclone core.
 * Abstracted as an interface so ViewModels, DocumentsProvider helpers, and
 * UI flows can be thoroughly unit-tested with custom mock endpoints and configs.
 */
interface RcloneBackend {
    suspend fun init(vaultPath: String, keypairSeedJson: String, defaultLocalRoot: String): InitResult
    suspend fun securityInfo(): SecuritySummary
    suspend fun supportedBackends(): List<BackendTemplate>
    suspend fun backendOptions(type: String, provider: String = ""): BackendSchema
    suspend fun validateRemote(type: String, params: Map<String, String>): ValidationResult

    suspend fun listRemotes(): List<RemoteInfo>
    suspend fun getRemoteConfig(name: String, redactSecrets: Boolean = true): Map<String, String>
    suspend fun saveRemote(
        name: String,
        type: String,
        params: Map<String, String>,
        obscureKeys: List<String> = emptyList()
    )
    suspend fun setupCrypt(request: CryptSetupRequest)
    suspend fun deleteRemote(name: String)
    suspend fun testRemote(name: String)

    /** Whether the folders at the top of a remote are buckets, where no file can be. */
    suspend fun topIsBuckets(name: String): Boolean = false

    suspend fun importConf(content: String, merge: Boolean): Int
    suspend fun exportConf(): String
    suspend fun exportPqVault(passphrase: String): String
    suspend fun importPqVault(passphrase: String, vaultB64: String, merge: Boolean): Int

    suspend fun list(remote: String, path: String): List<FileEntry>

    /**
     * All folders at and below [path] that have a file called [name], found without listing them one
     * by one. Null when the storage can't do that. [onSeen] gets how many folders it has told about so
     * far. Folders of the app itself are left out.
     */
    suspend fun findFolders(remote: String, path: String, name: String, onSeen: (Int) -> Unit = {}): List<String>? = null
    suspend fun stat(remote: String, path: String): FileEntry
    suspend fun readText(remote: String, path: String, maxBytes: Long = 4L * 1024 * 1024): String
    suspend fun writeText(remote: String, path: String, content: String)
    suspend fun mkdir(remote: String, path: String)
    suspend fun delete(remote: String, path: String, isDir: Boolean)
    suspend fun rename(remote: String, oldPath: String, newPath: String, isDir: Boolean)
    suspend fun copy(srcRemote: String, srcPath: String, dstRemote: String, dstPath: String, isDir: Boolean)
    suspend fun move(srcRemote: String, srcPath: String, dstRemote: String, dstPath: String, isDir: Boolean)
    suspend fun downloadLocal(remote: String, path: String, destLocalPath: String): Long
    suspend fun downloadLocalTracked(remote: String, path: String, destLocalPath: String): Long =
        downloadLocal(remote, path, destLocalPath)
    suspend fun downloadLocalTrackedWithId(
        remote: String,
        path: String,
        destLocalPath: String,
        transferId: String = "",
        hiddenFromList: Boolean = false
    ): Long = downloadLocalTracked(remote, path, destLocalPath)
    suspend fun uploadLocal(localPath: String, remote: String, path: String)
    suspend fun uploadLocalTracked(localPath: String, remote: String, path: String) =
        uploadLocal(localPath, remote, path)
    suspend fun uploadLocalTrackedWithId(
        localPath: String,
        remote: String,
        path: String,
        transferId: String = "",
        hiddenFromList: Boolean = false
    ) = uploadLocalTracked(localPath, remote, path)

    /** Uploads unless the remote already has the same file. Returns whether it was uploaded. */
    suspend fun uploadLocalIfDifferentWithId(
        localPath: String,
        remote: String,
        path: String,
        transferId: String = "",
        hiddenFromList: Boolean = false
    ): Boolean {
        uploadLocalTrackedWithId(localPath, remote, path, transferId, hiddenFromList)
        return true
    }

    suspend fun registerStream(remote: String, path: String): StreamRegistration
    suspend fun revokeStream(token: String)

    /** Whether a player still uses the stream. */
    suspend fun streamStatus(token: String): StreamStatus = StreamStatus(known = true)

    suspend fun openHandle(remote: String, path: String): HandleInfo
    fun readHandleBytesSync(handleId: Long, offset: Long, length: Int): ByteArray?
    suspend fun closeHandle(handleId: Long)

    suspend fun startTransfer(
        operation: String,
        srcRemote: String,
        srcPath: String,
        dstRemote: String,
        dstPath: String,
        isDir: Boolean
    ): TransferJob
    suspend fun getTransfer(id: String): TransferJob
    suspend fun listTransfers(): List<TransferJob>
    suspend fun cancelTransfer(id: String): Boolean
    suspend fun clearFinishedTransfers()

    /** Files beyond these limits wait. Applies to running transfers too. */
    suspend fun setTransferLimits(limits: TransferLimits) {}

    /**
     * Copies and moves of [startTransfer] wait while [hold] is not null, and go on afterwards. Uploads
     * and downloads of single files don't, because their callers wait for them.
     */
    suspend fun holdTransfers(hold: JobHold?) {}

    suspend fun generateSecret(bits: Int = 256): GeneratedSecret
    suspend fun estimateEntropy(password: String): EntropyEstimate

    suspend fun oauthStart(
        port: Int,
        authEndpoint: String,
        clientId: String,
        scope: String,
        extraParams: Map<String, String> = emptyMap()
    ): OAuthStartResult
    suspend fun oauthWait(timeoutSeconds: Int = 180): OAuthWaitResult
    suspend fun oauthClose()
}
