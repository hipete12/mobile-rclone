package com.mobilerclone.ui.remotes

import org.junit.Assert.assertEquals
import org.junit.Test

class RemoteTextTest {
    @Test
    fun optionLabelsAreReadable() {
        mapOf(
            "access_key_id" to "Access key ID",
            "secret_access_key" to "Secret access key",
            "pass" to "Password",
            "sse_kms_key_id" to "SSE KMS key ID",
            "dir_cache_time" to "Folder cache time",
            "endpoint" to "Endpoint"
        ).forEach { (key, label) -> assertEquals(label, optionLabel(key)) }
    }

    @Test
    fun helpIsTheFirstParagraph() {
        assertEquals("Endpoint for S3 API.", firstParagraph("Endpoint for S3 API.\n\nRequired when using an S3 clone."))
        assertEquals("One sentence over two lines.", firstParagraph("One sentence\nover two lines.\n"))
        assertEquals("Object storage", sentenceCase("Object Storage"))
    }
}
