package com.mobilerclone.rclone

import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.long
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonObject
import org.junit.Assert.assertEquals
import org.junit.Test

class StartedCallsTest {
    @Test
    fun `a thousand calls wait on one thread and get their own answers`() = runBlocking {
        val started = LinkedBlockingQueue<Pair<Long, String>>()
        val finished = LinkedBlockingQueue<String>()
        val collectors = AtomicInteger()
        val calls = StartedCalls { method, payload ->
            when (method) {
                "start_call" -> {
                    val request = Json.parseToJsonElement(payload).jsonObject
                    started += request.getValue("id").jsonPrimitive.long to request.getValue("payload").jsonPrimitive.content
                    """{"ok":true,"data":{"started":true}}"""
                }
                else -> {
                    assertEquals(1, collectors.incrementAndGet())
                    finished.take().also { collectors.decrementAndGet() }
                }
            }
        }
        withTimeout(10_000) {
            val answers = (1..1000).map { async { calls.call("upload_local", "file $it") } }
            while (started.size < 1000) delay(5)
            // They end in another order.
            for ((id, payload) in started.shuffled()) {
                finished += buildJsonObject {
                    put("ok", true)
                    putJsonObject("data") {
                        put("id", id)
                        put("response", "done: $payload")
                    }
                }.toString()
            }
            assertEquals((1..1000).map { "done: file $it" }, answers.awaitAll())
        }
    }

    @Test
    fun `a call that can't be started fails`() = runBlocking {
        val calls = StartedCalls { method, _ ->
            if (method == "start_call") """{"ok":false,"error":"no engine"}""" else LinkedBlockingQueue<String>().take()
        }
        assertEquals("no engine", runCatching { calls.call("upload_local", "{}") }.exceptionOrNull()?.message)
    }

    @Test(timeout = 20_000)
    fun `results still arrive after the memory was full for a moment`() = runBlocking {
        val started = LinkedBlockingQueue<Long>()
        val isFull = AtomicBoolean(true)
        val calls = StartedCalls { method, payload ->
            if (method == "start_call") {
                started += Json.parseToJsonElement(payload).jsonObject.getValue("id").jsonPrimitive.long
                """{"ok":true,"data":{"started":true}}"""
            } else {
                if (isFull.getAndSet(false)) throw OutOfMemoryError("No memory for the answer")
                """{"ok":true,"data":{"id":${started.take()},"response":"done"}}"""
            }
        }
        assertEquals("done", calls.call("upload_local", "{}"))
    }
}
