package com.mobilerclone.rclone

import com.mobilerclone.tags.isTagsFile
import java.net.URI
import kotlin.math.ln
import kotlin.math.pow

data class ParsedConfSection(
    val name: String,
    val type: String,
    val endpoint: String,
    val keyCount: Int
)

object RcloneConfigHelper {
    private val validNameRegex = Regex("^[A-Za-z0-9][A-Za-z0-9._-]{0,63}$")

    private val textExtensions = setOf(
        "txt", "md", "markdown", "json", "yaml", "yml", "toml", "ini", "conf", "cfg",
        "log", "csv", "xml", "html", "htm", "css", "js", "ts", "kt", "kts", "java",
        "go", "rs", "py", "sh", "bash", "c", "h", "cpp", "hpp", "sql", "env", "properties"
    )

    private val streamMediaMimePrefixes = listOf("video/", "audio/")

    private val imageExtensions = setOf(
        "jpg", "jpeg", "png", "webp", "gif", "bmp", "heic", "heif", "avif", "tif", "tiff"
    )

    private val videoExtensions = setOf(
        "mp4", "m4v", "mkv", "webm", "mov", "avi", "3gp", "ts", "mts", "m2ts", "flv", "wmv"
    )

    private val proxyFriendlyMimeTypes = setOf(
        "application/pdf"
    )

    private val unsafeCharacters = Regex("[^A-Za-z0-9._-]")

    const val MEDIA_CACHE_DIR_NAME = ".img"

    /** Folder at the top of a remote for what the devices tell each other. */
    const val APP_DIR_NAME = ".mobile-rclone"
    const val MEDIA_CACHE_MANIFEST_NAME = ".manifest.json"

    fun isValidRemoteName(name: String): Boolean = validNameRegex.matches(name.trim())

    fun validateEndpointUrl(rawUrl: String): String? {
        val trimmed = rawUrl.trim()
        if (trimmed.isEmpty()) return null
        return try {
            val uri = URI(trimmed)
            val scheme = uri.scheme?.lowercase()
            if (scheme != "http" && scheme != "https") {
                "Endpoint URL must start with http:// or https://"
            } else if (uri.host.isNullOrBlank()) {
                "Endpoint URL must include a host"
            } else {
                null
            }
        } catch (_: Exception) {
            "Malformed endpoint URL"
        }
    }

    private fun stripInvisible(s: String): String =
        s.filterNot { it == '\uFEFF' || it == '\u200B' || it == '\u200C' || it == '\u200D' || it == '\u2060' }

    /**
     * Parses a standard rclone.conf INI string to preview remote sections prior to import.
     */
    fun previewRcloneConf(confText: String): List<ParsedConfSection> {
        val sections = mutableListOf<ParsedConfSection>()
        var currentName: String? = null
        val currentMap = linkedMapOf<String, String>()

        fun flush() {
            val name = currentName ?: return
            if (currentMap.isNotEmpty()) {
                val type = currentMap["type"].orEmpty()
                val endpoint = currentMap["endpoint"]
                    ?: currentMap["url"]
                    ?: currentMap["host"]
                    ?: currentMap["remote"].orEmpty()
                sections += ParsedConfSection(
                    name = name,
                    type = type,
                    endpoint = endpoint,
                    keyCount = currentMap.size
                )
            }
            currentMap.clear()
        }

        confText.lineSequence().forEach { rawLine ->
            val line = stripInvisible(rawLine).trim()
            if (line.isEmpty() || line.startsWith("#") || line.startsWith(";")) return@forEach
            if (line.startsWith("[")) {
                val closeIdx = line.indexOf(']')
                if (closeIdx > 1) {
                    flush()
                    currentName = stripInvisible(line.substring(1, closeIdx)).trim()
                }
            } else if (currentName != null) {
                val eq = line.indexOf('=')
                if (eq > 0) {
                    val key = stripInvisible(line.substring(0, eq)).trim().lowercase()
                    val value = line.substring(eq + 1).trim()
                    if (key.isNotEmpty()) currentMap[key] = value
                }
            }
        }
        flush()
        return sections
    }

