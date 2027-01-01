package com.mobilerclone.rclone

import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import kotlin.concurrent.thread
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.withContext
import kotlinx.serialization.Serializable
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json

/**
 * Calls of the engine that last as long as a file transfer. The engine starts them, and only one
 * thread waits for all of their results. So any number of transfers leaves threads for the rest.
 */
internal class StartedCalls(private val callNative: (method: String, payload: String) -> String) {
    @Serializable
    private class Request(val id: Long, val method: String, val payload: String)

    @Serializable
    private class Finished(val id: Long, val response: String)

    @Serializable
    private class Envelope<T>(val ok: Boolean, val data: T? = null, val error: String? = null)

    @Serializable
    private class Started(val started: Boolean = true)

    private val json = Json { ignoreUnknownKeys = true }
    private val nextId = AtomicLong()
    private val waiting = ConcurrentHashMap<Long, CompletableDeferred<String>>()
    private val collecting = AtomicBoolean()

    /** Returns the raw answer. Like every call of the engine, it can't be left before it is over. */
    suspend fun call(method: String, payload: String): String = withContext(NonCancellable) {
        if (collecting.compareAndSet(false, true)) thread(name = "rclone-results", isDaemon = true) { collect() }
        val id = nextId.incrementAndGet()
        val result = CompletableDeferred<String>()
        waiting[id] = result
        try {
            withContext(Dispatchers.IO) {
                val raw = callNative("start_call", json.encodeToString(Request(id, method, payload)))
                val answer = json.decodeFromString<Envelope<Started>>(raw)
                if (!answer.ok) throw RcloneException(answer.error ?: "Unable to start $method")
            }
            result.await()
        } finally {
            waiting.remove(id)
        }
    }

    private fun collect() {
        while (true) {
            try {
                val answer = json.decodeFromString<Envelope<Finished>>(callNative("finished_call", "{}"))
                val done = answer.data ?: throw RcloneException(answer.error ?: "No result")
                waiting[done.id]?.complete(done.response)
            } catch (_: Throwable) {
                // Also when the memory is full for a moment: without this thread no transfer ever ends.
                Thread.sleep(1000)
            }
        }
    }
}
