package com.mobilerclone.ui

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.tags.FAVORITE
import com.mobilerclone.tags.FileMove
import com.mobilerclone.tags.Place
import com.mobilerclone.tags.SavedTags
import com.mobilerclone.tags.TagEdit
import com.mobilerclone.tags.TagFilter
import com.mobilerclone.tags.TagKeeper
import com.mobilerclone.tags.TagTable
import com.mobilerclone.tags.attempt
import com.mobilerclone.tags.cleanTag
import com.mobilerclone.tags.isTagsFile
import com.mobilerclone.tags.rowName
import com.mobilerclone.tags.sameTag
import com.mobilerclone.tags.tagNumber
import com.mobilerclone.tags.tagProblem
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** How many of several files have a tag. */
enum class TagShare { ALL, SOME, NONE }

/** The tags of the listed folders and how they are used in the list. */
data class ListedTags(
    /** By folder. */
    val tables: Map<String, TagTable> = emptyMap(),
    /** Why the tags of a folder can't be read. */
    val errors: Map<String, String> = emptyMap(),
    val filter: TagFilter? = null,
    /** Highest value first. */
    val sortBy: String? = null,
    /** Tags of all folders that were opened on this device. */
    val known: List<String> = emptyList(),
    /** What a double tap in the grid adds. */
    val gridTag: String = FAVORITE
) {
    fun tableOf(entry: FileEntry): TagTable? = tables[RcloneConfigHelper.parentPath(entry.path)]

    fun value(entry: FileEntry, tag: String): Double = tableOf(entry)?.value(entry.rowName, tag) ?: 0.0

    fun isFavorite(entry: FileEntry): Boolean = value(entry, FAVORITE) > 0.0

    /** Another tag than the favorite one is chosen for the grid, and this file has it. */
    fun hasOtherGridTag(entry: FileEntry): Boolean = !sameTag(gridTag, FAVORITE) && value(entry, gridTag) > 0.0

    /** The names of all tags of a file, without the favorite one. */
    fun otherTags(entry: FileEntry): List<String> = tableOf(entry)?.tagsOf(entry.rowName).orEmpty()
        .filterNot { sameTag(it.first, FAVORITE) }
        .map { (tag, value) -> if (value < 1.0) "$tag ${tagNumber(value)}" else tag }

    fun count(files: List<FileEntry>, tag: String): Int = files.count { value(it, tag) > 0.0 }

    fun share(files: List<FileEntry>, tag: String): TagShare = when (count(files, tag)) {
        0 -> TagShare.NONE
        files.size -> TagShare.ALL
        else -> TagShare.SOME
    }

    /** The tags of the listed folders: favorite first, then by name. */
    val listed: List<String> by lazy(LazyThreadSafetyMode.PUBLICATION) { sorted(tables.values.flatMap { it.tags }) }

    /** Tags of other folders that were opened before. */
    val suggested: List<String> by lazy(LazyThreadSafetyMode.PUBLICATION) {
        val here = listed.mapTo(HashSet()) { it.lowercase() }
        sorted(known).filter { it.lowercase() !in here }
    }

    /** Another folder is opened. The filter ends with the folder. */
    fun left() = copy(tables = emptyMap(), errors = emptyMap(), filter = null)

    private fun sorted(tags: List<String>) =
        tags.distinctBy { it.lowercase() }.sortedWith(compareBy({ !sameTag(it, FAVORITE) }, { it.lowercase() }))
}

/** The favorite tag in place of a name that no tag can have. */
internal fun usableGridTag(tag: String?): String =
    if (tag == null || tagProblem(tag) != null || sameTag(cleanTag(tag), FAVORITE)) FAVORITE else cleanTag(tag)

