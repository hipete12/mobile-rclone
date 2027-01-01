package com.mobilerclone.cache

import com.mobilerclone.cache.WriteRefusal.FULL
import com.mobilerclone.cache.WriteRefusal.NOT_ALLOWED
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class WriteRefusalsTest {
    @Test
    fun `only real refusals count`() {
        val cases = listOf(
            "googleapi: Error 403: User Rate Limit Exceeded., userRateLimitExceeded" to null,
            "googleapi: Error 403: Quota exceeded for quota metric 'Queries', rateLimitExceeded" to null,
            "googleapi: Error 403: The user's Drive storage quota has been exceeded., storageQuotaExceeded" to FULL,
            "googleapi: Error 403: The user does not have sufficient permissions for this file., insufficientFilePermissions" to NOT_ALLOWED,
            "googleapi: Error 403: Request had insufficient authentication scopes., insufficientPermissions" to NOT_ALLOWED,
            "AccessDenied: Access Denied\n\tstatus code: 403, request id: 1" to NOT_ALLOWED,
            "http remotes are read only" to NOT_ALLOWED,
            "405 Method Not Allowed" to NOT_ALLOWED,
            "507 Insufficient Storage" to FULL,
            "sftp: \"Permission denied\" (SSH_FX_PERMISSION_DENIED)" to NOT_ALLOWED,
            "IMG_20240403.jpg: i/o timeout" to null,
            "read tcp 10.0.0.1:4055: connection reset by peer" to null,
            "403 Forbidden" to NOT_ALLOWED,
            "503 Slow Down: access denied for now, try again" to null
        )
        for ((message, expected) in cases) assertEquals(message, expected, WriteRefusals.classify(message))
        assertNull(WriteRefusals.classify("photos/read only/a.jpg: timeout", listOf("a.jpg", "photos/read only")))
    }

    @Test
    fun `a refusal is about a folder and passes`() {
        var now = 1_000L
        val places = WriteRefusals { now }
        places.failed("cloud", "shared", "permission denied")
        assertEquals(NOT_ALLOWED, places.find("cloud", "shared"))
        assertNull(places.find("cloud", "mine"))
        now += WriteRefusals.KEPT_MILLIS + 1
        assertNull(places.find("cloud", "shared"))

        // One file that is refused among others says nothing about the folder.
        places.worked("cloud", "mine")
        places.failed("cloud", "mine", "permission denied")
        assertNull(places.find("cloud", "mine"))

        // Three folders speak for the whole storage, unless one could be written to.
        for (folder in listOf("a", "b", "c")) places.failed("cloud", folder, "permission denied")
        assertNull(places.find("cloud", "new"))
        for (folder in listOf("a", "b", "c")) {
            assertNull(places.find("web", "new"))
            places.failed("web", folder, "http remotes are read only")
        }
        assertEquals(NOT_ALLOWED, places.find("web", "new"))
        places.failed("cloud", "a", "insufficient_space")
        assertEquals(FULL, places.find("cloud", "mine"))
        places.forget("cloud")
        places.forget("web")
        assertNull(places.find("cloud", "a"))
        assertNull(places.find("web", "new"))
    }
}
