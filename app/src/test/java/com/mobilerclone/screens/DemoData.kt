package com.mobilerclone.screens

import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.LinearGradient
import android.graphics.Paint
import android.graphics.Shader
import com.mobilerclone.cache.CachedMediaEntry
import com.mobilerclone.cache.MediaCacheManifest
import com.mobilerclone.cache.MediaKind
import com.mobilerclone.rclone.BackendFieldSpec
import com.mobilerclone.rclone.BackendOptionExample
import com.mobilerclone.rclone.BackendOptionSpec
import com.mobilerclone.rclone.BackendSchema
import com.mobilerclone.rclone.BackendTemplate
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneException
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.rclone.TransferJob
import com.mobilerclone.rclone.TransferLimits
import com.mobilerclone.ui.FakeRcloneBackend
import com.mobilerclone.upload.TransferBatchDirection
import com.mobilerclone.upload.UploadBatch
import com.mobilerclone.upload.UploadBatchItem
import com.mobilerclone.upload.UploadBatchStatus
import com.mobilerclone.upload.UploadItemStatus
import com.mobilerclone.upload.UploadSourceKind
import java.io.File
import java.io.FileOutputStream

/** Realistic, deliberately awkward content (very long, Chinese and empty values) for rendering screens. */
object DemoData {
    const val NOW = 1_766_000_000_000L
    private const val DAY = 86_400_000L
    private const val MB = 1024L * 1024L

    const val LONG_NAME =
        "Quarterly financial report and supporting appendices (final, reviewed by legal) 2025-Q4 v12.pdf"
    const val LONG_REMOTE = "team-archive-eu-central-1-cold-storage"

    private fun dir(path: String, ageDays: Int = 3) =
        FileEntry(path.substringAfterLast('/'), path, 0, "inode/directory", NOW - ageDays * DAY, true)

    private fun file(path: String, size: Long, mime: String, ageDays: Int = 1) =
        FileEntry(path.substringAfterLast('/'), path, size, mime, NOW - ageDays * DAY, false)

    val root: List<FileEntry> = listOf(
        dir("Camera", 0),
        dir("中文资料库", 12),
        dir("Documents", 40),
        dir("A folder with an exceptionally long descriptive name that cannot possibly fit on one line", 90),
        file(LONG_NAME, 48 * MB + 113_000, "application/pdf", 2),
        file("夏日旅行 上海外滩.jpg", 6 * MB, "image/jpeg", 5),
        file("notes.md", 1_284, "text/markdown", 0),
        file("backup-2025-12-01.tar.gz", 4_812 * MB, "application/gzip", 17),
        file("interview_recording.m4a", 73 * MB, "audio/mp4", 8),
        file("Holiday clip 4K 60fps.mp4", 1_930 * MB, "video/mp4", 6),
        file("build.gradle.kts", 4_410, "text/plain", 30),
        file("预算表 2026.xlsx", 88_000, "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", 4),
        file("firmware.bin", 16 * MB, "application/octet-stream", 400),
        file("empty", 0, "application/octet-stream", 400)
    )

    val album: List<FileEntry> = listOf(
        dir("Camera/Edited", 2),
        file("Camera/夏日旅行 上海外滩.jpg", 6 * MB, "image/jpeg", 5),
        file("Camera/IMG_20251208_183142_HDR_portrait_original.jpg", 9 * MB, "image/jpeg", 9),
        file("Camera/sunset.png", 3 * MB, "image/png", 10),
        file("Camera/mountains.webp", 2 * MB, "image/webp", 11),
        file("Camera/harbour.jpg", 5 * MB, "image/jpeg", 12),
        file("Camera/market.jpg", 4 * MB, "image/jpeg", 13),
        file("Camera/tram.jpg", 4 * MB, "image/jpeg", 14),
        file("Camera/VID_20251209_101500.mp4", 210 * MB, "video/mp4", 9),
        file("Camera/raw-broken.jpg", 2 * MB, "image/jpeg", 15),
        file("Camera/README.txt", 640, "text/plain", 20)
    )

    val albumManifest = MediaCacheManifest(
        entries = mapOf(
            "VID_20251209_101500.mp4" to CachedMediaEntry(
                sourceName = "VID_20251209_101500.mp4",
                sourceSize = 210 * MB,
                sourceModTimeMillis = NOW - 9 * DAY,
                mediaKind = MediaKind.VIDEO,
                posterFileName = "VID_20251209_101500.mp4.poster.webp"
            )
        )
    )

