package com.mobilerclone.ui.explorer

import android.graphics.Bitmap
import androidx.compose.animation.core.Animatable
import androidx.compose.animation.core.Spring
import androidx.compose.animation.core.spring
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.staggeredgrid.LazyVerticalStaggeredGrid
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridCells
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridItemSpan
import androidx.compose.foundation.lazy.staggeredgrid.items
import androidx.compose.foundation.lazy.staggeredgrid.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.GridViewConfig
import com.mobilerclone.ui.ImageThumbnailCache
import com.mobilerclone.tags.sameTag
import com.mobilerclone.tags.FAVORITE
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.components.AppCard
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppMenu
import com.mobilerclone.ui.components.SectionHeader
import com.mobilerclone.ui.components.entryGlyph
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors

/**
 * Pictures (and videos with a poster) as a wall in the chosen number of columns, then folders and other
 * files as small tiles that always leave room for a readable name. The [header] scrolls with them.
 */
@Composable
internal fun FileGrid(
    state: MainUiState,
    entries: List<FileEntry>,
    scroll: FolderScroll,
    fullScreen: Boolean,
    thumbnailCache: ImageThumbnailCache,
    controller: MainController,
    actions: FileActions,
    bottomPadding: Dp,
    header: @Composable () -> Unit
) {
    val config = state.gridConfig
    val (media, others) = remember(entries, state.currentFolderCacheManifest, state.subfolders != null) {
        entries.partition {
            state.subfolders != null || RcloneConfigHelper.isImageEntry(it) ||
                (RcloneConfigHelper.isVideoEntry(it) && state.thumbPath(it) != null)
        }
    }
    val withHeadings = state.subfolders != null && !state.isMixed
    val cells = remember(media, withHeadings) { gridCells(media, withHeadings) }
    // Before it is drawn for the first time. The header is the first item, if there is one.
    DisposableEffect(scroll) {
        scroll.showViewedInGrid(cells.map { (it as? GridCell.Media)?.entry?.path }, first = if (fullScreen) 0 else 1)
        onDispose {}
    }
    val spacing = config.spacingDp.dp
    val side = if (fullScreen) spacing else Dimens.gutter

    BoxWithConstraints(Modifier.fillMaxSize()) {
        val width = maxWidth - side * 2
        val tileWidth = (width - spacing * (config.columns - 1)) / config.columns
        val otherGap = maxOf(spacing, 8.dp)
        val otherColumns = ((width + otherGap) / (140.dp + otherGap)).toInt().coerceAtLeast(1)
        val otherRows = remember(others, otherColumns) { others.chunked(otherColumns) }
        val otherKeys = remember(others) { uniqueKeys(others) }

        LazyVerticalStaggeredGrid(
            columns = StaggeredGridCells.Fixed(config.columns),
            state = scroll.grid,
            modifier = Modifier.fillMaxSize(),
            contentPadding = PaddingValues(
                start = side, end = side, top = if (fullScreen) spacing else 0.dp, bottom = bottomPadding
            ),
            horizontalArrangement = Arrangement.spacedBy(spacing),
            verticalItemSpacing = spacing
        ) {
            if (!fullScreen) {
                item(span = StaggeredGridItemSpan.FullLine, key = "header", contentType = "header") {
                    Column(Modifier.fillMaxWidth().heightIn(min = (8.dp - spacing).coerceAtLeast(1.dp))) { header() }
                }
            }
            items(
                cells,
                key = { "${state.currentRemote}:${it.key}" },
                contentType = { if (it is GridCell.Media) "media" else "folder" },
                span = { if (it is GridCell.Media) StaggeredGridItemSpan.SingleLane else StaggeredGridItemSpan.FullLine }
            ) { cell ->
                when (cell) {
                    is GridCell.Media ->
                        MediaTile(state, cell.entry, config, tileWidth, scroll.tileRatios, thumbnailCache, controller, actions)
                    is GridCell.Folder -> FolderHeading(
                        state, cell.path, cell.count, controller,
                        Modifier.padding(top = (8.dp - spacing).coerceAtLeast(0.dp), start = if (fullScreen) 4.dp else 0.dp)
                    )
                }
            }
            if (media.isNotEmpty() && others.isNotEmpty()) {
                item(span = StaggeredGridItemSpan.FullLine, key = "others_header") {
                    SectionHeader(
                        "Folders and other files",
                        contentPadding = PaddingValues(
                            start = if (fullScreen) 8.dp else 0.dp, top = 16.dp, bottom = (8.dp - spacing).coerceAtLeast(0.dp)
                        )
                    )
                }
            }
            itemsIndexed(
                otherRows,
                key = { i, _ -> "row:${state.currentRemote}:${otherKeys[i * otherColumns]}" },
                contentType = { _, _ -> "others" },
                span = { _, _ -> StaggeredGridItemSpan.FullLine }
            ) { _, row ->
                Row(
                    Modifier
                        .fillMaxWidth()
                        .padding(
                            start = if (fullScreen) (8.dp - spacing).coerceAtLeast(0.dp) else 0.dp,
                            end = if (fullScreen) (8.dp - spacing).coerceAtLeast(0.dp) else 0.dp,
                            bottom = otherGap - spacing
                        )
                        .height(IntrinsicSize.Max),
                    horizontalArrangement = Arrangement.spacedBy(otherGap)
                ) {
                    row.forEach {
                        EntryCard(state, it, thumbnailCache, controller, actions, Modifier.weight(1f).fillMaxHeight())
                    }
                    repeat(otherColumns - row.size) { Spacer(Modifier.weight(1f)) }
                }
            }
        }
    }
}

