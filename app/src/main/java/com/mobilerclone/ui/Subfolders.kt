package com.mobilerclone.ui

import com.mobilerclone.cache.FolderMediaCacheManager
import com.mobilerclone.cache.MediaCacheManifest
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.RcloneConfigHelper.parentPath
import com.mobilerclone.tags.TAGS_FILE_NAME
import com.mobilerclone.tags.TagFilter
import com.mobilerclone.tags.TagKeeper
import com.mobilerclone.tags.TagTable
import com.mobilerclone.tags.attempt
import com.mobilerclone.tags.isTagsFile
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Deferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelChildren
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** What the grid with the pictures of all subfolders knows about its search. */
data class SubfolderView(
    /** Only files that fit were collected. Another filter needs another search. */
    val filter: TagFilter? = null,
    /** How many folders the storage has told about while it looks for those with tags. */
    val seen: Int = 0,
    /** Only the folders with tags were read, because the storage has answered for all the others. */
    val isOnlyTagged: Boolean = false,
    /** Folders that were read, also those without pictures. */
    val folders: Set<String> = emptySet(),
    val manifests: Map<String, MediaCacheManifest> = emptyMap(),
    /** Folders that could not be read, with the reason. */
    val failed: Map<String, String> = emptyMap(),
    val isRunning: Boolean = true,
    val wasStopped: Boolean = false,
    /** There are more than [MAX_SUBFOLDER_FILES]. */
    val isFull: Boolean = false
) {
    /** How many folders were looked at. */
    val folderCount: Int get() = maxOf(seen, folders.size)

    /** Everything that is there was collected, so that a filter only has to choose from it. */
    val hasAll: Boolean get() = filter == null && !isRunning && !wasStopped && !isFull
}

/** More are not collected, for the memory and so that the grid stays fast. */
const val MAX_SUBFOLDER_FILES = 10_000

/** Parents before their subfolders, and those by name. */
val folderOrder: Comparator<List<String>> = Comparator { a, b ->
    val i = a.indices.firstOrNull { it >= b.size || a[it] != b[it] }
    when {
        i == null -> a.size - b.size
        i >= b.size -> 1
        else -> a[i].compareTo(b[i])
    }
}

/** What [folderOrder] compares. */
fun folderKey(path: String): List<String> = path.lowercase().split('/').filter(String::isNotEmpty)

private fun isInside(path: String, folder: String) = if (folder.isEmpty()) path.isNotEmpty() else path.startsWith("$folder/")