    val manyRemotes: List<RemoteInfo> = listOf(
        RemoteInfo("local", "alias", "/storage/emulated/0", isDefaultLocal = true),
        RemoteInfo("公司网盘", "webdav", endpoint = "https://cloud.example.cn/remote.php/dav/files/zhangwei/", hasCustomEndpoint = true),
        RemoteInfo("vault", "crypt", "公司网盘:encrypted/vault", isCrypt = true),
        RemoteInfo(
            LONG_REMOTE, "s3",
            endpoint = "https://s3.eu-central-1.backup-provider.example.com:9000", hasCustomEndpoint = true
        ),
        RemoteInfo("gdrive", "drive", supportsOAuth = true),
        RemoteInfo("orphan-crypt", "crypt", "deleted-remote:secret/documents", isCrypt = true),
        RemoteInfo("nas", "sftp", endpoint = "192.168.1.20", hasCustomEndpoint = true),
        RemoteInfo("dropbox", "dropbox", supportsOAuth = true),
        RemoteInfo("scratch", "memory")
    )

    val security = com.mobilerclone.rclone.SecuritySummary(
        vaultKem = "ML-KEM-1024 (NIST FIPS 203) + X25519 + HKDF-SHA-512",
        vaultAead = "XChaCha20-Poly1305 (256-bit key / 128-bit PQ security)",
        exportKdf = "Argon2id (64 MiB, 3 iterations, 4 lanes)",
        transportTls = "TLS 1.3 with X25519MLKEM768 where the server supports it",
        remoteCryptCipher = "rclone crypt XSalsa20-Poly1305 (256-bit) + EME-AES-256"
    )

    const val CONF = "[minio-lab]\ntype = s3\nendpoint = https://s3.example.com:9000\n\n" +
        "[$LONG_REMOTE-copy]\ntype = smb\nhost = nas.local\n\n[公司网盘]\ntype = webdav\nurl = https://cloud.example.cn\n"

    val templates: List<BackendTemplate> = listOf(
        BackendTemplate(
            "s3", "S3 / MinIO / R2 / Custom Endpoint", "Object Storage",
            fields = listOf(
                BackendFieldSpec("provider", "Provider", true, defaultValue = "Other", placeholder = "AWS, Minio, Cloudflare, Other"),
                BackendFieldSpec("endpoint", "Custom Endpoint URL", placeholder = "https://s3.example.com:9000"),
                BackendFieldSpec("region", "Region", defaultValue = "us-east-1", placeholder = "us-east-1"),
                BackendFieldSpec("access_key_id", "Access Key ID", true),
                BackendFieldSpec("secret_access_key", "Secret Access Key", true, secret = true),
                BackendFieldSpec("force_path_style", "Force Path Style", defaultValue = "true", placeholder = "true or false")
            )
        ),
        BackendTemplate(
            "webdav", "WebDAV (Nextcloud / OwnCloud / Custom)", "Self-Hosted",
            fields = listOf(
                BackendFieldSpec("url", "WebDAV Endpoint URL", true, placeholder = "https://cloud.example.com/remote.php/dav/files/user/"),
                BackendFieldSpec("vendor", "Vendor", defaultValue = "other", placeholder = "nextcloud, owncloud, other"),
                BackendFieldSpec("user", "Username"),
                BackendFieldSpec("pass", "Password", secret = true, obscure = true)
            )
        ),
        BackendTemplate("sftp", "SFTP / SSH Server", "Self-Hosted"),
        BackendTemplate("ftp", "FTP / FTPS", "Self-Hosted"),
        BackendTemplate("smb", "SMB / CIFS Network Share", "Self-Hosted"),
        BackendTemplate("http", "HTTP Directory Endpoint", "Self-Hosted"),
        BackendTemplate(
            "drive", "Google Drive", "Cloud (OAuth2)", supportsOAuth = true,
            fields = listOf(
                BackendFieldSpec("client_id", "OAuth Client ID"),
                BackendFieldSpec("client_secret", "OAuth Client Secret", secret = true)
            )
        ),
        BackendTemplate("onedrive", "Microsoft OneDrive", "Cloud (OAuth2)", supportsOAuth = true),
        BackendTemplate("dropbox", "Dropbox", "Cloud (OAuth2)", supportsOAuth = true),
        BackendTemplate("b2", "Backblaze B2", "Object Storage"),
        BackendTemplate("crypt", "Crypt (Encrypted Wrapper)", "Security"),
        BackendTemplate("alias", "Alias / Local Path", "Local"),
        BackendTemplate("memory", "In-Memory Scratch Remote", "Local")
    )

