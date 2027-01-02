package com.mobilerclone.upload

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.RcloneConfigHelper.joinPath
import com.mobilerclone.rclone.RcloneConfigHelper.parentPath
import com.mobilerclone.tags.FileMove
import com.mobilerclone.tags.Place
import com.mobilerclone.tags.TAGS_FILE_NAME
import com.mobilerclone.tags.TagEdit
import com.mobilerclone.tags.TagKeeper
import com.mobilerclone.tags.TagTable
import com.mobilerclone.tags.rowName
import java.io.File

/** What these are called in one folder on this device. Names that differ only in what it can't store stay apart. */
internal fun localNames(entries: List<FileEntry>): List<Pair<FileEntry, String>> {
    val taken = HashSet<String>()
    return entries.map { it to RcloneConfigHelper.freeName(RcloneConfigHelper.localFileName(it.name), taken).also(taken::add) }
}

/**
 * Tags that go along with uploads and downloads. They are added to those that are there already, so a
 * `.tags.csv` is never replaced like other files.
 */
internal class TransferTags(private val keeper: TagKeeper, private val bridge: UploadSourceBridge) {
    fun isFor(item: UploadBatchItem): Boolean = item.remotePath.substringAfterLast('/') == TAGS_FILE_NAME

    /** For a `.tags.csv` in a folder that is transferred. Returns whether anything had to be written. */
    suspend fun transfer(batch: UploadBatch, item: UploadBatchItem, local: File): Boolean {
        val folder = parentPath(item.remotePath)
        if (!batch.isDownload) {
            val edits = TagTable.parse(local.readText()).editsToAdd()
            val before = keeper.read(batch.dstRemote, folder)
            if (before.with(edits) == before) return false
            keeper.editNow(batch.dstRemote, folder, edits)
            return true
        }
        val names = storedNames(batch, folder, parentPath(item.relativePath))
        val edits = keeper.read(batch.srcRemote, folder).editsToAdd().map { it.copy(file = names[it.file] ?: it.file) }
        return addToDevice(batch, parentPath(item.relativePath), edits, temporary = local)
    }

    /** The rows of a folder, and those for the names that its files and folders get on this device. */
    private fun storedNames(batch: UploadBatch, folder: String, local: String): Map<String, String> {
        val (from, to) = listOf(folder, local).map { if (it.isEmpty()) "" else "$it/" }
        fun row(path: String) = rowName(path.substringBefore('/'), isDir = '/' in path)
        return batch.items.filter { it.remotePath.startsWith(from) && it.relativePath.startsWith(to) }
            .associate { row(it.remotePath.removePrefix(from)) to row(it.relativePath.removePrefix(to)) }
    }

    /** For files and folders that were picked without the folder they are in. */
    suspend fun finish(batch: UploadBatch, temporary: File) {
        val files = batch.items.filter { it.status == UploadItemStatus.COMPLETED && '/' !in it.relativePath && !isFor(it) }
        when (batch.sourceKind) {
            UploadSourceKind.LOCAL_ENTRIES -> {
                val moves = files.map { FileMove(Place("local", it.localSourcePath), Place(batch.dstRemote, it.remotePath)) }
                val folders = batch.sourceLocalEntries.filter { it.isDir }.map {
                    FileMove(Place.tagged("local", it.path, true), Place.tagged(batch.dstRemote, joinPath(batch.dstDir, it.name), true))
                }
                keeper.carry(moves + folders.filter { it.from != it.to }, isCopy = true, replace = false)
            }
            UploadSourceKind.REMOTE_ENTRIES -> {
                // The rows on this device, by what they are for.
                val stored = files.associate { Place(batch.srcRemote, it.remotePath) to it.relativePath } +
                    localNames(batch.sourceRemoteEntries).filter { it.first.isDir }
                        .associate { (entry, name) -> Place.tagged(batch.srcRemote, entry.path, true) to rowName(name, true) }
                val edits = stored.keys.groupBy { it.folder }.flatMap { (folder, places) ->
                    val table = keeper.read(folder.remote, folder.path)
                    places.map { TagEdit.Add(stored.getValue(it), table.cells(it.name), replace = false) }
                }
                addToDevice(batch, "", edits.filter { it.cells.isNotEmpty() }, temporary)
            }
            // The files that Android lets us read don't include the one with their tags.
            UploadSourceKind.SAF_FILES, UploadSourceKind.SAF_TREE -> Unit
        }
    }

    private fun addToDevice(batch: UploadBatch, folder: String, edits: List<TagEdit>, temporary: File): Boolean {
        if (edits.isEmpty()) return false
        val path = joinPath(folder, TAGS_FILE_NAME)
        val isTree = batch.destTreeUri.isNotBlank()
        val target = File(batch.destLocalDirPath, path)
        val text = if (isTree) {
            bridge.readFromSafTree(batch.destTreeUri, path)?.decodeToString()
        } else {
            target.takeIf { it.exists() }?.readText()
        }
        val before = text?.let(TagTable::parse) ?: TagTable()
        val table = before.with(edits)
        if (table == before) return false
        if (isTree) {
            temporary.parentFile?.mkdirs()
            temporary.writeText(table.toCsv())
            bridge.copyFileToSafTree(temporary, batch.destTreeUri, path)
        } else {
            target.parentFile?.mkdirs()
            target.writeText(table.toCsv())
        }
        return true
    }
}