private sealed interface GridCell {
    val key: String

    class Media(val entry: FileEntry, override val key: String) : GridCell

    class Folder(val path: String, val count: Int) : GridCell {
        override val key get() = "folder://$path"
    }
}

/** [media], with a heading before the first one of every folder if [withHeadings]. */
private fun gridCells(media: List<FileEntry>, withHeadings: Boolean): List<GridCell> {
    val keys = uniqueKeys(media)
    val tiles = media.mapIndexed { i, entry -> GridCell.Media(entry, keys[i]) }
    if (!withHeadings) return tiles
    return tiles.groupBy { RcloneConfigHelper.parentPath(it.entry.path) }
        .flatMap { (folder, inside) -> listOf(GridCell.Folder(folder, inside.size)) + inside }
}

/** "3.0 MB, beach, sunset". */
private fun details(state: MainUiState, entry: FileEntry): String =
    (listOf(entrySize(entry)) + state.tags.otherTags(entry)).joinToString(", ")

private fun open(state: MainUiState, controller: MainController, entry: FileEntry) =
    if (state.selectedPaths.isNotEmpty()) controller.toggleSelection(entry) else controller.openFile(entry)

/** A folder or a file without a picture: type icon, name and size. */
@Composable
private fun EntryCard(
    state: MainUiState,
    entry: FileEntry,
    thumbnailCache: ImageThumbnailCache,
    controller: MainController,
    actions: FileActions,
    modifier: Modifier
) {
    val selected = entry.path in state.selectedPaths
    val cached = state.mediaCacheConfig.enabled && hasCachedVersion(state.manifestOf(entry), entry)
    AppCard(
        modifier = modifier.semantics { if (selected) this.selected = true },
        onClick = { open(state, controller, entry) },
        onLongClick = { controller.toggleSelection(entry) },
        containerColor = if (selected) MaterialTheme.colorScheme.primaryContainer else MaterialTheme.colorScheme.surfaceContainer,
        contentPadding = PaddingValues(start = 12.dp, top = 8.dp, bottom = 12.dp)
    ) {
        Row(Modifier.fillMaxWidth().height(Dimens.touchTarget), verticalAlignment = Alignment.CenterVertically) {
            EntryTile(entry, selected, thumbnailCache, state.currentRemote, state.thumbPath(entry))
            Spacer(Modifier.weight(1f))
            if (state.tags.isFavorite(entry)) FavoriteMark(if (state.selectedPaths.isEmpty()) Modifier else Modifier.padding(end = 12.dp))
            if (state.selectedPaths.isEmpty()) {
                TileMenu(entry, cached, controller, actions) { onOpen ->
                    AppIconButton(Icons.Outlined.MoreVert, "Actions", onOpen)
                }
            }
        }
        Text(
            entry.name,
            style = MaterialTheme.typography.bodyMedium,
            fontWeight = FontWeight.Medium,
            maxLines = if (LocalDensity.current.fontScale >= 1.2f) 2 else 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(top = 4.dp, end = 12.dp)
        )
        Text(
            details(state, entry),
            style = MaterialTheme.typography.labelMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.padding(end = 12.dp)
        )
    }
}