    val s3Schema = BackendSchema(
        type = "s3",
        description = "Amazon S3 Compliant Storage Providers including AWS, Alibaba, Cloudflare, Minio and others",
        provider = "Other",
        providerKey = "provider",
        basicOptions = listOf(
            BackendOptionSpec(
                "provider", "Choose your S3 provider.", exclusive = true, required = true,
                examples = listOf(
                    BackendOptionExample("AWS", "Amazon Web Services (AWS) S3"),
                    BackendOptionExample("Minio", "Minio Object Storage"),
                    BackendOptionExample("Other", "Any other S3 compatible provider")
                )
            ),
            BackendOptionSpec("endpoint", "Endpoint for S3 API.\n\nRequired when using an S3 clone."),
            BackendOptionSpec("region", "Region to connect to.\n\nLeave blank if you are using an S3 clone and you don't have a region."),
            BackendOptionSpec("access_key_id", "AWS Access Key ID.\n\nLeave blank for anonymous access or runtime credentials."),
            BackendOptionSpec("secret_access_key", "AWS Secret Access Key (password).", isPassword = false, sensitive = true),
            BackendOptionSpec("env_auth", "Get AWS credentials from runtime.", type = "bool", default = "false"),
            BackendOptionSpec("acl", "Canned ACL used when creating buckets and storing or copying objects.")
        ),
        advancedOptions = listOf(
            BackendOptionSpec("force_path_style", "If true use path style access if false use virtual hosted style.", type = "bool", default = "true", advanced = true),
            BackendOptionSpec("chunk_size", "Chunk size to use for uploading.", type = "SizeSuffix", default = "5Mi", advanced = true),
            BackendOptionSpec("upload_concurrency", "Concurrency for multipart uploads and copies.", type = "int", default = "4", advanced = true),
            BackendOptionSpec("server_side_encryption", "The server-side encryption algorithm used when storing this object in S3.", advanced = true)
        )
    )

    val transfers: List<TransferJob> = listOf(
        TransferJob(
            "job-7f3a91c2", "copy", "公司网盘", "资料/$LONG_NAME", LONG_REMOTE, "backup/2025/$LONG_NAME",
            status = "running", totalBytes = 48 * MB, transferredBytes = 17 * MB,
            speedBytesPerSec = 2.4 * MB, startedAtMillis = NOW
        ),
        TransferJob(
            "job-1", "move", "local", "Camera/Edited", "gdrive", "Photos/Edited", isDir = true,
            status = "pending", startedAtMillis = NOW
        ),
        TransferJob(
            "job-2", "upload", "local", "Camera/夏日旅行 上海外滩.jpg", "vault", "相册/夏日旅行 上海外滩.jpg",
            status = "completed", totalBytes = 6 * MB, transferredBytes = 6 * MB, startedAtMillis = NOW, finishedAtMillis = NOW + 4_000
        ),
        TransferJob(
            "job-3", "copy", "nas", "movies/Holiday clip 4K 60fps.mp4", "gdrive", "Videos/Holiday clip 4K 60fps.mp4",
            status = "failed", totalBytes = 1_930 * MB, transferredBytes = 730 * MB, startedAtMillis = NOW, finishedAtMillis = NOW + 90_000,
            error = "googleapi: Error 403: The user's Drive storage quota has been exceeded., storageQuotaExceeded (request id 8c1f0c2e-77ab)"
        ),
        TransferJob(
            "job-4", "download", "nas", "docs/readme.txt", "local", "Download/readme.txt",
            status = "cancelled", totalBytes = 900, startedAtMillis = NOW, finishedAtMillis = NOW + 100
        )
    )

