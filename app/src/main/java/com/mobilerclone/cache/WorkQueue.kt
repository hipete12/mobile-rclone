package com.mobilerclone.cache

import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import java.util.TreeMap
import kotlin.random.Random

/**
 * The files of a folder that are left. Pictures always come before videos, and have to be in front of
 * them in [files].
 *
 * They are taken from top to bottom. When other clients work on the same folder, each one goes on from
 * a place of its own. Where it meets files that another one has done, it continues in the largest part
 * that nobody has started.
 */
internal class WorkQueue(files: List<FileEntry>, private var spread: Boolean) {
    private val left = TreeMap<Int, FileEntry>().apply { files.forEachIndexed(::put) }

    /** The videos begin here. */
    private val pictures = files.count { RcloneConfigHelper.isImageEntry(it) }
    private var taken = 0

    /** The one after the last file, when spread. */
    private var next: Int? = null

    val size: Int @Synchronized get() = left.size

    /** Other clients work here too. */
    @Synchronized
    fun spread() {
        if (spread) return
        spread = true
        next = null
    }

    /**
     * Drops the files that are done already. Returns how many that were.
     *
     * Without any, the others may be in the same place and make the same copies. So this client goes
     * on somewhere else, which makes no difference if it is alone.
     */
    @Synchronized
    fun dropDone(isDone: (FileEntry) -> Boolean): Int {
        val before = left.size
        left.values.removeIf { isDone(it) }
        return (before - left.size).also { if (it == 0) next = null }
    }

    @Synchronized
    fun take(): FileEntry? {
        if (left.isEmpty()) return null
        val first = left.firstKey()
        val alike = left.headMap(if (first < pictures) pictures else Int.MAX_VALUE).keys
        taken++
        val place = when {
            spread -> next?.takeIf { it in alike } ?: jump(alike)
            taken % PICK_ANY_EVERY == 0 -> alike.elementAt(Random.nextInt(alike.size))
            else -> first
        }
        next = place + 1
        return left.remove(place)
    }

    /** Any of the longest part of [places] without a gap. */
    private fun jump(places: Set<Int>): Int {
        val starts = ArrayList<Int>()
        val lengths = ArrayList<Int>()
        for (i in places) {
            if (starts.isNotEmpty() && starts.last() + lengths.last() == i) {
                lengths[lengths.lastIndex]++
            } else {
                starts += i
                lengths += 1
            }
        }
        val longest = lengths.max()
        // Towards the end there are many of the same length. All clients would take the first one.
        val part = lengths.indices.filter { lengths[it] == longest }.random()
        return starts[part] + Random.nextInt(longest)
    }

    companion object {
        /**
         * One in this many files is not the next one but any of those that are left. Clients that
         * started at the same time and are equally fast would otherwise make the same copies without
         * noticing it.
         */
        const val PICK_ANY_EVERY = 4
    }
}
