package com.mobilerclone.ui.explorer

import android.graphics.Bitmap
import androidx.compose.foundation.Image
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.ContentCut
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.DownloadForOffline
import androidx.compose.material.icons.outlined.DriveFileRenameOutline
import androidx.compose.material.icons.outlined.EditNote
import androidx.compose.material.icons.outlined.FileDownload
import androidx.compose.material.icons.outlined.FileOpen
import androidx.compose.material.icons.outlined.HighQuality
import androidx.compose.material.icons.outlined.Podcasts
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.StarBorder
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.produceState
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.unit.dp
import com.mobilerclone.cache.CacheLocation
import com.mobilerclone.cache.MediaCacheManifest
import com.mobilerclone.rclone.ClipboardMode
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.OpenStrategy
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.ImageThumbnailCache
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.AppMenuItem
import com.mobilerclone.ui.components.IconTile
import com.mobilerclone.ui.components.entryIcon
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors
import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.util.Locale

/** What the rows and tiles of a folder can ask the screen to do. */
internal class FileActions(
    val onRename: (FileEntry) -> Unit,
    val onDelete: (FileEntry) -> Unit,
    val onDownload: (FileEntry) -> Unit,
    val onTags: (FileEntry) -> Unit
)

private val dateFormat = DateTimeFormatter.ofPattern("d MMM yyyy", Locale.ENGLISH)

/** "29 Dec 2026", or an empty string when the storage does not know the date. */
internal fun entryDate(entry: FileEntry): String =
    if (entry.modTimeMillis <= 0) "" else dateFormat.format(Instant.ofEpochMilli(entry.modTimeMillis).atZone(ZoneId.systemDefault()))

internal fun entrySize(entry: FileEntry): String =
    if (entry.isDir) "Folder" else RcloneConfigHelper.formatBytes(entry.size)

/** "3 files", "1 item". */
internal fun counted(count: Int, one: String): String =
    if (count == 1) "1 $one" else String.format(Locale.ENGLISH, "%,d %ss", count, one)

/** Path of the small copy of [entry] in the folder's media cache, if there is one. */
internal fun cachedThumbPath(manifest: MediaCacheManifest, folder: String, entry: FileEntry): String? =
    manifest.entries[entry.name]?.preferredThumbnailFileName()?.takeIf { it.isNotBlank() }?.let {
        RcloneConfigHelper.joinPath(RcloneConfigHelper.mediaCacheDirPath(folder), it)
    }

/** Path of the small copy of [entry] in the cache of its folder, if there is one. */
internal fun MainUiState.thumbPath(entry: FileEntry): String? =
    cachedThumbPath(manifestOf(entry), RcloneConfigHelper.parentPath(entry.path), entry)

internal fun hasCachedVersion(manifest: MediaCacheManifest, entry: FileEntry): Boolean =
    manifest.entries[entry.name]?.cachedFileName?.isNotBlank() == true

@Composable
private fun rowThumbnail(cache: ImageThumbnailCache, remote: String, entry: FileEntry, cachedThumb: String?): Bitmap? {
    val possible = !entry.isDir && (RcloneConfigHelper.isImageEntry(entry) || !cachedThumb.isNullOrBlank())
    val bitmap by produceState(
        initialValue = if (possible) {
            cache.peekMemory(remote, entry, 128, cachedThumb) ?: cache.peekMemory(remote, entry, 128, null)
        } else {
            null
        },
        key1 = remote,
        key2 = "${entry.path}|${entry.modTimeMillis}|${entry.size}",
        key3 = cachedThumb
    ) {
        if (!possible) {
            value = null
            return@produceState
        }
        val hit = cache.peekMemory(remote, entry, 128, cachedThumb)
        if (hit != null) {
            value = hit
            return@produceState
        }
        val loaded = cache.loadThumbnail(remote, entry, 128, cachedThumb)
        if (loaded != null) value = loaded
    }
    return bitmap
}

/** The 40dp box in front of a name: a picture of the file, its type icon, or a check mark when selected. */
@Composable
internal fun EntryTile(
    entry: FileEntry,
    selected: Boolean,
    thumbnailCache: ImageThumbnailCache,
    remote: String,
    cachedThumb: String?
) {
    val thumbnail = rowThumbnail(thumbnailCache, remote, entry, cachedThumb)
    when {
        selected -> IconTile(
            Icons.Outlined.Check,
            tint = appColors.onAccentFill,
            containerColor = appColors.accentFill,
            contentDescription = "Selected"
        )
        thumbnail != null -> Image(
            bitmap = thumbnail.asImageBitmap(),
            contentDescription = null,
            contentScale = ContentScale.Crop,
            modifier = Modifier.size(Dimens.iconContainer).clip(MaterialTheme.shapes.small)
        )
        else -> IconTile(entryIcon(entry))
    }
}

