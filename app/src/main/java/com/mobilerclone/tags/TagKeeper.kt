package com.mobilerclone.tags

import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.rclone.RcloneConfigHelper.joinPath
import com.mobilerclone.rclone.RcloneConfigHelper.parentPath
import com.mobilerclone.rclone.RcloneException
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

/** A file or folder on a remote. */
data class Place(val remote: String, val path: String) {
    val folder: Place get() = Place(remote, parentPath(path))

    /** Its row in the table of [folder]. The path of a folder that has tags itself ends with a slash. */
    val name: String get() = rowName(path.trim('/').substringAfterLast('/'), isDir = path.endsWith('/'))

    companion object {
        /** A file or folder whose own tags are meant. */
        fun tagged(remote: String, path: String, isDir: Boolean) = Place(remote, rowName(path.trim('/'), isDir))
    }
}

/** A file or folder that was moved, renamed or copied, both [tagged][Place.tagged]. */
data class FileMove(val from: Place, val to: Place)

/** What the tags of a folder are after saving, or why that failed. */
data class SavedTags(val folder: Place, val result: Result<TagTable>)

/** Like [runCatching], except that a cancelled coroutine ends. */
internal inline fun <T> attempt(block: () -> T): Result<T> =
    runCatching(block).onFailure { if (it is CancellationException) throw it }

/**
 * Reads and writes the tags of folders. Before writing, a file is always read again and only the
 * changes of this device are made to it, because other devices may have written it meanwhile.
 * It works in the [scope] of the app and not of a screen, so that a change is also saved after leaving.
 */
class TagKeeper(private val backend: RcloneBackend, private val scope: CoroutineScope) {
    /** Changes that are not saved yet. Also the lock for it and [locks]. */
    private val waiting = HashMap<Place, List<TagEdit>>()

    /** One at a time reads or writes the file of a folder. With the number of those who want to. */
    private val locks = HashMap<Place, Pair<Mutex, Int>>()

    private val _saved = MutableSharedFlow<SavedTags>(extraBufferCapacity = 256)
    val saved: SharedFlow<SavedTags> = _saved.asSharedFlow()

    private fun place(remote: String, folder: String) = Place(remote, folder.trim('/'))

    private suspend fun <T> inTurn(folder: Place, block: suspend () -> T): T {
        val lock = synchronized(waiting) {
            val (lock, users) = locks[folder] ?: (Mutex() to 0)
            locks[folder] = lock to users + 1
            lock
        }
        try {
            return lock.withLock { block() }
        } finally {
            synchronized(waiting) {
                val users = locks.getValue(folder).second - 1
                if (users == 0) locks.remove(folder) else locks[folder] = lock to users
            }
        }
    }

    /** Whether only buckets can be here, and no file with tags. */
    private suspend fun hasNoPlace(folder: Place): Boolean =
        folder.path.isEmpty() && attempt { backend.topIsBuckets(folder.remote) }.getOrDefault(false)

    /** What is written, or null when there is no file. */
    private suspend fun stored(folder: Place): TagTable? {
        if (hasNoPlace(folder)) return null
        val text = attempt { backend.readText(folder.remote, joinPath(folder.path, TAGS_FILE_NAME), MAX_BYTES) }
            .getOrElse { if (isMissing(it)) return null else throw it }
        return TagTable.parse(text)
    }

    private fun isMissing(error: Throwable): Boolean {
        val text = error.message.orEmpty().lowercase()
        return listOf("not found", "no such file", "does not exist", "doesn't exist").any { it in text }
    }

    /** The tags of a folder, with the changes that aren't saved yet. */
    suspend fun read(remote: String, folder: String): TagTable {
        val place = place(remote, folder)
        return inTurn(place) { (stored(place) ?: TagTable()).with(waitingIn(place)) }
    }

    private fun waitingIn(folder: Place): List<TagEdit> = synchronized(waiting) { waiting[folder].orEmpty() }

    /** For a folder that is known to have no file. */
    fun withoutFile(remote: String, folder: String): TagTable = TagTable().with(waitingIn(place(remote, folder)))

    fun isWaiting(remote: String, folder: String): Boolean = waitingIn(place(remote, folder)).isNotEmpty()

    private fun add(folder: Place, edits: List<TagEdit>): Boolean = synchronized(waiting) {
        val before = waiting[folder].orEmpty()
        waiting[folder] = before + edits
        before.isEmpty()
    }

    /** Changes tags. They are saved in a moment, so that several taps in a row are saved together. */
    fun edit(remote: String, folder: String, edits: List<TagEdit>) {
        val place = place(remote, folder)
        if (edits.isEmpty() || !add(place, edits)) return
        scope.launch {
            delay(CALM_MS)
            saveAndTell(place)
        }
    }

