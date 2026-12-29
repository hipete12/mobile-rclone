package com.mobilerclone.ui.components

import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.outlined.AudioFile
import androidx.compose.material.icons.outlined.Cloud
import androidx.compose.material.icons.outlined.Code
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.FolderZip
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.InsertDriveFile
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Movie
import androidx.compose.material.icons.outlined.PhoneAndroid
import androidx.compose.material.icons.outlined.PictureAsPdf
import androidx.compose.material.icons.outlined.SwapHoriz
import androidx.compose.material.icons.outlined.VerifiedUser
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.unit.Dp
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.RemoteInfo
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors

/** The icons whose meaning is fixed across the app. */
object AppIcons {
    val Folder = Icons.Filled.Folder
    val Image = Icons.Outlined.Image
    val Video = Icons.Outlined.Movie
    val Audio = Icons.Outlined.AudioFile
    val Document = Icons.Outlined.Description
    val Pdf = Icons.Outlined.PictureAsPdf
    val Archive = Icons.Outlined.FolderZip
    val Code = Icons.Outlined.Code
    @Suppress("DEPRECATION")
    val File = Icons.Outlined.InsertDriveFile
    val Remote = Icons.Outlined.Cloud
    val Device = Icons.Outlined.PhoneAndroid
    val Crypt = Icons.Outlined.Lock
    val Vault = Icons.Outlined.VerifiedUser
    val Transfers = Icons.Outlined.SwapHoriz
}

/** An icon with the colours to show it in: plain, or on an [IconTile]. */
@Immutable
data class IconSpec(val icon: ImageVector, val tint: Color, val containerColor: Color)

private val archiveExtensions = setOf("zip", "tar", "gz", "tgz", "bz2", "xz", "zst", "7z", "rar", "jar", "iso")
private val codeExtensions = setOf(
    "kt", "kts", "java", "go", "rs", "py", "js", "ts", "tsx", "jsx", "c", "h", "cpp", "hpp", "cs", "swift", "rb", "php",
    "sh", "bash", "ps1", "html", "css", "scss", "json", "xml", "yaml", "yml", "toml", "gradle", "sql", "lua"
)
private val documentExtensions = setOf(
    "txt", "md", "rtf", "log", "csv", "doc", "docx", "odt", "xls", "xlsx", "ods", "ppt", "pptx", "odp", "epub", "conf", "ini"
)
private val audioExtensions = setOf("mp3", "m4a", "flac", "ogg", "opus", "wav", "aac", "wma")

/** The glyph for a file by its type, or a folder. */
fun entryGlyph(entry: FileEntry): ImageVector {
    if (entry.isDir) return AppIcons.Folder
    val ext = entry.name.substringAfterLast('.', "").lowercase()
    val mime = entry.mimeType.lowercase()
    return when {
        RcloneConfigHelper.isImageEntry(entry) -> AppIcons.Image
        RcloneConfigHelper.isVideoEntry(entry) -> AppIcons.Video
        mime.startsWith("audio/") || ext in audioExtensions -> AppIcons.Audio
        ext == "pdf" || mime == "application/pdf" -> AppIcons.Pdf
        ext in archiveExtensions || mime.endsWith("zip") -> AppIcons.Archive
        ext in codeExtensions -> AppIcons.Code
        ext in documentExtensions || mime.startsWith("text/") -> AppIcons.Document
        else -> AppIcons.File
    }
}

/** Icon and colours for a file list entry: folders in the accent, files neutral. */
@Composable
fun entryIcon(entry: FileEntry): IconSpec {
    val scheme = MaterialTheme.colorScheme
    return if (entry.isDir) {
        IconSpec(entryGlyph(entry), scheme.primary, scheme.primaryContainer)
    } else {
        IconSpec(entryGlyph(entry), scheme.onSurfaceVariant, scheme.surfaceContainerHighest)
    }
}

/** Icon and colours for a storage: device, encrypted (emerald) or cloud. */
@Composable
fun remoteIcon(remote: RemoteInfo): IconSpec {
    val scheme = MaterialTheme.colorScheme
    return when {
        remote.isCrypt -> IconSpec(AppIcons.Crypt, appColors.secure, appColors.secureSoft)
        remote.isDefaultLocal -> IconSpec(AppIcons.Device, scheme.onSurfaceVariant, scheme.surfaceContainerHighest)
        else -> IconSpec(AppIcons.Remote, scheme.onSurfaceVariant, scheme.surfaceContainerHighest)
    }
}

@Composable
fun IconTile(spec: IconSpec, modifier: Modifier = Modifier, contentDescription: String? = null, size: Dp = Dimens.iconContainer) =
    IconTile(spec.icon, modifier, spec.tint, spec.containerColor, contentDescription, size)
