package com.mobilerclone.cache

import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock

/**
 * Lets pictures be decoded at the same time as long as they fit into [megabytes] together. Android ends
 * an app that takes too much memory. What needs more than everything there is runs alone.
 */
internal class MemoryBudget(private val megabytes: Int) {
    private val free = Semaphore(megabytes)

    /** One after the other, or two that got a part each would wait for each other for good. */
    private val turn = Mutex()

    suspend fun <T> use(bytes: Long, block: suspend () -> T): T {
        val needed = (bytes / (1024 * 1024) + 1).coerceIn(1, megabytes.toLong()).toInt()
        var taken = 0
        try {
            turn.withLock {
                while (taken < needed) {
                    free.acquire()
                    taken++
                }
            }
            return block()
        } finally {
            repeat(taken) { free.release() }
        }
    }
}