/** Shows and changes the tags of the files and folders that are listed. Only used from the main thread. */
class Tagging internal constructor(
    private val state: MutableStateFlow<MainUiState>,
    private val scope: CoroutineScope,
    private val keeper: TagKeeper,
    private val onKnownChanged: (List<String>) -> Unit,
    private val onGridTagChanged: (String) -> Unit
) {
    /** Size and time of the files that were read, by folder. */
    private val read = HashMap<String, Pair<Long, Long>>()

    /** Folders whose file was written from here. A list that was asked for before may not have it. */
    private val saved = HashSet<String>()

    /** Counts the times another folder was opened. */
    private var visit = 0

    internal fun start() {
        scope.launch { keeper.saved.collect(::onSaved) }
    }

    /** Adds or removes a tag of files and folders, whether or not they have it. That of a folder is not for what is in it. */
    fun set(files: List<FileEntry>, tag: String, on: Boolean) {
        val problem = tagProblem(tag)
        if (problem != null) return fail(problem)
        val name = cleanTag(tag)
        val now = state.value
        val byFolder = files.groupBy { RcloneConfigHelper.parentPath(it.path) }
            .mapValues { (_, entries) -> entries.map { TagEdit.Set(it.rowName, name, on) } }
        byFolder.keys.firstNotNullOfOrNull { now.tags.errors[it] }?.let { return fail("Nothing was changed: $it") }
        val changed = byFolder.mapValues { (folder, edits) -> (now.tags.tables[folder] ?: TagTable()).with(edits) }
        show { it.copy(tables = it.tables + changed) }
        byFolder.forEach { (folder, edits) -> keeper.edit(now.currentRemote, folder, edits) }
        if (on) remember(listOf(name))
    }

    /** Makes all of them favorites, or none when all are. */
    fun toggleFavorite(files: List<FileEntry>) {
        if (files.isNotEmpty()) set(files, FAVORITE, on = state.value.tags.share(files, FAVORITE) != TagShare.ALL)
    }

    /** Adds the tag that is chosen for the grid, and never takes it away. True if the file has it now. */
    fun addGridTag(entry: FileEntry): Boolean {
        fun hasIt() = state.value.tags.run { value(entry, gridTag) > 0.0 }
        if (!hasIt()) set(listOf(entry), state.value.tags.gridTag, on = true)
        return hasIt()
    }

    /** Chooses what a double tap in the grid adds. An unusable name changes nothing. */
    fun setGridTag(tag: String) {
        if (tagProblem(tag) != null) return
        val name = usableGridTag(tag)
        show { it.copy(gridTag = name) }
        onGridTagChanged(name)
    }

    fun toggleFavorite(entry: FileEntry) = toggleFavorite(listOf(entry))

    internal fun setFilter(filter: TagFilter?) = show { it.copy(filter = filter) }

    fun sortBy(tag: String?) = show { it.copy(sortBy = tag) }

    /** No longer offers a tag in folders that don't have it. */
    fun forgetSuggestion(tag: String) {
        show { it.copy(known = it.known.filterNot { known -> sameTag(known, tag) }) }
        onKnownChanged(state.value.tags.known)
    }

    private fun remember(tags: List<String>) {
        val known = state.value.tags.known
        val more = (known + tags).distinctBy { it.lowercase() }.take(MAX_KNOWN)
        if (more.size == known.size) return
        show { it.copy(known = more) }
        onKnownChanged(more)
    }

    /** Nothing that isn't shown stays selected, so that it can't be deleted by mistake. */
    private fun show(change: (ListedTags) -> ListedTags) = state.update { s ->
        val next = s.copy(tags = change(s.tags))
        if (next.tags.filter == null || next.selectedPaths.isEmpty()) return@update next
        val shown = next.visibleEntries.mapTo(HashSet()) { it.path }
        next.copy(selectedPaths = next.selectedPaths.filterTo(HashSet()) { it in shown })
    }

    private fun fail(why: String) = state.update { it.copy(errorMessage = why) }

    /** Everything is read again, because other folders are listed. */
    internal fun leave() {
        visit++
        read.clear()
        saved.clear()
    }

    /** The tags of a folder that was listed were read already. */
    internal fun take(folder: String, entries: List<FileEntry>, result: Result<TagTable>) {
        saved.remove(folder)
        entries.firstOrNull(::isTagsFile)?.takeIf { result.isSuccess }?.let { read[folder] = it.size to it.modTimeMillis }
        take(folder, result)
    }

    /** Reads the tags of a folder that was listed, if their file is new or has changed. */
    internal fun load(folder: String, entries: List<FileEntry>) {
        val file = entries.firstOrNull(::isTagsFile)
        if (file != null) {
            saved.remove(folder)
            val signature = file.size to file.modTimeMillis
            if (read[folder] != signature) readNow(folder, signature)
            return
        }
        read.remove(folder)
        if (saved.remove(folder)) readNow(folder, null)
        else take(folder, Result.success(keeper.withoutFile(state.value.currentRemote, folder)))
    }

    private fun readNow(folder: String, signature: Pair<Long, Long>?) {
        val remote = state.value.currentRemote
        val at = visit
        scope.launch {
            val result = attempt { keeper.read(remote, folder) }
            if (at != visit || !state.value.listsFolder(folder)) return@launch
            if (signature != null && result.isSuccess) read[folder] = signature
            take(folder, result)
        }
    }

    private fun take(folder: String, result: Result<TagTable>) {
        val table = result.getOrElse { err ->
            val why = "The tags of this folder can't be used: ${err.message ?: "unknown error"}"
            return show { it.copy(errors = it.errors + (folder to why)) }
        }
        val before = state.value.tags
        // Without tags, as most of the folders are.
        if (table.tags.isEmpty() && folder !in before.tables && folder !in before.errors) return
        if (folder in before.errors || before.tables[folder] != table) {
            show { it.copy(tables = it.tables + (folder to table), errors = it.errors - folder) }
            remember(table.tags)
        }
    }

    /** Changes were saved, or could not be. */
    private fun onSaved(news: SavedTags) {
        val (remote, folder) = news.folder
        val isListed = state.value.run { currentRemote == remote && listsFolder(folder) }
        news.result.onFailure { err ->
            fail("The tags were not saved: ${err.message}")
            // Shows what is really there.
            read.remove(folder)
            if (isListed) readNow(folder, null)
        }.onSuccess {
            if (!isListed) return
            saved += folder
            if (!keeper.isWaiting(remote, folder)) take(folder, news.result)
        }
    }

    /** Before files are moved or deleted. */
    internal suspend fun saveAll() = keeper.saveAll()

    internal suspend fun beforeOverwriting(from: Place, to: Place) = keeper.beforeOverwriting(from, to)

    internal suspend fun restore(tables: List<Pair<Place, TagTable>>) = keeper.restore(tables)

    /** Takes the tags of files along. Returns what went wrong, or null. */
    internal suspend fun carry(files: List<FileMove>, isCopy: Boolean): String? = problemOf { keeper.carry(files, isCopy) }

    internal suspend fun forget(files: List<Place>): String? = problemOf { keeper.forget(files) }

    private suspend fun problemOf(block: suspend () -> Unit): String? = attempt { block() }.exceptionOrNull()
        ?.let { "The files are done, but their tags were not taken along: ${it.message}" }

    private companion object {
        const val MAX_KNOWN = 200
    }
}
