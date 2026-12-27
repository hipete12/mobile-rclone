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

    external fun callJson(method: String, payload: String): String
    external fun readHandleBytes(handleId: Long, offset: Long, length: Int): ByteArray?
}
