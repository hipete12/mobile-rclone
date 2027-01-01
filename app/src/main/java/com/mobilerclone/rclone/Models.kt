package com.mobilerclone.rclone

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable

@Serializable
data class SecuritySummary(
    @SerialName("vault_kem") val vaultKem: String = "",
    @SerialName("vault_aead") val vaultAead: String = "",
    @SerialName("export_kdf") val exportKdf: String = "",
    @SerialName("transport_tls") val transportTls: String = "",
    @SerialName("remote_crypt_cipher") val remoteCryptCipher: String = "",
    @SerialName("plaintext_on_disk") val plaintextOnDisk: Boolean = false
)

@Serializable
data class InitResult(
    @SerialName("keypair_seed_json") val keypairSeedJson: String,
    @SerialName("security") val security: SecuritySummary = SecuritySummary()
)

@Serializable
data class BackendFieldSpec(
    val key: String,
    val label: String,
    val required: Boolean = false,
    val secret: Boolean = false,
    val obscure: Boolean = false,
    @SerialName("default_value") val defaultValue: String = "",
    val placeholder: String = ""
)

@Serializable
data class BackendTemplate(
    val type: String,
    @SerialName("display_name") val displayName: String,
    val category: String,
    @SerialName("supports_oauth") val supportsOAuth: Boolean = false,
    val fields: List<BackendFieldSpec> = emptyList()
)

@Serializable
data class BackendOptionExample(
    val value: String,
    val help: String = ""
)

@Serializable
data class BackendOptionSpec(
    val name: String,
    val help: String = "",
    val type: String = "string",
    val default: String = "",
    val required: Boolean = false,
    @SerialName("is_password") val isPassword: Boolean = false,
    val sensitive: Boolean = false,
    val advanced: Boolean = false,
    val exclusive: Boolean = false,
    val provider: String = "",
    val examples: List<BackendOptionExample> = emptyList()
)

@Serializable
data class BackendSchema(
    val type: String,
    val description: String = "",
    val provider: String = "",
    @SerialName("provider_key") val providerKey: String = "",
    @SerialName("basic_options") val basicOptions: List<BackendOptionSpec> = emptyList(),
    @SerialName("advanced_options") val advancedOptions: List<BackendOptionSpec> = emptyList()
) {
    val allOptions: List<BackendOptionSpec> get() = basicOptions + advancedOptions
}

@Serializable
data class ValidationResult(
    val valid: Boolean = true,
    @SerialName("unknown_keys") val unknownKeys: List<String> = emptyList(),
    @SerialName("field_errors") val fieldErrors: Map<String, String> = emptyMap(),
    val warnings: List<String> = emptyList(),
    @SerialName("obscure_keys") val obscureKeys: List<String> = emptyList()
)

@Serializable
data class RemoteInfo(
    val name: String,
    val type: String,
    @SerialName("target_remote") val targetRemote: String = "",
    val endpoint: String = "",
    @SerialName("is_default_local") val isDefaultLocal: Boolean = false,
    @SerialName("is_crypt") val isCrypt: Boolean = false,
    @SerialName("supports_oauth") val supportsOAuth: Boolean = false,
    @SerialName("has_custom_endpoint") val hasCustomEndpoint: Boolean = false,
    /** The files are on this device, also when an alias or crypt remote leads there. */
    @SerialName("is_local_storage") val isLocalStorage: Boolean = false
)

@Serializable
data class FileEntry(
    val name: String,
    val path: String,
    val size: Long = 0,
    @SerialName("mime_type") val mimeType: String = "application/octet-stream",
    @SerialName("mod_time_millis") val modTimeMillis: Long = 0,
    @SerialName("is_dir") val isDir: Boolean = false
)

/** How many files are uploaded and downloaded at the same time, over all transfers. */
data class TransferLimits(val uploads: Int = DEFAULT, val downloads: Int = DEFAULT) {
    fun normalized() = TransferLimits(uploads.coerceIn(1, MAX), downloads.coerceIn(1, MAX))

    companion object {
        const val DEFAULT = 4

        /** The end of the slider. Larger numbers can be typed. */
        const val SLIDER_MAX = 64
        const val MAX = 1000
    }
}