    private fun items(done: Int, failed: Int, total: Int) = (0 until total).map { i ->
        UploadBatchItem(
            index = i,
            displayName = when (i % 4) {
                0 -> "IMG_2025120${i % 10}_183142_HDR_portrait_original_unedited_$i.jpg"
                1 -> "夏日旅行 上海外滩 $i.jpg"
                2 -> "clip $i.mp4"
                else -> "notes-$i.md"
            },
            relativePath = "Camera/item-$i",
            remotePath = "Backup/Camera/item-$i",
            sizeBytes = (i + 1) * 3 * MB,
            status = when {
                i < done -> UploadItemStatus.COMPLETED
                i < done + failed -> UploadItemStatus.FAILED
                i == done + failed -> UploadItemStatus.UPLOADING
                i < done + failed + 3 -> UploadItemStatus.STAGED
                else -> UploadItemStatus.PENDING
            },
            error = if (i in done until done + failed) "connection reset by peer while reading response from server" else ""
        )
    }

    private fun batch(id: String, title: String, status: UploadBatchStatus, done: Int, failed: Int, total: Int, download: Boolean = false) =
        UploadBatch(
            id = id,
            title = title,
            sourceKind = if (download) UploadSourceKind.REMOTE_ENTRIES else UploadSourceKind.SAF_TREE,
            direction = if (download) TransferBatchDirection.DOWNLOAD else TransferBatchDirection.UPLOAD,
            dstRemote = if (download) "local" else "公司网盘",
            dstDir = "Backup/2025/December/Camera roll originals",
            remoteRoot = "Backup/2025/December",
            srcRemote = if (download) LONG_REMOTE else "",
            srcDir = if (download) "projects/2025" else "",
            destLocalDirPath = if (download) "/storage/emulated/0/Download" else "",
            status = status,
            items = items(done, failed, total),
            totalFiles = total,
            stagedFiles = if (status == UploadBatchStatus.PREPARING) done else total,
            completedFiles = done,
            failedFiles = failed,
            totalBytes = 640 * MB,
            completedBytes = 640 * MB * done / total,
            activeFileName = if (status == UploadBatchStatus.UPLOADING) "IMG_20251208_183142_HDR_portrait_original_unedited.jpg and 3 more" else "",
            activeFileIndex = if (status == UploadBatchStatus.UPLOADING) done else -1,
            activeFileTransferredBytes = if (status == UploadBatchStatus.UPLOADING) 5 * MB else 0,
            activeFileTotalBytes = if (status == UploadBatchStatus.UPLOADING) 9 * MB else 0,
            speedBytesPerSec = if (status == UploadBatchStatus.UPLOADING) 3.7 * MB else 0.0,
            lastError = if (status == UploadBatchStatus.FAILED) "webdav: 507 Insufficient Storage: quota exceeded for user zhangwei on cloud.example.cn" else "",
            picturesToCache = if (download) 0 else total - total / 4,
            picturesCached = if (download) 0 else done / 2,
            isCaching = status == UploadBatchStatus.COMPLETED,
            createdAtMillis = NOW,
            updatedAtMillis = NOW
        )

    val uploadingBatch = batch("b-up", "Camera roll originals December 2025 (二〇二五年十二月)", UploadBatchStatus.UPLOADING, 12, 1, 40)
    val batches: List<UploadBatch> = listOf(
        uploadingBatch,
        batch("b-prep", "Documents", UploadBatchStatus.PREPARING, 6, 0, 24),
        batch("b-down", "projects", UploadBatchStatus.QUEUED, 0, 0, 7, download = true),
        batch("b-paused", "中文资料库", UploadBatchStatus.PAUSED, 9, 0, 30),
        batch("b-int", "Music", UploadBatchStatus.INTERRUPTED, 3, 0, 11, download = true),
        batch("b-fail", "Scans", UploadBatchStatus.FAILED, 4, 2, 8),
        batch("b-done", "Receipts", UploadBatchStatus.COMPLETED, 5, 0, 5)
    )

    val editorText = buildString {
        appendLine("# 会议记录 Meeting notes")
        appendLine()
        appendLine("- Move the photo archive to the encrypted remote before the end of the month, then verify every checksum")
        appendLine("- 上海外滩 photos: pick 20")
        appendLine()
        repeat(40) { appendLine("${it + 1}. Lorem ipsum dolor sit amet, consectetur adipiscing elit") }
    }

