package com.mobilerclone.rclone

import com.mobilerclone.JobHold
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.add
import kotlinx.serialization.json.boolean
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.decodeFromJsonElement
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import kotlinx.serialization.json.putJsonObject

@Serializable
private data class RpcEnvelope(
    val ok: Boolean,
    val data: JsonElement? = null,
    val error: String? = null
)

class NativeRcloneBackend : RcloneBackend {
    private val json = Json {
        ignoreUnknownKeys = true
        encodeDefaults = true
    }

    private val started = StartedCalls(::callNative)

    private fun callNative(method: String, payload: String): String {
        RcloneNative.ensureLoaded()
        return RcloneNative.callJson(method, payload)
    }

    private suspend inline fun <reified T> call(method: String, payload: JsonObject = JsonObject(emptyMap())): T {
        val raw = withContext(Dispatchers.IO) { callNative(method, json.encodeToString(payload)) }
        return json.decodeFromJsonElement(open(method, raw) ?: throw RcloneException("Missing response data in $method"))
    }

    private suspend fun callRaw(method: String, payload: JsonObject = JsonObject(emptyMap())): JsonElement {
        val raw = withContext(Dispatchers.IO) { callNative(method, json.encodeToString(payload)) }
        return open(method, raw) ?: JsonObject(emptyMap())
    }

    /** For calls that last as long as a file transfer. */
    private suspend fun callLong(method: String, payload: JsonObject): JsonElement {
        val raw = started.call(method, json.encodeToString(payload))
        return open(method, raw) ?: JsonObject(emptyMap())
    }

    private fun open(method: String, raw: String): JsonElement? {
        val env = json.decodeFromString<RpcEnvelope>(raw)
        if (!env.ok) throw RcloneException(env.error ?: "Unknown error in $method")
        return env.data
    }

    override suspend fun init(vaultPath: String, keypairSeedJson: String, defaultLocalRoot: String): InitResult =
        call(
            "init",
            buildJsonObject {
                put("vault_path", vaultPath)
                put("keypair_seed_json", keypairSeedJson)
                put("default_local_root", defaultLocalRoot)
            }
        )

    override suspend fun securityInfo(): SecuritySummary = call("security_info")

    override suspend fun supportedBackends(): List<BackendTemplate> = call("supported_backends")

    override suspend fun backendOptions(type: String, provider: String): BackendSchema =
        call(
            "backend_options",
            buildJsonObject {
                put("type", type)
                put("provider", provider)
            }
        )

    override suspend fun validateRemote(type: String, params: Map<String, String>): ValidationResult =
        call(
            "validate_remote",
            buildJsonObject {
                put("type", type)
                putJsonObject("params") {
                    params.forEach { (k, v) -> put(k, v) }
                }
            }
        )

    override suspend fun listRemotes(): List<RemoteInfo> = call("list_remotes")

    override suspend fun getRemoteConfig(name: String, redactSecrets: Boolean): Map<String, String> =
        call(
            "get_remote_config",
            buildJsonObject {
                put("name", name)
                put("redact_secrets", redactSecrets)
            }
        )

    override suspend fun saveRemote(
        name: String,
        type: String,
        params: Map<String, String>,
        obscureKeys: List<String>
    ) {
        callRaw(
            "save_remote",
            buildJsonObject {
                put("name", name)
                put("type", type)
                putJsonObject("params") {
                    params.forEach { (k, v) -> put(k, v) }
                }
                putJsonArray("obscure_keys") {
                    obscureKeys.forEach { add(JsonPrimitive(it)) }
                }
            }
        )
    }

    override suspend fun setupCrypt(request: CryptSetupRequest) {
        val obj = json.encodeToJsonElement(CryptSetupRequest.serializer(), request).jsonObject
        callRaw("setup_crypt", obj)
    }

    override suspend fun deleteRemote(name: String) {
        callRaw("delete_remote", buildJsonObject { put("name", name) })
    }

    override suspend fun testRemote(name: String) {
        callRaw("test_remote", buildJsonObject { put("name", name) })
    }

    override suspend fun importConf(content: String, merge: Boolean): Int {
        val el = callRaw(
            "import_conf",
            buildJsonObject {
                put("content", content)
                put("merge", merge)
            }
        )
        return el.jsonObject["imported_count"]?.jsonPrimitive?.int ?: 0
    }

    override suspend fun exportConf(): String {
        val el = callRaw("export_conf")
        return el.jsonObject["content"]?.jsonPrimitive?.content ?: ""
    }

    override suspend fun exportPqVault(passphrase: String): String {
        val el = callRaw("export_pq_vault", buildJsonObject { put("passphrase", passphrase) })
        return el.jsonObject["vault_b64"]?.jsonPrimitive?.content ?: ""
    }

    override suspend fun importPqVault(passphrase: String, vaultB64: String, merge: Boolean): Int {
        val el = callRaw(
            "import_pq_vault",
            buildJsonObject {
                put("passphrase", passphrase)
                put("vault_b64", vaultB64)
                put("merge", merge)
            }
        )
        return el.jsonObject["imported_count"]?.jsonPrimitive?.int ?: 0
    }

