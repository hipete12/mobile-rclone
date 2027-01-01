package com.mobilerclone.upload

import com.mobilerclone.rclone.RcloneConfigHelper.joinPath
import com.mobilerclone.rclone.RcloneConfigHelper.parentPath
import com.mobilerclone.tags.FileMove
import com.mobilerclone.tags.Place
import com.mobilerclone.tags.TAGS_FILE_NAME
import com.mobilerclone.tags.TagEdit
import com.mobilerclone.tags.TagKeeper
import com.mobilerclone.tags.TagTable
import java.io.File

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
        val names = batch.items.filter { parentPath(it.remotePath) == folder }
            .associate { it.remotePath.substringAfterLast('/') to it.relativePath.substringAfterLast('/') }
        val edits = keeper.read(batch.srcRemote, folder).editsToAdd().map { it.copy(file = names[it.file] ?: it.file) }
        return addToDevice(batch, parentPath(item.relativePath), edits, temporary = local)
    }

    /** For files that were picked without their folder. */
    suspend fun finish(batch: UploadBatch, temporary: File) {
        val files = batch.items.filter { it.status == UploadItemStatus.COMPLETED && '/' !in it.relativePath && !isFor(it) }
        when (batch.sourceKind) {
            UploadSourceKind.LOCAL_ENTRIES -> keeper.carry(
                files.map { FileMove(Place("local", it.localSourcePath), Place(batch.dstRemote, it.remotePath)) },
                isCopy = true, replace = false
            )
            UploadSourceKind.REMOTE_ENTRIES -> {
                val edits = files.groupBy { parentPath(it.remotePath) }.flatMap { (folder, items) ->
                    val table = keeper.read(batch.srcRemote, folder)
                    items.map { TagEdit.Add(it.relativePath, table.cells(it.remotePath.substringAfterLast('/')), replace = false) }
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
