package com.mobilerclone.ui

import android.graphics.Bitmap
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.outlined.BrokenImage
import androidx.compose.material.icons.outlined.ZoomOutMap
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.input.pointer.positionChanged
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.mobilerclone.cache.MediaKind
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.AppTopBar
import com.mobilerclone.ui.components.BackButton
import com.mobilerclone.ui.components.BarAction
import com.mobilerclone.ui.components.CopySwitch
import com.mobilerclone.ui.components.EmptyState
import com.mobilerclone.ui.explorer.uniqueKeys
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.MobileRcloneTheme
import kotlin.math.abs
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/** Shows the pictures of a folder on black, in the dark colours whatever the theme of the app is. */
@Composable
fun ImageViewerScreen(
    viewer: ImageViewerState,
    state: MainUiState,
    controller: MainController,
    thumbnailCache: ImageThumbnailCache,
    onClose: () -> Unit
) = MobileRcloneTheme(darkTheme = true) { ViewerContent(viewer, state, controller, thumbnailCache, onClose) }

/** Thumbnails are loaded for this many pictures on each side of the current one. */
private const val STRIP_REACH = 30

@Composable
private fun ViewerContent(
    viewer: ImageViewerState,
    state: MainUiState,
    controller: MainController,
    thumbnailCache: ImageThumbnailCache,
    onClose: () -> Unit
) {
    val entries = viewer.entries
    if (entries.isEmpty()) {
        LaunchedEffect(Unit) { onClose() }
        return
    }

    val initialPage = viewer.currentIndex.coerceIn(0, entries.lastIndex)
    val pagerState = rememberPagerState(initialPage = initialPage) { entries.size }
    val stripState = rememberLazyListState(
        initialFirstVisibleItemIndex = initialPage
    )
    val coroutineScope = rememberCoroutineScope()

    var showChrome by remember { mutableStateOf(true) }
    val pageScales = remember(viewer.remote, viewer.folderPath) { mutableStateMapOf<String, Float>() }
    val resetZoomTriggers = remember(viewer.remote, viewer.folderPath) { mutableStateMapOf<String, Int>() }
    val stripThumbnails = remember(viewer.remote, viewer.folderPath) { mutableStateMapOf<String, Bitmap>() }
    val fullBitmaps = remember(viewer.remote, viewer.folderPath) { mutableStateMapOf<String, Bitmap>() }
    val failedPaths = remember(viewer.remote, viewer.folderPath) { mutableStateMapOf<String, Boolean>() }

    val currentIdx = pagerState.currentPage.coerceIn(0, entries.lastIndex)
    val currentEntry = entries[currentIdx]
    val currentScale = pageScales[currentEntry.path] ?: 1f
    val isCurrentZoomed = currentScale > 1.02f

    // Keep controller state synced when user swipes pages & auto-scroll the bottom filmstrip.
    LaunchedEffect(pagerState.currentPage) {
        val idx = pagerState.currentPage.coerceIn(0, entries.lastIndex)
        controller.setImageViewerIndex(idx)
        // The padding at both ends of the strip is half its width, so this centres the current picture.
        runCatching { stripState.animateScrollToItem(idx) }
    }

    val pathToIndex = remember(entries) {
        entries.withIndex().associate { (i, e) -> e.path to i }
    }

    // Sequential thumbnail strip loader: uses `.img` if already cached, otherwise loads
    // one thumbnail at a time sequentially (prioritizing active & scrolled window) and caches
    // into `.img` at the same time when `.img` caching is enabled.
    LaunchedEffect(viewer.remote, viewer.folderPath, entries, state.mediaCacheConfig.enabled) {
        val loaded = HashSet<String>()
        fun focus(): Int {
            val active = pagerState.currentPage.coerceIn(0, entries.lastIndex)
            val strip = stripState.layoutInfo
            val stripCentre = (strip.viewportStartOffset + strip.viewportEndOffset) / 2
            val centred = strip.visibleItemsInfo.minByOrNull { abs(it.offset + it.size / 2 - stripCentre) }?.index ?: active
            return if (abs(centred - active) > 4) centred else active
        }
        while (true) {
            val focusIdx = focus()
            val nextIdx = (focusIdx - STRIP_REACH..focusIdx + STRIP_REACH)
                .filter { it in entries.indices && entries[it].path !in loaded }
                .minByOrNull { abs(it - focusIdx) }
            if (nextIdx == null) {
                // Everything around is there. Further ones would only push each other out again.
                snapshotFlow { focus() }.first { it != focusIdx }
                continue
            }

            val item = entries[nextIdx]
            loaded += item.path

            val manifestEntry = controller.state.value.currentFolderCacheManifest.entries[item.name]
            val cachedThumbPath = manifestEntry?.preferredThumbnailFileName()
                ?.takeIf { it.isNotBlank() }
                ?.let { name ->
                    RcloneConfigHelper.joinPath(
                        RcloneConfigHelper.mediaCacheDirPath(viewer.folderPath),
                        name
                    )
                }

            val memHit = thumbnailCache.peekMemory(viewer.remote, item, 180, cachedThumbPath)
            if (memHit != null) {
                stripThumbnails[item.path] = memHit
            } else if (cachedThumbPath != null) {
                val bmp = thumbnailCache.loadThumbnail(viewer.remote, item, 180, cachedThumbPath)
                if (bmp != null) stripThumbnails[item.path] = bmp
            } else if (controller.state.value.mediaCacheConfig.caches(viewer.remote, viewer.folderPath)) {
                // Download once into open_cache (or read local) -> decode thumbnail AND cache to `.img`
                val resolved = thumbnailCache.resolveOriginalSourceFile(viewer.remote, item)
                val sourceFile = resolved?.first
                if (sourceFile != null) {
                    // Not on the main thread, which would stand still for every picture.
                    val bmp = withContext(Dispatchers.IO) {
                        runCatching { ImageThumbnailCache.decodeSampledBitmap(sourceFile, 180) }.getOrNull()
                    }
                        ?: thumbnailCache.loadThumbnail(viewer.remote, item, 180, null)
                    if (bmp != null) stripThumbnails[item.path] = bmp
                    controller.cacheImageEntryOnDemand(
                        remote = viewer.remote,
                        folderPath = viewer.folderPath,
                        entry = item,
                        sourceLocalFile = sourceFile
                    )
                } else {
                    val bmp = thumbnailCache.loadThumbnail(viewer.remote, item, 180, null)
                    if (bmp != null) stripThumbnails[item.path] = bmp
                }
            } else {
                val bmp = thumbnailCache.loadThumbnail(viewer.remote, item, 180, null)
                if (bmp != null) stripThumbnails[item.path] = bmp
            }

            // Keep strip thumbnail map bounded to a sliding window around focusIdx
            if (stripThumbnails.size > 2 * STRIP_REACH + 4) {
                val toEvict = stripThumbnails.keys.filter { p ->
                    val idx = pathToIndex[p] ?: -1
                    idx < 0 || abs(idx - focusIdx) > STRIP_REACH
                }
                toEvict.forEach { p ->
                    stripThumbnails.remove(p)
                    loaded.remove(p)
                }
            }
        }
    }

    // Load active full-res image (+ gentle prefetch of +/- 1 adjacent images) and evict distant pages.
    val currentCachedRec = state.currentFolderCacheManifest.entries[currentEntry.name]
    val useCurrentCached = viewer.preferCached &&
        currentCachedRec != null &&
        currentCachedRec.cachedFileName.isNotBlank()
    val currentCachedMediaPath = if (useCurrentCached) {
        RcloneConfigHelper.joinPath(
            RcloneConfigHelper.mediaCacheDirPath(viewer.folderPath),
            currentCachedRec!!.cachedFileName
        )
    } else {
        null
    }

    LaunchedEffect(
        viewer.remote,
        viewer.folderPath,
        currentIdx,
        viewer.preferCached,
        currentCachedMediaPath,
        state.mediaCacheConfig.enabled
    ) {
        val staleKeys = fullBitmaps.keys.filter { key ->
            val entryPath = key.substringBefore("::")
            val idx = pathToIndex[entryPath] ?: -1
            idx < 0 || abs(idx - currentIdx) > 2
        }
        staleKeys.forEach { fullBitmaps.remove(it) }

        val candidateIndices = listOf(currentIdx, currentIdx + 1, currentIdx - 1)
            .filter { it in entries.indices }
            .distinct()
        for (idx in candidateIndices) {
            val item = entries[idx]
            val forceOrig = !viewer.preferCached
            val rec = controller.state.value.currentFolderCacheManifest.entries[item.name]
            val cachedPath = if (!forceOrig &&
                rec != null &&
                rec.cachedFileName.isNotBlank()
            ) {
                RcloneConfigHelper.joinPath(
                    RcloneConfigHelper.mediaCacheDirPath(viewer.folderPath),
                    rec.cachedFileName
                )
            } else {
                null
            }
            val memKey = "${item.path}::${cachedPath ?: "orig"}"
            if (fullBitmaps.containsKey(memKey)) continue

            val cachedBmp = thumbnailCache.peekViewerBitmap(viewer.remote, item, cachedPath, maxDimPx = 2560)
            if (cachedBmp != null) {
                fullBitmaps[memKey] = cachedBmp
                failedPaths.remove(memKey)
                continue
            }

            val loaded = thumbnailCache.loadViewerBitmap(viewer.remote, item, cachedPath, maxDimPx = 2560)
            if (loaded != null) {
                val (bmp, srcFile) = loaded
                fullBitmaps[memKey] = bmp
                failedPaths.remove(memKey)
                if (cachedPath == null && srcFile != null) {
                    controller.cacheImageEntryOnDemand(
                        remote = viewer.remote,
                        folderPath = viewer.folderPath,
                        entry = item,
                        sourceLocalFile = srcFile
                    )
                }
            } else if (idx == currentIdx) {
                failedPaths[memKey] = true
            }
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(MaterialTheme.colorScheme.scrim)
    ) {
        HorizontalPager(
            state = pagerState,
            userScrollEnabled = !isCurrentZoomed,
            modifier = Modifier.fillMaxSize()
        ) { pageIdx ->
            val pageEntry = entries[pageIdx]
            val pageForceOrig = !viewer.preferCached
            val pageRec = state.currentFolderCacheManifest.entries[pageEntry.name]
            val pageCachedPath = if (!pageForceOrig &&
                pageRec != null &&
                pageRec.cachedFileName.isNotBlank()
            ) {
                RcloneConfigHelper.joinPath(
                    RcloneConfigHelper.mediaCacheDirPath(viewer.folderPath),
                    pageRec.cachedFileName
                )
            } else {
                null
            }
            val memKey = "${pageEntry.path}::${pageCachedPath ?: "orig"}"
            val fullBmp = fullBitmaps[memKey]
            val previewBmp = stripThumbnails[pageEntry.path]
                ?: thumbnailCache.peekMemory(viewer.remote, pageEntry, 180, pageCachedPath)
            val isFailed = failedPaths[memKey] == true

            ZoomableImagePage(
                entry = pageEntry,
                bitmap = fullBmp,
                previewBitmap = previewBmp,
                isFailed = isFailed,
                resetSignal = resetZoomTriggers[pageEntry.path] ?: 0,
                onScaleChanged = { sc -> pageScales[pageEntry.path] = sc },
                onSingleTap = { showChrome = !showChrome },
                onOpenWith = { controller.openFile(pageEntry, alwaysChoose = true, forceOriginal = true) }
            )
        }

        AnimatedVisibility(
            visible = showChrome,
            enter = fadeIn(),
            exit = fadeOut(),
            modifier = Modifier.align(Alignment.TopCenter)
        ) {
            // Shown for every picture of a folder that has copies, so it stays in its place.
            val hasCopies = remember(state.currentFolderCacheManifest) {
                state.currentFolderCacheManifest.entries.values.any {
                    it.mediaKind == MediaKind.IMAGE && it.cachedFileName.isNotBlank()
                }
            }
            ViewerBar(
                name = currentEntry.name,
                details = listOfNotNull(
                    "${currentIdx + 1} of ${entries.size}",
                    RcloneConfigHelper.formatBytes(currentEntry.size),
                    if (currentCachedMediaPath != null) "small copy" else if (!hasCopies) null else if (viewer.preferCached) "no small copy" else "original"
                ).joinToString(", "),
                zoomed = isCurrentZoomed,
                small = viewer.preferCached.takeIf { hasCopies },
                onResetZoom = {
                    resetZoomTriggers[currentEntry.path] = (resetZoomTriggers[currentEntry.path] ?: 0) + 1
                },
                onSwitchCopies = controller::switchViewerCopies,
                onOpenWith = { controller.openFile(currentEntry, alwaysChoose = true, forceOriginal = true) },
                onClose = onClose
            )
        }

        AnimatedVisibility(
            visible = showChrome && entries.size > 1,
            enter = fadeIn(),
            exit = fadeOut(),
            modifier = Modifier.align(Alignment.BottomCenter)
        ) {
            Filmstrip(
                entries = entries,
                currentIndex = currentIdx,
                thumbnails = stripThumbnails,
                state = stripState,
                onSelect = { idx -> coroutineScope.launch { pagerState.animateScrollToPage(idx) } }
            )
        }
    }
}

@Composable
private fun ViewerBar(
    name: String,
    details: String,
    zoomed: Boolean,
    /** Whether small copies are shown. Null where there are none. */
    small: Boolean?,
    onResetZoom: () -> Unit,
    onSwitchCopies: (Boolean) -> Unit,
    onOpenWith: () -> Unit,
    onClose: () -> Unit
) {
    val scrim = MaterialTheme.colorScheme.scrim
    val shade = Brush.verticalGradient(0f to scrim.copy(alpha = 0.8f), 0.75f to scrim.copy(alpha = 0.7f), 1f to Color.Transparent)
    Column(Modifier.background(shade).padding(bottom = 24.dp)) {
        AppTopBar(
            title = name,
            subtitle = details,
            containerColor = Color.Transparent,
            navigationIcon = { BackButton(onClose, contentDescription = "Close viewer") },
            actions = listOfNotNull(
                if (zoomed) BarAction(Icons.Outlined.ZoomOutMap, "Reset zoom", onResetZoom) else null,
                BarAction(Icons.AutoMirrored.Outlined.OpenInNew, "Open with…", onOpenWith)
            )
        )
        if (small != null) CopySwitch(small, onSwitchCopies)
    }
}

private val StripItem = 56.dp

/** All pictures of the folder; the current one is in the middle and framed. */
@Composable
private fun Filmstrip(
    entries: List<FileEntry>,
    currentIndex: Int,
    thumbnails: Map<String, Bitmap>,
    state: LazyListState,
    onSelect: (Int) -> Unit
) {
    val scheme = MaterialTheme.colorScheme
    val keys = remember(entries) { uniqueKeys(entries) }
    BoxWithConstraints(
        Modifier
            .fillMaxWidth()
            .background(Brush.verticalGradient(listOf(Color.Transparent, scheme.scrim.copy(alpha = 0.8f))))
            .navigationBarsPadding()
            .padding(vertical = 12.dp)
    ) {
        LazyRow(
            state = state,
            contentPadding = PaddingValues(horizontal = ((maxWidth - StripItem) / 2).coerceAtLeast(0.dp)),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            itemsIndexed(entries, key = { i, _ -> keys[i] }) { idx, item ->
                val current = idx == currentIndex
                val shape = MaterialTheme.shapes.small
                Box(
                    Modifier
                        .size(StripItem)
                        .clip(shape)
                        .background(scheme.surfaceContainerHighest)
                        .then(if (current) Modifier.border(3.dp, scheme.primary, shape) else Modifier)
                        .clickable { onSelect(idx) }
                        .semantics { selected = current },
                    contentAlignment = Alignment.Center
                ) {
                    val thumbnail = thumbnails[item.path]
                    if (thumbnail != null) {
                        Image(
                            bitmap = thumbnail.asImageBitmap(),
                            contentDescription = item.name,
                            contentScale = ContentScale.Crop,
                            alpha = if (current) 1f else 0.6f,
                            modifier = Modifier
                                .fillMaxSize()
                                .then(if (current) Modifier.padding(5.dp).clip(RoundedCornerShape(4.dp)) else Modifier)
                        )
                    } else {
                        Icon(AppIcons.Image, item.name, Modifier.size(Dimens.iconSmall), tint = scheme.onSurfaceVariant)
                    }
                }
            }
        }
    }
}

@Composable
private fun ZoomableImagePage(
    entry: FileEntry,
    bitmap: Bitmap?,
    previewBitmap: Bitmap?,
    isFailed: Boolean,
    resetSignal: Int,
    onScaleChanged: (Float) -> Unit,
    onSingleTap: () -> Unit,
    onOpenWith: () -> Unit
) {
    var scale by remember(entry.path) { mutableFloatStateOf(1f) }
    var offset by remember(entry.path) { mutableStateOf(Offset.Zero) }
    var containerSize by remember { mutableStateOf(IntSize.Zero) }

    LaunchedEffect(resetSignal) {
        if (resetSignal > 0) {
            scale = 1f
            offset = Offset.Zero
            onScaleChanged(1f)
        }
    }

    val clampOffset: (Offset, Float) -> Offset = { candidate, sc ->
        if (sc <= 1.02f || containerSize == IntSize.Zero) {
            Offset.Zero
        } else {
            val maxX = ((containerSize.width * (sc - 1f)) / 2f).coerceAtLeast(0f)
            val maxY = ((containerSize.height * (sc - 1f)) / 2f).coerceAtLeast(0f)
            Offset(
                x = candidate.x.coerceIn(-maxX, maxX),
                y = candidate.y.coerceIn(-maxY, maxY)
            )
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .onSizeChanged { containerSize = it }
            .pointerInput(entry.path) {
                detectTapGestures(
                    onTap = { onSingleTap() },
                    onDoubleTap = { tap ->
                        if (scale > 1.02f) {
                            scale = 1f
                            offset = Offset.Zero
                        } else {
                            val nextScale = 2.5f
                            val cx = containerSize.width / 2f
                            val cy = containerSize.height / 2f
                            val targetOffset = Offset(
                                x = (cx - tap.x) * (nextScale - 1f),
                                y = (cy - tap.y) * (nextScale - 1f)
                            )
                            scale = nextScale
                            offset = clampOffset(targetOffset, nextScale)
                        }
                        onScaleChanged(scale)
                    }
                )
            }
            .pointerInput(entry.path) {
                awaitEachGesture {
                    awaitFirstDown(requireUnconsumed = false)
                    do {
                        val event = awaitPointerEvent()
                        val pressedCount = event.changes.count { it.pressed }
                        if (pressedCount >= 2) {
                            val zoomChange = event.calculateZoom()
                            val panChange = event.calculatePan()
                            val nextScale = (scale * zoomChange).coerceIn(1f, 6f)
                            val nextOffset = clampOffset(offset + panChange, nextScale)
                            scale = nextScale
                            offset = if (nextScale <= 1.02f) Offset.Zero else nextOffset
                            onScaleChanged(scale)
                            event.changes.forEach { if (it.positionChanged()) it.consume() }
                        } else if (pressedCount == 1 && scale > 1.02f) {
                            val panChange = event.calculatePan()
                            if (panChange != Offset.Zero) {
                                offset = clampOffset(offset + panChange, scale)
                                event.changes.forEach { if (it.positionChanged()) it.consume() }
                            }
                        }
                        // Note: when pressedCount == 1 && scale <= 1.02f, do NOT consume drags so
                        // HorizontalPager can swipe cleanly to the previous/next image!
                    } while (event.changes.any { it.pressed })
                    if (scale <= 1.02f && (scale != 1f || offset != Offset.Zero)) {
                        scale = 1f
                        offset = Offset.Zero
                        onScaleChanged(1f)
                    }
                }
            },
        contentAlignment = Alignment.Center
    ) {
        val displayBmp = bitmap ?: previewBitmap
        if (displayBmp != null) {
            Image(
                bitmap = displayBmp.asImageBitmap(),
                contentDescription = entry.name,
                contentScale = ContentScale.Fit,
                modifier = Modifier
                    .fillMaxSize()
                    .graphicsLayer {
                        scaleX = scale
                        scaleY = scale
                        translationX = offset.x
                        translationY = offset.y
                    }
            )
            if (bitmap == null) {
                CircularProgressIndicator(
                    strokeWidth = 3.dp,
                    modifier = Modifier.size(32.dp)
                )
            }
        } else if (isFailed) {
            EmptyState(
                icon = Icons.Outlined.BrokenImage,
                title = "Cannot show this picture",
                message = entry.name,
                modifier = Modifier.padding(top = 40.dp, bottom = 88.dp),
                actionLabel = "Open with…",
                actionIcon = Icons.AutoMirrored.Outlined.OpenInNew,
                onAction = onOpenWith
            )
        } else {
            CircularProgressIndicator(Modifier.size(32.dp), strokeWidth = 3.dp)
        }
    }
}