/** Finds the pictures and videos below the open folder. Only used from the main thread. */
class SubfolderSearch internal constructor(
    private val backend: RcloneBackend,
    private val cache: FolderMediaCacheManager?,
    private val state: MutableStateFlow<MainUiState>,
    private val scope: CoroutineScope,
    private val tagging: Tagging,
    private val keeper: TagKeeper,
    private val maxFiles: Int
) {
    private class Listed(
        val path: String,
        val entries: List<FileEntry>,
        val manifest: MediaCacheManifest,
        /** When they had to be read for the filter. */
        val tags: Result<TagTable>? = null
    ) {
        val dirs = entries.filter { it.isDir && !RcloneConfigHelper.isHiddenAppEntry(it) }.map { it.path }
        val media = entries.filter(RcloneConfigHelper::isCacheableMediaEntry)
    }

    /** The first search, and the later ones for folders that have changed. */
    private val jobs = mutableSetOf<Job>()

    /** Ends the search. What it has found stays until the list is filled again. */
    internal fun cancel() {
        jobs.toList().forEach { it.cancel() }
        jobs.clear()
    }

    fun stop() {
        if (state.value.subfolders?.isRunning != true) return
        cancel()
        finish { it.copy(wasStopped = true) }
    }

    /** Reads all folders, from the open one down. With a filter for tags, only what fits is collected. */
    internal fun start() {
        cancel()
        tagging.leave()
        state.update {
            it.copy(
                subfolders = SubfolderView(filter = it.tags.filter),
                entries = emptyList(),
                // Nothing that is found while searching moves what is there already.
                mixed = it.mixed.copy(count = 0),
                tags = it.tags.copy(tables = emptyMap(), errors = emptyMap()),
                shownFolder = it.currentRemote to it.currentPath,
                isLoadingFiles = false,
                errorMessage = null
            )
        }
        launchSearch(listOf(state.value.currentPath), isFirst = true)
    }

    /** Reads folders again that were changed, and new ones below them, but not all the others. */
    internal fun refresh(changed: Collection<String>) {
        val view = state.value.subfolders ?: return
        // While the search goes on, it may have read a folder before the change, or not yet.
        val open = state.value.currentPath
        val again = (changed + open).map { it.trim('/') }.distinct()
            // Of a folder that had no tags before, only its name is not known yet.
            .filter { it in view.folders || view.isOnlyTagged && it != open && isInside(it, open) }
        if (again.isNotEmpty()) launchSearch(again, isFirst = false)
    }

    private fun launchSearch(start: List<String>, isFirst: Boolean) {
        val job = scope.launch {
            val tagged = if (isFirst) foldersWithTags(start.single()) else null
            val goesDown = tagged == null && state.value.subfolders?.isOnlyTagged != true
            val isFull = search(tagged ?: start, goesDown)
            jobs -= coroutineContext[Job]!!
            if (isFirst) finish { it.copy(isFull = isFull) }
            else if (isFull) state.update { it.copy(subfolders = it.subfolders?.copy(isFull = true)) }
        }
        if (job.isActive) jobs += job
    }

    private fun finish(change: (SubfolderView) -> SubfolderView) = state.update { s ->
        val view = s.subfolders ?: return@update s
        // In random order, all of it is mixed now that it is known.
        s.copy(subfolders = change(view).copy(isRunning = false), mixed = s.mixed.copy(count = Int.MAX_VALUE))
    }

    /** The only folders that have to be read for the filter, or null when nobody knows them. */
    private suspend fun foldersWithTags(root: String): List<String>? {
        val s = state.value
        val filter = s.subfolders?.filter ?: return null
        // What waits to be saved is found too.
        keeper.saveAll()
        if (filter.fitsUntagged) return null
        val folders = attempt {
            backend.findFolders(s.currentRemote, root, TAGS_FILE_NAME) { seen ->
                state.update { it.copy(subfolders = it.subfolders?.copy(seen = seen)) }
            }
        }.getOrNull()
        state.update { it.copy(subfolders = it.subfolders?.copy(isOnlyTagged = folders != null, seen = if (folders != null) it.subfolders.seen else 0)) }
        return folders?.sortedWith(compareBy(folderOrder, ::folderKey))
    }

    /**
     * Reads folders and, when it [goesDown], everything below them, except for those that are known.
     * Returns whether there is too much.
     */
    private suspend fun search(start: List<String>, goesDown: Boolean): Boolean = coroutineScope {
        val filter = state.value.subfolders?.filter
        val remote = state.value.currentRemote
        val again = start.toSet()
        fun look(path: String) = async {
            path to attempt {
                var entries = backend.list(remote, path)
                val tags = if (filter != null && entries.any(::isTagsFile)) attempt { keeper.read(remote, path) } else null
                if (filter != null) {
                    entries = entries.filter { it.isDir || isTagsFile(it) || filter.matches(tags?.getOrNull(), it.name) }
                }
                val hasCopies = filter == null || entries.any(RcloneConfigHelper::isCacheableMediaEntry)
                val manifest = if (hasCopies) cache?.loadExistingManifestFast(remote, path, entries) else null
                Listed(path, entries, manifest ?: MediaCacheManifest(), tags)
            }
        }
        // The next folder is the last one. Those after it are read ahead, but they are shown in
        // order, so that nothing moves while somebody looks at the grid.
        val waiting = start.asReversed().mapTo(ArrayList<Pair<String, Deferred<Pair<String, Result<Listed>>>?>>()) { it to null }
        val found = mutableListOf<Pair<String, Result<Listed>>>()
        // Every change of the list costs time, so several folders are shown together.
        val showing = launch {
            while (true) {
                delay(SHOW_EVERY_MS)
                show(found)
            }
        }
        var room = maxFiles - state.value.entries.count { parentPath(it.path) !in again }
        var isFull = false
        while (waiting.isNotEmpty() && !isFull) {
            for (i in waiting.indices.reversed().take(FOLDERS_AT_ONCE)) {
                val (path, task) = waiting[i]
                if (task == null) waiting[i] = path to look(path)
            }
            val (path, result) = waiting.removeAt(waiting.lastIndex).second!!.await()
            val listed = result.getOrNull()
            if (listed == null) {
                found += path to result
                continue
            }
            isFull = listed.media.size > room || listed.media.size == room && goesDown && listed.dirs.isNotEmpty() && path !in again
            found += path to Result.success(Listed(path, listed.entries.without(listed.media.drop(room.coerceAtLeast(0))), listed.manifest, listed.tags))
            room -= listed.media.size
            if (!goesDown) continue
            val known = state.value.subfolders?.folders.orEmpty()
            listed.dirs.filter { it !in known }.sortedWith(compareBy(folderOrder.reversed(), ::folderKey)).mapTo(waiting) { it to null }
        }
        coroutineContext.cancelChildren()
        showing.join()
        show(found)
        isFull
    }

    private fun List<FileEntry>.without(some: List<FileEntry>): List<FileEntry> =
        if (some.isEmpty()) this else some.toSet().let { gone -> filterNot { it in gone } }

    /** Adds what was found to the list, and replaces what was known of these folders. */
    private fun show(found: MutableList<Pair<String, Result<Listed>>>) {
        if (found.isEmpty()) return
        val news = found.toList()
        found.clear()
        val lists = news.mapNotNull { it.second.getOrNull() }
        state.update { s ->
            var view = s.subfolders ?: return@update s
            var entries = s.entries
            // Folders that were here before. Subfolders of them can be gone.
            val known = lists.filter { it.path in view.folders }
            if (known.isNotEmpty()) {
                val again = known.mapTo(HashSet()) { it.path }
                val gone = view.folders.filter { folder ->
                    folder.isNotEmpty() && known.any { it.path == parentPath(folder) && folder !in it.dirs }
                }
                val isGone = { folder: String -> gone.any { folder == it || isInside(folder, it) } }
                entries = entries.filterNot { entry -> parentPath(entry.path).let { it in again || isGone(it) } }
                view = view.copy(
                    folders = view.folders.filterNotTo(LinkedHashSet(), isGone),
                    manifests = view.manifests.filterKeys { !isGone(it) }
                )
            }
            val failed = news.mapNotNull { (path, result) -> result.exceptionOrNull()?.let { path to (it.message ?: "Unknown error") } }
            view = view.copy(
                folders = view.folders + lists.map { it.path },
                manifests = view.manifests + lists.map { it.path to it.manifest },
                // A folder that was read before stays as it was.
                failed = view.failed - news.map { it.first }.toSet() + failed
            )
            entries = entries + lists.flatMap { it.media }
            val there = if (known.isEmpty() || s.selectedPaths.isEmpty()) null else entries.mapTo(HashSet()) { it.path }
            s.copy(
                subfolders = view,
                entries = entries,
                selectedPaths = if (there == null) s.selectedPaths else s.selectedPaths.filterTo(HashSet()) { it in there }
            )
        }
        lists.forEach { if (it.tags != null) tagging.take(it.path, it.entries, it.tags) else tagging.load(it.path, it.entries) }
    }

    private companion object {
        const val FOLDERS_AT_ONCE = 6
        const val SHOW_EVERY_MS = 300L
    }
}
