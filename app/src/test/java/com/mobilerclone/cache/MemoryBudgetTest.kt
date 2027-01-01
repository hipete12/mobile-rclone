package com.mobilerclone.cache

import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MemoryBudgetTest {
    @Test
    fun `pictures share the memory and a huge one runs alone`() = runBlocking {
        val budget = MemoryBudget(100)
        val used = AtomicInteger()
        val most = AtomicInteger()
        val done = AtomicInteger()
        withTimeout(20_000) {
            val sizes = List(200) { listOf(5, 30, 60, 100_000)[it % 4] }
            for (mb in sizes) launch(Dispatchers.Default) {
                val counted = minOf(mb + 1, 100)
                budget.use(mb * 1024L * 1024L) {
                    most.accumulateAndGet(used.addAndGet(counted), ::maxOf)
                    delay(1)
                    used.addAndGet(-counted)
                }
                done.incrementAndGet()
            }
        }
        assertTrue("${most.get()} MB", most.get() in 90..100)
        assertEquals(200, done.get())
    }
}