    override suspend fun list(remote: String, path: String): List<FileEntry> =
        call(
            "list",
            buildJsonObject {
                put("remote", remote)
                put("path", path)
            }
        )

    override suspend fun topIsBuckets(name: String): Boolean =
        call<Map<String, Boolean>>("top_is_buckets", buildJsonObject { put("name", name) })["buckets"] == true

    override suspend fun findFolders(remote: String, path: String, name: String, onSeen: (Int) -> Unit): List<String>? {
        val started: Map<String, String> = call(
            "find_folders",
            buildJsonObject {
                put("remote", remote)
                put("path", path)
                put("name", name)
                putJsonArray("skip") { RcloneConfigHelper.run { listOf(MEDIA_CACHE_DIR_NAME, APP_DIR_NAME) }.forEach { add(it) } }
            }
        )
        val id = started["id"].orEmpty().ifEmpty { return null }
        // The core ends a search by itself when it isn't asked for any more.
        while (true) {
            val status: FolderSearchStatus = call("found_folders", buildJsonObject { put("id", id) })
            onSeen(status.foldersSeen)
            if (status.done) return status.folders
            delay(200)
        }
    }

    override suspend fun stat(remote: String, path: String): FileEntry =
        call(
            "stat",
            buildJsonObject {
                put("remote", remote)
                put("path", path)
            }
        )

    override suspend fun readText(remote: String, path: String, maxBytes: Long): String {
        val el = callRaw(
            "read_text",
            buildJsonObject {
                put("remote", remote)
                put("path", path)
                put("max_bytes", maxBytes)
            }
        )
        return el.jsonObject["content"]?.jsonPrimitive?.content ?: ""
    }

    override suspend fun writeText(remote: String, path: String, content: String) {
        callRaw(
            "write_text",
            buildJsonObject {
                put("remote", remote)
                put("path", path)
                put("content", content)
            }
        )
    }

    override suspend fun mkdir(remote: String, path: String) {
        callRaw(
            "mkdir",
            buildJsonObject {
                put("remote", remote)
                put("path", path)
            }
        )
    }

    override suspend fun delete(remote: String, path: String, isDir: Boolean) {
        callRaw(
            "delete",
            buildJsonObject {
                put("remote", remote)
                put("path", path)
                put("is_dir", isDir)
            }
        )
    }

    override suspend fun rename(remote: String, oldPath: String, newPath: String, isDir: Boolean) {
        callRaw(
            "rename",
            buildJsonObject {
                put("remote", remote)
                put("old_path", oldPath)
                put("new_path", newPath)
                put("is_dir", isDir)
            }
        )
    }

    override suspend fun copy(srcRemote: String, srcPath: String, dstRemote: String, dstPath: String, isDir: Boolean) {
        callRaw(
            "copy",
            buildJsonObject {
                put("src_remote", srcRemote)
                put("src_path", srcPath)
                put("dst_remote", dstRemote)
                put("dst_path", dstPath)
                put("is_dir", isDir)
            }
        )
    }

    override suspend fun move(srcRemote: String, srcPath: String, dstRemote: String, dstPath: String, isDir: Boolean) {
        callRaw(
            "move",
            buildJsonObject {
                put("src_remote", srcRemote)
                put("src_path", srcPath)
                put("dst_remote", dstRemote)
                put("dst_path", dstPath)
                put("is_dir", isDir)
            }
        )
    }

    override suspend fun downloadLocal(remote: String, path: String, destLocalPath: String): Long =
        downloadLocalInternal(remote, path, destLocalPath, trackTransfer = false)

    override suspend fun downloadLocalTracked(remote: String, path: String, destLocalPath: String): Long =
        downloadLocalInternal(remote, path, destLocalPath, trackTransfer = true)

    override suspend fun downloadLocalTrackedWithId(
        remote: String,
        path: String,
        destLocalPath: String,
        transferId: String,
        hiddenFromList: Boolean
    ): Long = downloadLocalInternal(
        remote = remote,
        path = path,
        destLocalPath = destLocalPath,
        trackTransfer = true,
        transferId = transferId,
        hiddenFromList = hiddenFromList
    )

    private suspend fun downloadLocalInternal(
        remote: String,
        path: String,
        destLocalPath: String,
        trackTransfer: Boolean,
        transferId: String = "",
        hiddenFromList: Boolean = false
    ): Long {
        val el = callLong(
            "download_local",
            buildJsonObject {
                put("remote", remote)
                put("path", path)
                put("dest_local_path", destLocalPath)
                if (trackTransfer) put("track_transfer", true)
                if (transferId.isNotBlank()) put("transfer_id", transferId)
                if (hiddenFromList) put("hidden_from_list", true)
            }
        )
        return el.jsonObject["bytes"]?.jsonPrimitive?.long ?: 0L
    }

    override suspend fun uploadLocal(localPath: String, remote: String, path: String) =
        uploadLocalInternal(localPath, remote, path, trackTransfer = false)

    override suspend fun uploadLocalTracked(localPath: String, remote: String, path: String) =
        uploadLocalInternal(localPath, remote, path, trackTransfer = true)