    fun isImageEntry(entry: FileEntry): Boolean {
        if (entry.isDir) return false
        val ext = entry.name.substringAfterLast('.', "").lowercase()
        val mime = entry.mimeType.lowercase()
        return mime.startsWith("image/") || ext in imageExtensions
    }

    fun isVideoEntry(entry: FileEntry): Boolean {
        if (entry.isDir) return false
        val ext = entry.name.substringAfterLast('.', "").lowercase()
        val mime = entry.mimeType.lowercase()
        return mime.startsWith("video/") || ext in videoExtensions
    }

    fun isCacheableMediaEntry(entry: FileEntry): Boolean =
        isImageEntry(entry) || isVideoEntry(entry)

    fun isHiddenMediaCacheFolder(entry: FileEntry): Boolean =
        entry.isDir && entry.name == MEDIA_CACHE_DIR_NAME

    /** Folders and files of this app that are not shown between the user's own ones. */
    fun isHiddenAppEntry(entry: FileEntry): Boolean =
        isHiddenMediaCacheFolder(entry) || (entry.isDir && entry.name == APP_DIR_NAME) || isTagsFile(entry)

    /**
     * Returns true if any segment of [path] is `.img`, preventing infinite `.img/.img` recursion.
     */
    fun isInsideMediaCachePath(path: String): Boolean {
        val clean = path.trim('/')
        if (clean.isEmpty()) return false
        return clean.split('/').any { it == MEDIA_CACHE_DIR_NAME }
    }

    const val MAX_BG_CRAWL_DEPTH = 6

    private val ignoredBgDirs = setOf(
        "android",
        "node_modules",
        "\$recycle.bin",
        "system volume information",
        "lost+found",
        "__pycache__"
    )

    fun shouldBackgroundCrawlDir(entry: FileEntry, depth: Int): Boolean {
        if (!entry.isDir || depth > MAX_BG_CRAWL_DEPTH) return false
        val name = entry.name.trim()
        if (name.isEmpty() || name.startsWith('.') || isInsideMediaCachePath(entry.path)) return false
        return name.lowercase() !in ignoredBgDirs
    }

    fun mediaCacheDirPath(folderPath: String): String =
        joinPath(folderPath, MEDIA_CACHE_DIR_NAME)

    fun chooseOpenStrategy(entry: FileEntry): OpenStrategy {
        val ext = entry.name.substringAfterLast('.', "").lowercase()
        val mime = entry.mimeType.lowercase()

        if (mime.startsWith("text/") || ext in textExtensions) {
            return OpenStrategy.IN_APP_TEXT_EDITOR
        }
        if (streamMediaMimePrefixes.any { mime.startsWith(it) }) {
            return OpenStrategy.HTTP_STREAM
        }
        // Images are downloaded to local cache and opened via FileProvider so Gallery apps
        // (Samsung Gallery, Google Photos, etc.) get reliable mmap/EXIF/multi-FD access even on crypt remotes.
        if (isImageEntry(entry)) {
            return OpenStrategy.DOWNLOAD_CACHE
        }
        if (mime in proxyFriendlyMimeTypes) {
            return OpenStrategy.PROXY_CONTENT_URI
        }
        return OpenStrategy.DOWNLOAD_CACHE
    }

    fun cacheKeyFileName(remote: String, entry: FileEntry): String {
        val keyHash = "${remote}:${entry.path}:${entry.modTimeMillis}:${entry.size}".hashCode().toUInt().toString(16)
        val safeName = entry.name.replace(unsafeCharacters, "_").takeLast(120)
        return "${keyHash}_$safeName"
    }

