package com.mobilerclone.ui.remotes

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Lan
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.Storage
import androidx.compose.material.icons.outlined.VpnKey
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.vector.ImageVector
import com.mobilerclone.rclone.BackendOptionExample
import com.mobilerclone.rclone.BackendOptionSpec
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.IconSpec
import com.mobilerclone.ui.components.remoteIcon

/** What people call a backend type. */
internal fun typeName(type: String): String = when (type) {
    "s3" -> "S3-compatible"
    "webdav" -> "WebDAV"
    "sftp" -> "SFTP"
    "ftp" -> "FTP"
    "smb" -> "SMB network share"
    "http" -> "HTTP"
    "drive" -> "Google Drive"
    "onedrive" -> "OneDrive"
    "dropbox" -> "Dropbox"
    "b2" -> "Backblaze B2"
    "crypt" -> "Encrypted"
    "alias" -> "Alias"
    "local" -> "Local folder"
    "memory" -> "In-memory"
    "" -> "Unknown type"
    else -> type
}

internal fun typeGlyph(type: String): ImageVector = when (type) {
    "s3", "b2" -> Icons.Outlined.Storage
    "webdav", "http", "ftp" -> Icons.Outlined.Language
    "sftp" -> Icons.Outlined.VpnKey
    "smb" -> Icons.Outlined.Lan
    "alias", "local" -> Icons.Outlined.Folder
    "crypt" -> AppIcons.Crypt
    else -> AppIcons.Remote
}

/** [remoteIcon] with a glyph for the type of a cloud remote. */
@Composable
internal fun remoteTypeIcon(remote: RemoteInfo): IconSpec {
    val spec = remoteIcon(remote)
    return if (remote.isCrypt || remote.isDefaultLocal) spec else spec.copy(icon = typeGlyph(remote.type))
}

/** "WebDAV · cloud.example.com/…": the type, then where the remote points to. */
internal fun remoteSummary(remote: RemoteInfo): String {
    val kind = if (remote.isDefaultLocal) "This device" else typeName(remote.type)
    val place = remote.targetRemote.ifBlank { remote.endpoint }.removePrefix("https://").trimEnd('/')
    return if (place.isEmpty()) kind else "$kind · $place"
}

/** The remote that an encrypted [remote] stores its files in, if it is not among [knownNames] (lower case). */
internal fun missingBaseRemote(remote: RemoteInfo, knownNames: Set<String>): String? {
    if (!remote.isCrypt || ':' !in remote.targetRemote) return null
    val base = remote.targetRemote.substringBefore(':').trim()
    return base.takeIf { it.isNotEmpty() && !it.startsWith("/") && it.lowercase() !in knownNames }
}

private val fixedLabels = mapOf(
    "pass" to "Password",
    "user" to "Username",
    "url" to "Address (URL)",
    "env_auth" to "Use credentials from the environment",
    "acl" to "Access control (ACL)",
    "key_file" to "Private key file",
    "key_pem" to "Private key (PEM)",
    "key_file_pass" to "Private key passphrase",
    "service_account_file" to "Service account file"
)

private val words = mapOf(
    "id" to "ID", "ids" to "IDs", "url" to "URL", "acl" to "ACL", "api" to "API", "arn" to "ARN", "aws" to "AWS",
    "sts" to "STS", "sse" to "SSE", "kms" to "KMS", "md5" to "MD5", "sha1" to "SHA-1", "http" to "HTTP",
    "http2" to "HTTP/2", "tls" to "TLS", "ssh" to "SSH", "sftp" to "SFTP", "ip" to "IP", "cpu" to "CPU",
    "v2" to "V2", "v4" to "V4", "oauth" to "OAuth", "mtime" to "modification time", "dir" to "folder",
    "auth" to "authentication", "config" to "configuration"
)

/** Readable label for a raw rclone option key: `access_key_id` becomes "Access key ID". */
internal fun optionLabel(key: String): String =
    fixedLabels[key] ?: key.split('_').filter { it.isNotEmpty() }
        .joinToString(" ") { words[it] ?: it }
        .replaceFirstChar { it.uppercase() }
        .ifEmpty { key }

/** "Object Storage" becomes "Object storage"; words with inner capitals stay. */
internal fun sentenceCase(text: String): String =
    Regex("(?<=[ -])\\p{Lu}(?=\\p{Ll})").replace(text) { it.value.lowercase() }

/** Placeholder for an empty option: its default, or how a value looks when that isn't obvious. */
internal fun optionHint(option: BackendOptionSpec): String = when {
    option.default.isNotBlank() -> "Default: ${option.default}"
    else -> when (option.type) {
        "string", "", "bool" -> ""
        "int", "int64", "uint", "uint32" -> "Number"
        "SizeSuffix" -> "Size, for example 64M"
        "Duration" -> "Duration, for example 1m30s"
        "CommaSepList" -> "Values separated by commas"
        "SpaceSepList" -> "Values separated by spaces"
        else -> option.type
    }
}

/** The first paragraph of an rclone help text as one flowing sentence or two. */
internal fun firstParagraph(help: String): String =
    help.trim().split(Regex("\\n\\s*\\n")).first().lines().joinToString(" ") { it.trim() }

/** Cuts a long text after a word, so that it stays a line or two of help. */
internal fun shorten(text: String, max: Int = 120): String =
    if (text.length <= max) text else text.take(max).substringBeforeLast(' ').trimEnd(',', '.', ' ') + "…"

internal fun exampleName(example: BackendOptionExample): String =
    example.value.ifBlank { if (example.help.isBlank()) "None" else firstParagraph(example.help) }

internal fun exampleDetail(example: BackendOptionExample): String? =
    firstParagraph(example.help).takeIf { it.isNotEmpty() && example.value.isNotBlank() && it.trimEnd('.') != example.value }