/** Entries of the ⋮ menu of a file or folder. */
@Composable
internal fun ColumnScope.FileMenuItems(
    entry: FileEntry,
    hasCachedVersion: Boolean,
    controller: MainController,
    actions: FileActions,
    close: () -> Unit
) {
    if (!entry.isDir) {
        if (RcloneConfigHelper.isImageEntry(entry)) {
            AppMenuItem("Open in image viewer", { close(); controller.openImageViewer(entry) }, icon = AppIcons.Image)
        }
        if (RcloneConfigHelper.isVideoEntry(entry)) {
            AppMenuItem("Play in video player", { close(); controller.openVideoPlayer(entry) }, icon = AppIcons.Video)
        }
        if (hasCachedVersion) {
            AppMenuItem(
                "Open original, full quality",
                { close(); controller.openFile(entry, forceOriginal = true) },
                icon = Icons.Outlined.HighQuality
            )
        }
        AppMenuItem(
            "Open with…",
            { close(); controller.openFile(entry, alwaysChoose = true) },
            icon = Icons.AutoMirrored.Outlined.OpenInNew
        )
        AppMenuItem(
            "Open without downloading",
            { close(); controller.openFile(entry, OpenStrategy.PROXY_CONTENT_URI) },
            icon = Icons.Outlined.FileOpen
        )
        AppMenuItem(
            "Download, then open",
            { close(); controller.openFile(entry, OpenStrategy.DOWNLOAD_CACHE) },
            icon = Icons.Outlined.DownloadForOffline
        )
        AppMenuItem(
            "Stream to VLC or a player",
            { close(); controller.openFile(entry, OpenStrategy.HTTP_STREAM) },
            icon = Icons.Outlined.Podcasts
        )
        AppMenuItem(
            "Edit as text",
            { close(); controller.openFile(entry, OpenStrategy.IN_APP_TEXT_EDITOR) },
            icon = Icons.Outlined.EditNote
        )
        HorizontalDivider(Modifier.padding(vertical = 4.dp))
        val isFavorite = controller.state.value.tags.isFavorite(entry)
        AppMenuItem(
            favoriteLabel(isFavorite),
            { close(); controller.tagging.toggleFavorite(entry) },
            icon = if (isFavorite) Icons.Filled.Star else Icons.Outlined.StarBorder
        )
        AppMenuItem("Tags…", { close(); actions.onTags(entry) }, icon = TagIcon)
        HorizontalDivider(Modifier.padding(vertical = 4.dp))
    }
    AppMenuItem(
        if (entry.isDir) "Download folder…" else "Download…",
        { close(); actions.onDownload(entry) },
        icon = Icons.Outlined.FileDownload
    )
    if (entry.isDir && controller.state.value.cachesFolder(entry.path)) {
        AppMenuItem(
            "Refresh cached copies",
            { close(); controller.refreshFolderCache(entry.path) },
            icon = Icons.Outlined.Refresh
        )
    }
    if (entry.isDir && !controller.state.value.isOnThisDevice) {
        val state = controller.state.value
        if (!state.cachesFolder(entry.path)) {
            AppMenuItem(
                "Cache this folder",
                { close(); controller.chooseFolder(entry.path, true) },
                icon = Icons.Outlined.PhotoLibrary
            )
        } else if (CacheLocation(state.currentRemote, entry.path).normalized() in state.mediaCacheConfig.locations) {
            AppMenuItem(
                "Stop caching this folder",
                { close(); controller.chooseFolder(entry.path, false) },
                icon = Icons.Outlined.PhotoLibrary
            )
        }
    }
    AppMenuItem(
        "Copy",
        { close(); controller.copySelectionToClipboard(ClipboardMode.COPY, entry) },
        icon = Icons.Outlined.ContentCopy
    )
    AppMenuItem(
        "Cut",
        { close(); controller.copySelectionToClipboard(ClipboardMode.CUT, entry) },
        icon = Icons.Outlined.ContentCut
    )
    AppMenuItem("Rename", { close(); actions.onRename(entry) }, icon = Icons.Outlined.DriveFileRenameOutline)
    HorizontalDivider(Modifier.padding(vertical = 4.dp))
    AppMenuItem("Delete", { close(); actions.onDelete(entry) }, icon = Icons.Outlined.Delete, danger = true)
}