@Composable
private fun TileMenu(
    entry: FileEntry,
    cached: Boolean,
    controller: MainController,
    actions: FileActions,
    modifier: Modifier = Modifier,
    button: @Composable (onOpen: () -> Unit) -> Unit
) {
    var menu by remember { mutableStateOf(false) }
    Box(modifier) {
        button { menu = true }
        AppMenu(expanded = menu, onDismissRequest = { menu = false }) {
            FileMenuItems(entry, cached, controller, actions) { menu = false }
        }
    }
}

private sealed class ThumbnailState {
    data object Loading : ThumbnailState()
    data class Loaded(val bitmap: Bitmap) : ThumbnailState()
    data object Missing : ThumbnailState()
}

@Composable
private fun tileThumbnail(
    cache: ImageThumbnailCache,
    remote: String,
    entry: FileEntry,
    targetPx: Int,
    cachedThumb: String?
): ThumbnailState {
    val isVideo = RcloneConfigHelper.isVideoEntry(entry)
    fun inMemory() = cache.peekMemory(remote, entry, targetPx, cachedThumb) ?: cache.peekMemory(remote, entry, targetPx, null)
    val state by produceState(
        initialValue = inMemory()?.let { ThumbnailState.Loaded(it) } ?: ThumbnailState.Loading,
        key1 = remote,
        key2 = "${entry.path}|${entry.modTimeMillis}|${entry.size}|${if (isVideo) cachedThumb.orEmpty() else ""}",
        key3 = targetPx
    ) {
        // A picture that is on screen is never reloaded: it would blink when its cached copy is ready.
        if (value is ThumbnailState.Loaded) return@produceState
        val hit = inMemory()
        if (hit != null) {
            value = ThumbnailState.Loaded(hit)
            return@produceState
        }
        value = ThumbnailState.Loading
        value = cache.loadThumbnail(remote, entry, targetPx, cachedThumb)?.let { ThumbnailState.Loaded(it) } ?: ThumbnailState.Missing
    }
    return state
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun MediaTile(
    state: MainUiState,
    entry: FileEntry,
    config: GridViewConfig,
    width: Dp,
    ratios: MutableMap<String, Float>,
    thumbnailCache: ImageThumbnailCache,
    controller: MainController,
    actions: FileActions
) {
    val scheme = MaterialTheme.colorScheme
    val selected = entry.path in state.selectedPaths
    val selecting = state.selectedPaths.isNotEmpty()
    val cached = state.mediaCacheConfig.enabled && hasCachedVersion(state.manifestOf(entry), entry)
    val targetPx = when (config.columns) {
        1 -> 1280
        2 -> 720
        3 -> 520
        4 -> 380
        else -> 280
    }
    val thumbnail = tileThumbnail(
        thumbnailCache, state.currentRemote, entry, targetPx, state.thumbPath(entry)
    )
    val bitmap = (thumbnail as? ThumbnailState.Loaded)?.bitmap
    val ratio = bitmap?.let { (it.width.coerceAtLeast(1).toFloat() / it.height.coerceAtLeast(1)).coerceIn(0.25f, 4f) }
        ?.also { ratios[entry.path] = it }
        ?: ratios[entry.path] ?: 1f

    var stars by remember { mutableIntStateOf(0) }

    // A narrow tile has room for the name only, and a very narrow one not even for that.
    val textScale = LocalDensity.current.fontScale
    val caption = config.showLabels && width / textScale >= 60.dp
    val fullCaption = config.showLabels && width / textScale >= 80.dp
    val shape = RoundedCornerShape(
        when {
            config.spacingDp == 0 -> 0.dp
            width >= 96.dp -> 12.dp
            else -> 8.dp
        }
    )

    Column(
        Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(if (selected) scheme.primaryContainer else scheme.surfaceContainer)
            .then(if (selected) Modifier.border(2.dp, scheme.primary, shape) else Modifier)
            .combinedClickable(
                onClick = { open(state, controller, entry) },
                onLongClick = { controller.toggleSelection(entry) },
                // Without it a single tap does not wait for a second one, so files are selected at once.
                onDoubleClick = if (selecting) null else ({ if (controller.tagging.addGridTag(entry)) stars++ })
            )
            .semantics { if (selected) this.selected = true }
    ) {
        Box(Modifier.fillMaxWidth().aspectRatio(ratio), contentAlignment = Alignment.Center) {
            when {
                bitmap != null -> {
                    Image(bitmap.asImageBitmap(), entry.name, Modifier.fillMaxSize(), contentScale = ContentScale.FillWidth)
                    if (RcloneConfigHelper.isVideoEntry(entry)) {
                        OverImage(Icons.Filled.PlayArrow, "Video", if (width < 80.dp) 28.dp else 40.dp)
                    }
                }
                thumbnail == ThumbnailState.Loading ->
                    CircularProgressIndicator(Modifier.size(20.dp), strokeWidth = 2.dp)
                else -> Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Icon(entryGlyph(entry), null, Modifier.size(if (width < 80.dp) 24.dp else 32.dp), tint = scheme.onSurfaceVariant)
                    if (!caption && width >= 60.dp) {
                        Text(
                            entry.name,
                            style = MaterialTheme.typography.labelSmall,
                            color = scheme.onSurfaceVariant,
                            textAlign = TextAlign.Center,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.padding(horizontal = 6.dp)
                        )
                    }
                }
            }
            if (selected) {
                Box(Modifier.matchParentSize().background(scheme.primary.copy(alpha = 0.24f)))
                Box(
                    Modifier.align(Alignment.TopStart).padding(6.dp).size(24.dp).clip(CircleShape).background(appColors.accentFill),
                    contentAlignment = Alignment.Center
                ) { Icon(Icons.Outlined.Check, "Selected", Modifier.size(16.dp), tint = appColors.onAccentFill) }
            }
            val gridTag = state.tags.gridTag
            Row(
                Modifier.align(Alignment.BottomEnd).padding(if (width < 80.dp) 3.dp else 6.dp),
                horizontalArrangement = Arrangement.spacedBy(4.dp)
            ) {
                val size = if (width < 80.dp) 20.dp else 24.dp
                if (state.tags.hasOtherGridTag(entry)) OverImage(TagIconFilled, gridTag, size)
                if (state.tags.isFavorite(entry)) OverImage(Icons.Filled.Star, "Favorite", size, tint = StarOverImage)
            }
            if (stars > 0) {
                val isStar = sameTag(gridTag, FAVORITE)
                TagBurst(
                    if (isStar) Icons.Filled.Star else TagIconFilled, if (isStar) StarOverImage else Color.White,
                    stars, (width * 0.5f).coerceIn(32.dp, 96.dp)
                )
            }
            if (!fullCaption && !selecting && (config.columns <= 4 || width >= 72.dp)) {
                TileMenu(entry, cached, controller, actions, Modifier.align(Alignment.TopEnd)) { onOpen ->
                    Box(
                        Modifier.size(40.dp).clickable(onClick = onOpen),
                        contentAlignment = Alignment.TopEnd
                    ) {
                        if (bitmap != null) {
                            OverImage(Icons.Outlined.MoreVert, "Actions", 24.dp, Modifier.padding(4.dp))
                        } else {
                            Icon(Icons.Outlined.MoreVert, "Actions", Modifier.padding(6.dp).size(20.dp), tint = scheme.onSurfaceVariant)
                        }
                    }
                }
            }
        }
        if (fullCaption) {
            Box(Modifier.fillMaxWidth()) {
                Column(Modifier.fillMaxWidth().padding(horizontal = 8.dp, vertical = 6.dp)) {
                    TileName(entry, MaterialTheme.typography.bodySmall)
                    Text(
                        details(state, entry),
                        style = MaterialTheme.typography.labelMedium,
                        color = scheme.onSurfaceVariant,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.padding(end = 20.dp)
                    )
                }
                if (!selecting) {
                    TileMenu(entry, cached, controller, actions, Modifier.align(Alignment.BottomEnd)) { onOpen ->
                        Box(Modifier.size(40.dp).clickable(onClick = onOpen), contentAlignment = Alignment.BottomEnd) {
                            Icon(
                                Icons.Outlined.MoreVert, "Actions",
                                Modifier.padding(end = 4.dp, bottom = 6.dp).size(16.dp), tint = scheme.onSurfaceVariant
                            )
                        }
                    }
                }
            }
        } else if (caption) {
            Box(Modifier.padding(horizontal = 6.dp, vertical = 4.dp)) { TileName(entry, MaterialTheme.typography.labelMedium) }
        }
    }
}