    fun thumbnailCacheKey(remote: String, entry: FileEntry, targetPx: Int): String {
        val raw = "${remote}|${entry.path}|${entry.modTimeMillis}|${entry.size}|$targetPx"
        val digest = java.security.MessageDigest.getInstance("SHA-256").digest(raw.toByteArray(Charsets.UTF_8))
        return digest.take(16).joinToString("") { "%02x".format(it) }
    }

    fun joinPath(parent: String, childName: String): String {
        val p = parent.trim('/')
        val c = childName.trim('/')
        return when {
            p.isEmpty() -> c
            c.isEmpty() -> p
            else -> "$p/$c"
        }
    }

    /** A name that every storage of a phone takes. Shared storage refuses the characters that Windows refuses. */
    fun localFileName(name: String): String =
        name.map { if (it < ' ' || it in "\\/:*?\"<>|") '_' else it }.joinToString("")
            .let { if (it.isBlank() || it == "." || it == "..") "_" else it }

    /** [name], or the first free one of "name (1).txt", "name (2).txt" and so on. */
    fun freeName(name: String, taken: Set<String>): String = freeName(name) { it in taken }

    fun freeName(name: String, isTaken: (String) -> Boolean): String {
        if (!isTaken(name)) return name
        val dot = name.lastIndexOf('.').takeIf { it > 0 } ?: name.length
        return generateSequence(1) { it + 1 }
            .map { "${name.substring(0, dot)} ($it)${name.substring(dot)}" }
            .first { !isTaken(it) }
    }

    fun parentPath(path: String): String {
        val clean = path.trim('/')
        if (clean.isEmpty() || !clean.contains('/')) return ""
        return clean.substringBeforeLast('/')
    }

    fun breadcrumbs(remote: String, path: String): List<Pair<String, String>> {
        val result = mutableListOf(remote to "")
        val clean = path.trim('/')
        if (clean.isEmpty()) return result
        val acc = StringBuilder()
        clean.split('/').filter { it.isNotEmpty() }.forEach { seg ->
            if (acc.isNotEmpty()) acc.append('/')
            acc.append(seg)
            result += seg to acc.toString()
        }
        return result
    }

    fun formatBytes(bytes: Long): String {
        if (bytes < 0) return "—"
        if (bytes < 1024) return "$bytes B"
        val units = arrayOf("B", "KB", "MB", "GB", "TB")
        val exp = (ln(bytes.toDouble()) / ln(1024.0)).toInt().coerceIn(1, units.lastIndex)
        val value = bytes / 1024.0.pow(exp.toDouble())
        return String.format(java.util.Locale.US, "%.1f %s", value, units[exp])
    }

    fun formatSpeed(bytesPerSec: Double): String {
        if (!bytesPerSec.isFinite() || bytesPerSec <= 0.0) return ""
        return "${formatBytes(bytesPerSec.toLong())}/s"
    }

    fun formatDuration(seconds: Long): String {
        if (seconds <= 0L) return "<1s"
        val h = seconds / 3600
        val m = (seconds % 3600) / 60
        val s = seconds % 60
        return when {
            h > 0 -> "${h}h ${m}m"
            m > 0 -> "${m}m ${s}s"
            else -> "${s}s"
        }
    }

    /**
     * Encodes/decodes Android DocumentsProvider document IDs cleanly as "remote::relPath".
     */
    fun encodeDocumentId(remote: String, relPath: String): String {
        val clean = relPath.trim('/')
        return "$remote::$clean"
    }

    fun decodeDocumentId(documentId: String): Pair<String, String> {
        val idx = documentId.indexOf("::")
        if (idx <= 0) {
            return documentId.trimEnd(':') to ""
        }
        val remote = documentId.substring(0, idx)
        val relPath = documentId.substring(idx + 2).trim('/')
        // Another app can send any text. An app that may use one folder must not get out of it.
        require(relPath.split('/').none { it == "." || it == ".." }) { "Invalid document" }
        return remote to relPath
    }
}
