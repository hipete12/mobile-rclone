package com.mobilerclone.ui

import android.graphics.Bitmap
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.gestures.calculatePan
import androidx.compose.foundation.gestures.calculateZoom
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.pager.HorizontalPager
import androidx.compose.foundation.pager.rememberPagerState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.OpenInNew
import androidx.compose.material.icons.filled.BrokenImage
import androidx.compose.material.icons.filled.Cached
import androidx.compose.material.icons.filled.HighQuality
import androidx.compose.material.icons.filled.Image
import androidx.compose.material.icons.filled.ZoomOutMap
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntSize
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import kotlinx.coroutines.launch
import kotlin.math.abs

@Composable
fun ImageViewerScreen(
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
        initialFirstVisibleItemIndex = (initialPage - 2).coerceAtLeast(0)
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
        runCatching {
            val targetScroll = (idx - 2).coerceAtLeast(0)
            stripState.animateScrollToItem(targetScroll)
        }
    }

    val pathToIndex = remember(entries) {
        entries.withIndex().associate { (i, e) -> e.path to i }
    }

    // Sequential thumbnail strip loader: uses `.img` if already cached, otherwise loads
    // one thumbnail at a time sequentially (prioritizing active & scrolled window) and caches
    // into `.img` at the same time when `.img` caching is enabled.
    LaunchedEffect(viewer.remote, viewer.folderPath, entries, state.mediaCacheConfig.enabled) {
        val loaded = HashSet<String>()
        while (loaded.size < entries.size) {
            val active = pagerState.currentPage.coerceIn(0, entries.lastIndex)
            val firstVisible = stripState.firstVisibleItemIndex.coerceIn(0, entries.lastIndex)
            val focusIdx = if (abs(firstVisible - active) > 4) firstVisible + 2 else active
            val nextIdx = (0 until entries.size)
                .filter { entries[it].path !in loaded }
                .minByOrNull { abs(it - focusIdx) }
                ?: break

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
            } else if (controller.state.value.mediaCacheConfig.enabled) {
                // Download once into open_cache (or read local) -> decode thumbnail AND cache to `.img`
                val resolved = thumbnailCache.resolveOriginalSourceFile(viewer.remote, item)
                val sourceFile = resolved?.first
                if (sourceFile != null) {
                    val bmp = ImageThumbnailCache.decodeSampledBitmap(sourceFile, 180)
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
            if (stripThumbnails.size > 64) {
                val toEvict = stripThumbnails.keys.filter { p ->
                    val idx = pathToIndex[p] ?: -1
                    idx < 0 || abs(idx - focusIdx) > 30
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
        currentEntry.path !in viewer.forceOriginalPaths &&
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
            val forceOrig = !viewer.preferCached || item.path in viewer.forceOriginalPaths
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
                if (cachedPath == null && srcFile != null && controller.state.value.mediaCacheConfig.enabled) {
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
            .background(Color.Black)
    ) {
        HorizontalPager(
            state = pagerState,
            userScrollEnabled = !isCurrentZoomed,
            modifier = Modifier.fillMaxSize()
        ) { pageIdx ->
            val pageEntry = entries[pageIdx]
            val pageForceOrig = !viewer.preferCached || pageEntry.path in viewer.forceOriginalPaths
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
                onSingleTap = { showChrome = !showChrome }
            )
        }

        // Top translucent bar (Back, Name & X/N index, .img Cache toggle, Zoom Reset, Open External)
        AnimatedVisibility(
            visible = showChrome,
            enter = fadeIn(),
            exit = fadeOut(),
            modifier = Modifier.align(Alignment.TopCenter)
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(
                        Brush.verticalGradient(
                            colors = listOf(Color.Black.copy(alpha = 0.78f), Color.Transparent)
                        )
                    )
                    .statusBarsPadding()
                    .padding(horizontal = 6.dp, vertical = 6.dp)
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    IconButton(onClick = onClose) {
                        Icon(
                            imageVector = Icons.AutoMirrored.Filled.ArrowBack,
                            contentDescription = "Close viewer",
                            tint = Color.White
                        )
                    }
                    Column(modifier = Modifier.weight(1f)) {
                        Text(
                            text = currentEntry.name,
                            color = Color.White,
                            style = MaterialTheme.typography.titleSmall,
                            fontWeight = FontWeight.SemiBold,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                        val hasCachedForCurrent = currentCachedRec != null && currentCachedRec.cachedFileName.isNotBlank()
                        val metaSuffix = when {
                            currentCachedMediaPath != null -> " • .img cache"
                            hasCachedForCurrent -> " • Original"
                            else -> ""
                        }
                        Text(
                            text = "${currentIdx + 1} / ${entries.size} • ${RcloneConfigHelper.formatBytes(currentEntry.size)}$metaSuffix",
                            color = Color.White.copy(alpha = 0.78f),
                            style = MaterialTheme.typography.labelSmall,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }

                    if (isCurrentZoomed) {
                        IconButton(
                            onClick = {
                                resetZoomTriggers[currentEntry.path] =
                                    (resetZoomTriggers[currentEntry.path] ?: 0) + 1
                            }
                        ) {
                            Icon(
                                imageVector = Icons.Default.ZoomOutMap,
                                contentDescription = "Reset zoom",
                                tint = Color.White
                            )
                        }
                    }

                    val isUsingCache = viewer.preferCached
                    IconButton(onClick = { controller.toggleImageViewerPreferCached() }) {
                        Icon(
                            imageVector = if (isUsingCache) Icons.Default.Cached else Icons.Default.HighQuality,
                            contentDescription = if (isUsingCache) "Viewing .img cache (tap for original)" else "Viewing original (tap for .img cache)",
                            tint = if (isUsingCache) Color(0xFF34D399) else Color.White.copy(alpha = 0.85f)
                        )
                    }

                    IconButton(
                        onClick = { controller.openFile(currentEntry, alwaysChoose = true, forceOriginal = true) }
                    ) {
                        Icon(
                            imageVector = Icons.AutoMirrored.Filled.OpenInNew,
                            contentDescription = "Open with external app",
                            tint = Color.White
                        )
                    }
                }
            }
        }

        // Bottom scrollable thumbnail filmstrip (quick jump across images in folder)
        AnimatedVisibility(
            visible = showChrome && entries.size > 1,
            enter = fadeIn(),
            exit = fadeOut(),
            modifier = Modifier.align(Alignment.BottomCenter)
        ) {
            Box(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(
                        Brush.verticalGradient(
                            colors = listOf(Color.Transparent, Color.Black.copy(alpha = 0.84f))
                        )
                    )
                    .navigationBarsPadding()
                    .padding(vertical = 8.dp)
            ) {
                LazyRow(
                    state = stripState,
                    contentPadding = PaddingValues(horizontal = 14.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    itemsIndexed(entries, key = { _, item -> item.path }) { idx, item ->
                        val isSelected = idx == currentIdx
                        val thumbBmp = stripThumbnails[item.path]
                        Surface(
                            shape = RoundedCornerShape(8.dp),
                            border = if (isSelected) {
                                BorderStroke(2.5.dp, Color(0xFF38BDF8))
                            } else {
                                BorderStroke(1.dp, Color.White.copy(alpha = 0.18f))
                            },
                            color = Color(0xFF161D2A),
                            modifier = Modifier
                                .size(if (isSelected) 62.dp else 54.dp)
                                .clip(RoundedCornerShape(8.dp))
                                .clickable {
                                    coroutineScope.launch { pagerState.animateScrollToPage(idx) }
                                }
                        ) {
                            Box(contentAlignment = Alignment.Center) {
                                if (thumbBmp != null) {
                                    Image(
                                        bitmap = thumbBmp.asImageBitmap(),
                                        contentDescription = item.name,
                                        contentScale = ContentScale.Crop,
                                        alpha = if (isSelected) 1f else 0.72f,
                                        modifier = Modifier.fillMaxSize()
                                    )
                                } else {
                                    Icon(
                                        imageVector = Icons.Default.Image,
                                        contentDescription = null,
                                        tint = Color.White.copy(alpha = 0.35f),
                                        modifier = Modifier.size(20.dp)
                                    )
                                }
                            }
                        }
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
    onSingleTap: () -> Unit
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
                    color = Color.White.copy(alpha = 0.85f),
                    strokeWidth = 2.5.dp,
                    modifier = Modifier.size(32.dp)
                )
            }
        } else if (isFailed) {
            Column(horizontalAlignment = Alignment.CenterHorizontally) {
                Icon(
                    imageVector = Icons.Default.BrokenImage,
                    contentDescription = null,
                    tint = Color.White.copy(alpha = 0.6f),
                    modifier = Modifier.size(48.dp)
                )
                Spacer(Modifier.height(8.dp))
                Text(
                    text = "Unable to decode image",
                    color = Color.White.copy(alpha = 0.72f),
                    style = MaterialTheme.typography.bodyMedium
                )
            }
        } else {
            CircularProgressIndicator(color = Color.White)
        }
    }
}