@Composable
private fun TileName(entry: FileEntry, style: androidx.compose.ui.text.TextStyle) =
    Text(entry.name, style = style, color = MaterialTheme.colorScheme.onSurface, maxLines = 1, overflow = TextOverflow.Ellipsis)

/** A star or a label that pops up over the picture and fades, again for every new [count]. */
@Composable
private fun TagBurst(icon: ImageVector, tint: Color, count: Int, size: Dp) {
    val scale = remember { Animatable(0f) }
    val alpha = remember { Animatable(0f) }
    LaunchedEffect(count) {
        scale.snapTo(0.3f)
        alpha.snapTo(1f)
        scale.animateTo(1f, spring(dampingRatio = 0.45f, stiffness = Spring.StiffnessMedium))
        alpha.animateTo(0f, tween(durationMillis = 220, delayMillis = 120))
    }
    if (alpha.value == 0f) return
    Box(
        Modifier.graphicsLayer { scaleX = scale.value; scaleY = scale.value; this.alpha = alpha.value },
        contentAlignment = Alignment.Center
    ) {
        Icon(icon, null, Modifier.size(size + 8.dp), tint = Color.Black.copy(alpha = 0.45f))
        Icon(icon, null, Modifier.size(size), tint = tint)
    }
}

/** For dark ground in both themes. */
private val StarOverImage = Color(0xFFF5B94A)

/** White glyph on a dark disc, readable on any picture. */
@Composable
private fun OverImage(
    icon: ImageVector, contentDescription: String, size: Dp, modifier: Modifier = Modifier, tint: Color = Color.White
) {
    Surface(modifier.size(size), shape = CircleShape, color = MaterialTheme.colorScheme.scrim.copy(alpha = 0.55f), contentColor = tint) {
        Box(contentAlignment = Alignment.Center) { Icon(icon, contentDescription, Modifier.size(size * 0.65f)) }
    }
}
