package com.mobilerclone.cache

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class WorkQueueTest {
    private fun files(pictures: Int, videos: Int = 0) =
        (List(pictures) { "$it.jpg" } + List(videos) { "$it.mp4" }).map { FolderMediaCacheManager.mediaEntry(it) }

    private fun WorkQueue.names() = generateSequence { take() }.map { it.name }

    @Test
    fun everyFileComesOnceAndPicturesComeFirst() {
        for ((pictures, videos) in listOf(50 to 9, 1 to 0, 0 to 3, 0 to 0)) {
            for (spread in listOf(true, false)) {
                val files = files(pictures, videos)
                val order = WorkQueue(files, spread).names().toList()
                assertEquals(files.size, order.size)
                assertEquals(files.map { it.name }.toSet(), order.toSet())
                assertTrue("$order", order.take(pictures).all { it.endsWith(".jpg") })
            }
        }
    }

    @Test
    fun aFolderGoesMostlyFromTopToBottom() {
        val first = WorkQueue(files(40), false).names().take(12).toList()
        assertTrue("$first", (0 until 9).all { "$it.jpg" in first })
    }

    /** Clients that are equally fast and tell each other every 8 files what they have done. */
    private fun takenBy(clients: Int, count: Int): Int {
        val files = files(count)
        val queues = List(clients) { WorkQueue(files, true) }
        val done = HashSet<String>()
        var taken = 0
        while (queues.any { it.size > 0 }) {
            val every = (queues[0].size / 8).coerceIn(1, 8)
            for (queue in queues) queue.names().take(every).forEach { taken++; done += it }
            for (queue in queues) queue.dropDone { it.name in done }
        }
        assertEquals(count, done.size)
        return taken
    }

    @Test
    fun clientsKeepOutOfEachOthersWay() {
        for ((clients, most) in listOf(1 to 1000, 2 to 1020, 3 to 1040)) {
            val average = List(20) { takenBy(clients, 1000) }.average()
            assertTrue("$clients clients: $average", average <= most)
        }
    }

    @Test
    fun clientsInTheSamePlacePartAgain() {
        // After a round without news each one goes on in one of 1000 places.
        val same = (1..20).count {
            val (a, b) = List(2) {
                WorkQueue(files(1000), true).apply { take(); dropDone { false } }.take()!!.name
            }
            a == b
        }
        assertTrue("$same", same < 5)
    }
}
