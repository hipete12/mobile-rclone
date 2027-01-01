package com.mobilerclone.ui.explorer

import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.staggeredgrid.LazyStaggeredGridState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.ui.ImageViewerState
import com.mobilerclone.ui.MainUiState

/**
 * How far the open folder is scrolled. It is kept outside of the page with the files, which is not there
 * while a viewer, the player, the editor or another page is open.
 */
class FolderScroll internal constructor(val list: LazyListState, val grid: LazyStaggeredGridState) {
    /**
     * Width to height of the tiles, by path. The pictures may have to be loaded again after the viewer was
     * open. With other heights until then, the tiles would move to other places.
     */
    internal val tileRatios = HashMap<String, Float>()

    /** The picture that the viewer was opened with, and the one it showed last. */
    private var opened: String? = null
    private var viewed: String? = null

    internal fun onViewer(viewer: ImageViewerState) {
        viewed = viewer.entries.getOrNull(viewer.currentIndex)?.path
        if (opened == null) opened = viewed
    }

    /** The picture to scroll to after the viewer went on to another one. It is returned only once. */
    private fun takeViewed(): String? = viewed.takeIf { it != opened }.also { opened = null; viewed = null }

    /** Shows the last picture of the viewer in the list. [first] is the index of the first of [entries]. */
    internal fun showViewedInList(entries: List<FileEntry>, first: Int) {
        val index = entries.indexOfPath(takeViewed()) ?: return
        val info = list.layoutInfo
        val end = info.viewportEndOffset - info.afterContentPadding
        val isInView = info.visibleItemsInfo.any { it.index == first + index && it.offset >= 0 && it.offset + it.size <= end }
        if (!isInView) list.requestScrollToItem(first + index, -end / 3)
    }

    /** The same for the grid. [paths] are those of its cells, null for a heading. */
    internal fun showViewedInGrid(paths: List<String?>, first: Int) {
        val path = takeViewed() ?: return
        val index = paths.indexOf(path).takeIf { it >= 0 } ?: return
        val info = grid.layoutInfo
        val end = info.viewportEndOffset - info.afterContentPadding
        val isInView = info.visibleItemsInfo.any {
            it.index == first + index && it.offset.y >= 0 && it.offset.y + it.size.height <= end
        }
        if (!isInView) grid.requestScrollToItem(first + index, -end / 3)
    }

    private fun List<FileEntry>.indexOfPath(path: String?) =
        if (path == null) null else indexOfFirst { it.path == path }.takeIf { it >= 0 }
}

/**
 * A key for every entry of a list. Mostly its path, but Google Drive and others allow several files with
 * one name in a folder, and Compose ends the app when a key is there twice.
 */
internal fun uniqueKeys(entries: List<FileEntry>): List<String> {
    val seen = HashMap<String, Int>()
    return entries.map { entry ->
        val count = seen.merge(entry.path, 1, Int::plus)!!
        if (count == 1) entry.path else "${entry.path}//$count"
    }
}

/** Starts at the top when another folder is shown. */
@Composable
internal fun rememberFolderScroll(state: MainUiState): FolderScroll {
    // While a folder is loading, the one before is still on the screen.
    val (remote, path) = state.shownFolder ?: (state.currentRemote to state.currentPath)
    val withSubfolders = state.subfolders != null
    val list = rememberSaveable(remote, path, saver = LazyListState.Saver) { LazyListState() }
    val grid = rememberSaveable(remote, path, withSubfolders, saver = LazyStaggeredGridState.Saver) { LazyStaggeredGridState() }
    return remember(list, grid) { FolderScroll(list, grid) }
}
