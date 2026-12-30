package com.mobilerclone.rclone

object RcloneNative {
    @Volatile
    private var loaded = false

    @Synchronized
    fun ensureLoaded() {
        if (!loaded) {
            System.loadLibrary("rclonebridge")
            loaded = true
        }
    }

    fun callJson(method: String, payload: String): String =
        callJsonBytes(method.encodeToByteArray(), payload.encodeToByteArray())?.decodeToString()
            ?: throw OutOfMemoryError("No memory for the answer of $method")

    private external fun callJsonBytes(method: ByteArray, payload: ByteArray): ByteArray?
    external fun readHandleBytes(handleId: Long, offset: Long, length: Int): ByteArray?
}