    /** Draws a simple landscape so that thumbnails and the viewer have real pictures to show. */
    fun writeImage(dest: File, seed: Int, w: Int = 960, h: Int = 720) {
        val hues = floatArrayOf(18f, 205f, 265f, 140f, 340f, 45f)
        val hue = hues[Math.floorMod(seed, hues.size)]
        val bmp = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        val p = Paint(Paint.ANTI_ALIAS_FLAG)
        p.shader = LinearGradient(
            0f, 0f, 0f, h.toFloat(),
            Color.HSVToColor(floatArrayOf(hue, 0.55f, 0.95f)),
            Color.HSVToColor(floatArrayOf((hue + 40) % 360, 0.35f, 1f)), Shader.TileMode.CLAMP
        )
        c.drawRect(0f, 0f, w.toFloat(), h.toFloat(), p)
        p.shader = null
        p.color = Color.argb(230, 255, 250, 225)
        c.drawCircle(w * (0.25f + 0.1f * Math.floorMod(seed, 5)), h * 0.35f, h * 0.11f, p)
        for (layer in 0..2) {
            p.color = Color.HSVToColor(floatArrayOf((hue + 200) % 360, 0.5f, 0.6f - layer * 0.17f))
            val path = android.graphics.Path().apply {
                moveTo(0f, h.toFloat())
                var x = 0
                while (x <= w) {
                    val y = h * (0.55f + layer * 0.13f) - Math.sin((x + seed * 97 + layer * 210) / 120.0).toFloat() * h * 0.08f
                    lineTo(x.toFloat(), y)
                    x += 16
                }
                lineTo(w.toFloat(), h.toFloat())
                close()
            }
            c.drawPath(path, p)
        }
        FileOutputStream(dest).use { bmp.compress(Bitmap.CompressFormat.JPEG, 88, it) }
    }
}

/** [FakeRcloneBackend] serving [DemoData]; each scenario may override the content. */
class DemoBackend(private val base: FakeRcloneBackend = FakeRcloneBackend()) : RcloneBackend by base {
    var remotes: List<RemoteInfo> = DemoData.manyRemotes
    var jobs: List<TransferJob> = emptyList()
    var listing: (remote: String, path: String) -> List<FileEntry> = { _, path ->
        when {
            path.isEmpty() -> DemoData.root
            path == "Camera" -> DemoData.album
            path.endsWith("Empty") -> emptyList()
            else -> DemoData.root.map { it.copy(path = "$path/${it.name}") }
        }
    }

    var limits: TransferLimits? = null

    override suspend fun setTransferLimits(limits: TransferLimits) {
        this.limits = limits
    }

    override suspend fun supportedBackends() = DemoData.templates
    override suspend fun listRemotes() = remotes
    override suspend fun listTransfers() = jobs
    override suspend fun list(remote: String, path: String) = listing(remote, path.trim('/'))
    override suspend fun readText(remote: String, path: String, maxBytes: Long) = DemoData.editorText
    override suspend fun backendOptions(type: String, provider: String) =
        if (type == "s3") DemoData.s3Schema else base.backendOptions(type, provider)

    override suspend fun getRemoteConfig(name: String, redactSecrets: Boolean): Map<String, String> = mapOf(
        "type" to "s3",
        "provider" to "Other",
        "endpoint" to "https://s3.eu-central-1.backup-provider.example.com:9000",
        "region" to "eu-central-1",
        "access_key_id" to "AKIAIOSFODNN7EXAMPLE",
        "secret_access_key" to "********",
        "chunk_size" to "16Mi",
        "some_legacy_key" to "42"
    )

    override suspend fun validateRemote(type: String, params: Map<String, String>) =
        if ("some_legacy_key" in params) {
            com.mobilerclone.rclone.ValidationResult(
                valid = false,
                unknownKeys = listOf("some_legacy_key"),
                fieldErrors = mapOf("endpoint" to "Endpoint must not include a trailing path"),
                warnings = listOf("some_legacy_key is not a known option for s3 and will be ignored by rclone")
            )
        } else {
            com.mobilerclone.rclone.ValidationResult()
        }

    override suspend fun downloadLocal(remote: String, path: String, destLocalPath: String): Long {
        if (path.contains("broken")) throw RcloneException("unexpected EOF")
        val dest = File(destLocalPath)
        val portrait = path.contains("portrait")
        DemoData.writeImage(dest, path.hashCode(), if (portrait) 720 else 960, if (portrait) 960 else 720)
        return dest.length()
    }
}
