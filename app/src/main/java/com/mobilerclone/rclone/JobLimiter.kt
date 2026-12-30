package com.mobilerclone.rclone

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.update

/** Limits how many files are converted at once. The limit can change at any time. */
internal class JobLimiter(limit: Int) {
    private data class Jobs(val limit: Int, val active: Int)

    private val jobs = MutableStateFlow(Jobs(limit, 0))

    fun setLimit(limit: Int) = jobs.update { it.copy(limit = limit.coerceAtLeast(1)) }

    suspend fun acquire() {
        while (true) {
            val free = jobs.first { it.active < it.limit }
            if (jobs.compareAndSet(free, free.copy(active = free.active + 1))) return
        }
    }

    fun release() = jobs.update { it.copy(active = it.active - 1) }
}