    override suspend fun uploadLocalTrackedWithId(
        localPath: String,
        remote: String,
        path: String,
        transferId: String,
        hiddenFromList: Boolean
    ) = uploadLocalInternal(
        localPath = localPath,
        remote = remote,
        path = path,
        trackTransfer = true,
        transferId = transferId,
        hiddenFromList = hiddenFromList
    )

    override suspend fun uploadLocalIfDifferentWithId(
        localPath: String,
        remote: String,
        path: String,
        transferId: String,
        hiddenFromList: Boolean
    ): Boolean = callLong(
        "upload_local",
        buildJsonObject {
            put("local_path", localPath)
            put("remote", remote)
            put("path", path)
            put("track_transfer", true)
            put("only_if_different", true)
            if (transferId.isNotBlank()) put("transfer_id", transferId)
            if (hiddenFromList) put("hidden_from_list", true)
        }
    ).let { json.decodeFromJsonElement<UploadResult>(it) }.uploaded

    private suspend fun uploadLocalInternal(
        localPath: String,
        remote: String,
        path: String,
        trackTransfer: Boolean,
        transferId: String = "",
        hiddenFromList: Boolean = false
    ) {
        callLong(
            "upload_local",
            buildJsonObject {
                put("local_path", localPath)
                put("remote", remote)
                put("path", path)
                if (trackTransfer) put("track_transfer", true)
                if (transferId.isNotBlank()) put("transfer_id", transferId)
                if (hiddenFromList) put("hidden_from_list", true)
            }
        )
    }

    override suspend fun registerStream(remote: String, path: String): StreamRegistration =
        call(
            "register_stream",
            buildJsonObject {
                put("remote", remote)
                put("path", path)
            }
        )

    override suspend fun revokeStream(token: String) {
        callRaw("revoke_stream", buildJsonObject { put("token", token) })
    }

    override suspend fun streamStatus(token: String): StreamStatus =
        call("stream_status", buildJsonObject { put("token", token) })

    override suspend fun openHandle(remote: String, path: String): HandleInfo =
        call(
            "open_handle",
            buildJsonObject {
                put("remote", remote)
                put("path", path)
            }
        )

    override fun readHandleBytesSync(handleId: Long, offset: Long, length: Int): ByteArray? {
        RcloneNative.ensureLoaded()
        return RcloneNative.readHandleBytes(handleId, offset, length)
    }

    override suspend fun closeHandle(handleId: Long) {
        callRaw("close_handle", buildJsonObject { put("handle_id", handleId) })
    }

    override suspend fun startTransfer(
        operation: String,
        srcRemote: String,
        srcPath: String,
        dstRemote: String,
        dstPath: String,
        isDir: Boolean
    ): TransferJob =
        call(
            "start_transfer",
            buildJsonObject {
                put("operation", operation)
                put("src_remote", srcRemote)
                put("src_path", srcPath)
                put("dst_remote", dstRemote)
                put("dst_path", dstPath)
                put("is_dir", isDir)
            }
        )

    override suspend fun getTransfer(id: String): TransferJob =
        call("get_transfer", buildJsonObject { put("id", id) })

    override suspend fun listTransfers(): List<TransferJob> = call("list_transfers")

    override suspend fun cancelTransfer(id: String): Boolean {
        val el = callRaw("cancel_transfer", buildJsonObject { put("id", id) })
        return el.jsonObject["cancelled"]?.jsonPrimitive?.boolean ?: false
    }

    override suspend fun clearFinishedTransfers() {
        callRaw("clear_finished_transfers")
    }

    override suspend fun holdTransfers(hold: JobHold?) {
        val scope = when (hold) {
            JobHold.SUSPENDED -> "all"
            JobHold.MOBILE_DATA -> "online"
            null -> "none"
        }
        callRaw("hold_transfers", buildJsonObject { put("scope", scope) })
    }

    override suspend fun setTransferLimits(limits: TransferLimits) {
        callRaw(
            "set_transfer_limits",
            buildJsonObject {
                put("uploads", limits.uploads)
                put("downloads", limits.downloads)
            }
        )
    }

    override suspend fun generateSecret(bits: Int): GeneratedSecret =
        call("generate_secret", buildJsonObject { put("bits", bits) })

    override suspend fun estimateEntropy(password: String): EntropyEstimate =
        call("estimate_entropy", buildJsonObject { put("password", password) })

    override suspend fun oauthStart(
        port: Int,
        authEndpoint: String,
        clientId: String,
        scope: String,
        extraParams: Map<String, String>
    ): OAuthStartResult =
        call(
            "oauth_start",
            buildJsonObject {
                put("port", port)
                put("auth_endpoint", authEndpoint)
                put("client_id", clientId)
                put("scope", scope)
                putJsonObject("extra_params") {
                    extraParams.forEach { (k, v) -> put(k, v) }
                }
            }
        )

    override suspend fun oauthWait(timeoutSeconds: Int): OAuthWaitResult =
        call("oauth_wait", buildJsonObject { put("timeout_seconds", timeoutSeconds) })

    override suspend fun oauthClose() {
        callRaw("oauth_close")
    }
}