/** Answer to an upload that skips files which are the same on the remote. */
@Serializable
data class UploadResult(val uploaded: Boolean = true)

@Serializable
data class CryptSetupRequest(
    val name: String,
    @SerialName("target_remote") val targetRemote: String,
    val password: String,
    val salt: String = "",
    @SerialName("filename_encryption") val filenameEncryption: String = "standard",
    @SerialName("directory_name_encryption") val directoryNameEncryption: Boolean = true,
    @SerialName("filename_encoding") val filenameEncoding: String = ""
)

@Serializable
data class StreamRegistration(
    val token: String,
    val url: String,
    @SerialName("mime_type") val mimeType: String,
    val size: Long,
    @SerialName("file_name") val fileName: String
)

@Serializable
data class StreamStatus(
    /** False once the stream was stopped. */
    val known: Boolean = false,
    @SerialName("active_requests") val activeRequests: Int = 0,
    /** No player seems to use the stream any more. */
    val ended: Boolean = false,
    /** Parts that can be played without waiting, as start and end (exclusive) in bytes. */
    val loaded: List<List<Long>> = emptyList(),
    val size: Long = 0
)

/** How far a search for folders is. */
@Serializable
data class FolderSearchStatus(
    @SerialName("folders_seen") val foldersSeen: Int = 0,
    val done: Boolean = false,
    val folders: List<String> = emptyList()
)

@Serializable
data class HandleInfo(
    @SerialName("handle_id") val handleId: Long,
    val size: Long,
    @SerialName("mime_type") val mimeType: String,
    @SerialName("file_name") val fileName: String
)

@Serializable
data class TransferJob(
    val id: String,
    val operation: String,
    @SerialName("src_remote") val srcRemote: String,
    @SerialName("src_path") val srcPath: String,
    @SerialName("dst_remote") val dstRemote: String,
    @SerialName("dst_path") val dstPath: String,
    @SerialName("is_dir") val isDir: Boolean = false,
    val status: String,
    @SerialName("total_bytes") val totalBytes: Long = 0,
    @SerialName("transferred_bytes") val transferredBytes: Long = 0,
    @SerialName("speed_bytes_per_sec") val speedBytesPerSec: Double = 0.0,
    @SerialName("started_at_millis") val startedAtMillis: Long = 0,
    @SerialName("finished_at_millis") val finishedAtMillis: Long = 0,
    val error: String = ""
) {
    val isUnfinished: Boolean get() = status == "running" || status == "pending"

    val progressFraction: Float?
        get() = if (totalBytes > 0L) {
            (transferredBytes.toFloat() / totalBytes.toFloat()).coerceIn(0f, 1f)
        } else {
            null
        }

    val etaSeconds: Long?
        get() = if (status == "running" && totalBytes > transferredBytes && speedBytesPerSec > 1.0) {
            ((totalBytes - transferredBytes) / speedBytesPerSec).toLong().coerceAtLeast(1L)
        } else {
            null
        }
}

@Serializable
data class GeneratedSecret(
    val secret: String,
    val bits: Int,
    @SerialName("entropy_bits") val entropyBits: Double
)

@Serializable
data class EntropyEstimate(
    @SerialName("classical_bits") val classicalBits: Double,
    @SerialName("pq_bits") val pqBits: Double
)

@Serializable
data class OAuthStartResult(
    @SerialName("auth_url") val authUrl: String,
    @SerialName("redirect_uri") val redirectUri: String,
    val state: String
)

@Serializable
data class OAuthWaitResult(
    val code: String = "",
    val state: String = "",
    val error: String = "",
    @SerialName("error_description") val errorDescription: String = ""
)

enum class ClipboardMode { COPY, CUT }

data class ClipboardEntry(
    val remote: String,
    val entry: FileEntry
)

data class ClipboardState(
    val mode: ClipboardMode,
    val items: List<ClipboardEntry>
)

enum class OpenStrategy {
    IN_APP_TEXT_EDITOR,
    HTTP_STREAM,
    PROXY_CONTENT_URI,
    DOWNLOAD_CACHE
}
