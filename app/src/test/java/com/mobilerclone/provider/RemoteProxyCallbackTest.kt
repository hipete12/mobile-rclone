package com.mobilerclone.provider

import com.mobilerclone.ui.FakeRcloneBackend
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class RemoteProxyCallbackTest {
    @Test
    fun seekableReadsAndHandleCleanup() = runBlocking {
        val fake = FakeRcloneBackend()
        val handle = fake.openHandle("local", "Movies/demo.mp4")
        val callback = RemoteProxyCallback(fake, handle.handleId, handle.size)

        assertEquals(2048L, callback.onGetSize())

        // Sequential chunk read
        val buf1 = ByteArray(128)
        assertEquals(128, callback.onRead(0, 128, buf1))
        assertArrayEquals(ByteArray(128) { it.toByte() }, buf1)

        // Random mid-file seek
        val buf2 = ByteArray(64)
        assertEquals(64, callback.onRead(1000, 64, buf2))
        assertArrayEquals(ByteArray(64) { (1000 + it).toByte() }, buf2)

        // Past EOF returns 0 bytes
        val buf3 = ByteArray(32)
        assertEquals(0, callback.onRead(2048, 32, buf3))

        assertTrue(fake.openHandles.containsKey(handle.handleId))
        callback.onRelease()
        assertFalse(fake.openHandles.containsKey(handle.handleId))
    }
}