    private suspend fun saveAndTell(folder: Place) {
        attempt { save(folder) }.fold(
            onSuccess = { if (it != null) _saved.tryEmit(SavedTags(folder, Result.success(it))) },
            onFailure = { _saved.tryEmit(SavedTags(folder, Result.failure(it))) }
        )
    }

    /** Saves what waits for a folder. Null when nothing does. */
    private suspend fun save(folder: Place): TagTable? = inTurn(folder) {
        val edits = synchronized(waiting) { waiting.remove(folder) } ?: return@inTurn null
        val stored = stored(folder)
        val before = stored ?: TagTable()
        val table = before.with(edits)
        val path = joinPath(folder.path, TAGS_FILE_NAME)
        when {
            table == before -> Unit
            !table.isEmpty && hasNoPlace(folder) -> throw RcloneException(ONLY_BUCKETS)
            !table.isEmpty -> backend.writeText(folder.remote, path, table.toCsv())
            stored != null -> backend.delete(folder.remote, path, isDir = false)
        }
        table
    }

    /** Changes tags and saves them right away. Throws when that fails. */
    suspend fun editNow(remote: String, folder: String, edits: List<TagEdit>) {
        if (edits.isEmpty()) return
        val place = place(remote, folder)
        add(place, edits)
        save(place)?.let { _saved.tryEmit(SavedTags(place, Result.success(it))) }
    }

    /** Saves everything now, before files are moved. */
    suspend fun saveAll() {
        // Also waits for what is being saved already.
        val folders = synchronized(waiting) { waiting.keys + locks.keys }
        coroutineScope { folders.map { async { saveAndTell(it) } }.awaitAll() }
    }

    /** The app is left, and Android may end it any time. */
    fun saveSoon() {
        scope.launch { saveAll() }
    }

    /**
     * Takes the tags of files and folders along that were moved or renamed, or copied with [isCopy]. Without
     * [replace], tags that the target has already stay.
     */
    suspend fun carry(files: List<FileMove>, isCopy: Boolean, replace: Boolean = true) {
        for ((source, moved) in files.groupBy { it.from.folder }) {
            val table = read(source.remote, source.path)
            if (table.isEmpty) continue
            val added = LinkedHashMap<Place, MutableList<TagEdit>>()
            val removed = mutableListOf<TagEdit>()
            for ((from, to) in moved) {
                if (to.folder == source && !isCopy) {
                    removed += TagEdit.Rename(from.name, to.name)
                    continue
                }
                val cells = table.cells(from.name)
                if (cells.isNotEmpty()) added.getOrPut(to.folder) { mutableListOf() } += TagEdit.Add(to.name, cells, replace)
                if (!isCopy) removed += TagEdit.Forget(from.name)
            }
            // First where they go to, so that nothing is lost when something fails.
            added.forEach { (folder, edits) -> editNow(folder.remote, folder.path, edits) }
            editNow(source.remote, source.path, removed)
        }
    }

    /** Forgets the tags of files and folders that were deleted. */
    suspend fun forget(files: List<Place>) {
        for ((folder, gone) in files.groupBy { it.folder }) {
            // Most folders have no tags, and their file is not there to be read.
            editNow(folder.remote, folder.path, gone.map { TagEdit.Forget(it.name) })
        }
    }

    /**
     * The tags in a folder and everything below it that a folder that is put over it would
     * replace with its own. [restore] puts them back afterwards.
     */
    suspend fun beforeOverwriting(from: Place, to: Place): List<Pair<Place, TagTable>> {
        val found = mutableListOf<Pair<Place, TagTable>>()
        val inside = ArrayDeque(listOf(""))
        while (inside.isNotEmpty()) {
            val path = inside.removeFirst()
            // What can't be read fails again when it is moved, and that is reported.
            val entries = attempt { backend.list(from.remote, joinPath(from.path, path)) }.getOrDefault(emptyList())
            if (entries.any(::isTagsFile)) {
                val there = Place(to.remote, joinPath(to.path, path))
                attempt { read(there.remote, there.path) }.getOrNull()?.takeIf { !it.isEmpty }?.let { found += there to it }
            }
            entries.filter { it.isDir }.mapTo(inside) { joinPath(path, it.name) }
        }
        return found
    }

    suspend fun restore(tables: List<Pair<Place, TagTable>>) {
        for ((folder, table) in tables) {
            attempt { editNow(folder.remote, folder.path, table.editsToAdd()) }
                .onFailure { _saved.tryEmit(SavedTags(folder, Result.failure(it))) }
        }
    }

    private companion object {
        const val MAX_BYTES = 32L * 1024 * 1024
        const val ONLY_BUCKETS = "the folders here are buckets, and there is no place for a file next to them"
        const val CALM_MS = 800L
    }
}
