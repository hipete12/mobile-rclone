package com.mobilerclone.rclone

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RcloneConfigHelperTest {
    @Test
    fun remoteNameValidation() {
        assertTrue(RcloneConfigHelper.isValidRemoteName("local"))
        assertTrue(RcloneConfigHelper.isValidRemoteName("custom-s3_01.prod"))
        assertFalse(RcloneConfigHelper.isValidRemoteName(""))
        assertFalse(RcloneConfigHelper.isValidRemoteName("bad/name"))
        assertFalse(RcloneConfigHelper.isValidRemoteName("bad name"))
        assertFalse(RcloneConfigHelper.isValidRemoteName("-leading-dash"))
    }

    @Test
    fun customEndpointUrlValidation() {
        assertNull(RcloneConfigHelper.validateEndpointUrl(""))
        assertNull(RcloneConfigHelper.validateEndpointUrl("http://127.0.0.1:9000"))
        assertNull(RcloneConfigHelper.validateEndpointUrl("https://s3.custom.internal:9443/bucket"))
        assertNotNull(RcloneConfigHelper.validateEndpointUrl("ftp://files.example.com"))
        assertNotNull(RcloneConfigHelper.validateEndpointUrl("http:///missing-host"))
        assertNotNull(RcloneConfigHelper.validateEndpointUrl("not a valid uri :::"))
    }

    @Test
    fun previewCustomMultiRemoteRcloneConf() {
        val conf = """
            # Custom lab config
            [minio-local]
            type = s3
            provider = Other
            endpoint = http://10.0.0.5:9000
            access_key_id = minioadmin
            secret_access_key = miniosecret

            ; Nextcloud WebDAV endpoint
            [nextcloud]
            type = webdav
            url = https://cloud.internal/remote.php/dav/files/alice/
            user = alice
            pass = obscuredpass

            [vault]
            type = crypt
            remote = minio-local:archive/encrypted
            password = obscured1
            password2 = obscured2
        """.trimIndent()

        val sections = RcloneConfigHelper.previewRcloneConf(conf)
        assertEquals(3, sections.size)
        assertEquals("minio-local", sections[0].name)
        assertEquals("s3", sections[0].type)
        assertEquals("http://10.0.0.5:9000", sections[0].endpoint)

        assertEquals("nextcloud", sections[1].name)
        assertEquals("webdav", sections[1].type)
        assertEquals("https://cloud.internal/remote.php/dav/files/alice/", sections[1].endpoint)

        assertEquals("vault", sections[2].name)
        assertEquals("crypt", sections[2].type)
        assertEquals("minio-local:archive/encrypted", sections[2].endpoint)
    }

    @Test
    fun previewRcloneConfHandlesBomCommentsAndCaseInsensitiveKeys() {
        val conf = "\uFEFF[gdrive_1\u200B] # primary\r\nType = drive\r\nscope = drive\r\n\r\n[gdrive_crypt]\r\ntype = crypt\r\nRemote = gdrive_1:rclone\r\n"
        val sections = RcloneConfigHelper.previewRcloneConf(conf)
        assertEquals(2, sections.size)
        assertEquals("gdrive_1", sections[0].name)
        assertEquals("drive", sections[0].type)
        assertEquals("gdrive_crypt", sections[1].name)
        assertEquals("crypt", sections[1].type)
        assertEquals("gdrive_1:rclone", sections[1].endpoint)
    }

    @Test
    fun openStrategySelection() {
        assertEquals(
            OpenStrategy.IN_APP_TEXT_EDITOR,
            RcloneConfigHelper.chooseOpenStrategy(FileEntry("notes.md", "notes.md", 120, "text/markdown"))
        )
        assertEquals(
            OpenStrategy.IN_APP_TEXT_EDITOR,
            RcloneConfigHelper.chooseOpenStrategy(FileEntry("rclone.conf", "rclone.conf", 200, "application/octet-stream"))
        )
        assertEquals(
            OpenStrategy.HTTP_STREAM,
            RcloneConfigHelper.chooseOpenStrategy(FileEntry("movie.mp4", "movie.mp4", 900_000_000, "video/mp4"))
        )
        assertEquals(
            OpenStrategy.HTTP_STREAM,
            RcloneConfigHelper.chooseOpenStrategy(FileEntry("album.flac", "album.flac", 40_000_000, "audio/flac"))
        )
        assertEquals(
            OpenStrategy.PROXY_CONTENT_URI,
            RcloneConfigHelper.chooseOpenStrategy(FileEntry("manual.pdf", "manual.pdf", 4_000_000, "application/pdf"))
        )
        assertEquals(
            OpenStrategy.DOWNLOAD_CACHE,
            RcloneConfigHelper.chooseOpenStrategy(FileEntry("photo.jpg", "photo.jpg", 2_000_000, "image/jpeg"))
        )
        assertEquals(
            OpenStrategy.DOWNLOAD_CACHE,
            RcloneConfigHelper.chooseOpenStrategy(FileEntry("IMG_001.HEIC", "IMG_001.HEIC", 3_000_000, "application/octet-stream"))
        )
        assertEquals(
            OpenStrategy.DOWNLOAD_CACHE,
            RcloneConfigHelper.chooseOpenStrategy(FileEntry("backup.tar.gz", "backup.tar.gz", 10_000_000, "application/gzip"))
        )

        val key1 = RcloneConfigHelper.cacheKeyFileName("gdrive_crypt", FileEntry("my photo.jpg", "pics/my photo.jpg", 100, "image/jpeg", 5000))
        val key2 = RcloneConfigHelper.cacheKeyFileName("gdrive_crypt", FileEntry("my photo.jpg", "pics/my photo.jpg", 100, "image/jpeg", 5000))
        val key3 = RcloneConfigHelper.cacheKeyFileName("gdrive_crypt", FileEntry("my photo.jpg", "pics/my photo.jpg", 200, "image/jpeg", 5000))
        assertEquals(key1, key2)
        assertTrue(key1.endsWith("_my_photo.jpg"))
        assertFalse(key1 == key3)
    }

    @Test
    fun pathsBreadcrumbsAndDocumentIds() {
        assertEquals("docs/notes.md", RcloneConfigHelper.joinPath("docs/", "/notes.md"))
        assertEquals("docs", RcloneConfigHelper.parentPath("docs/notes.md"))
        assertEquals("", RcloneConfigHelper.parentPath("notes.md"))

        val crumbs = RcloneConfigHelper.breadcrumbs("s3-crypt", "media/2026/clips")
        assertEquals(
            listOf(
                "s3-crypt" to "",
                "media" to "media",
                "2026" to "media/2026",
                "clips" to "media/2026/clips"
            ),
            crumbs
        )

        val encoded = RcloneConfigHelper.encodeDocumentId("custom-s3", "/bucket/sub/video.mp4/")
        assertEquals("custom-s3::bucket/sub/video.mp4", encoded)
        assertEquals("custom-s3" to "bucket/sub/video.mp4", RcloneConfigHelper.decodeDocumentId(encoded))
        assertEquals("local" to "", RcloneConfigHelper.decodeDocumentId("local::"))
    }

    @Test
    fun imageEntryDetectionAndThumbnailCacheKeys() {
        assertTrue(RcloneConfigHelper.isImageEntry(FileEntry("sunset.jpg", "pics/sunset.jpg", 1024, "image/jpeg")))
        assertTrue(RcloneConfigHelper.isImageEntry(FileEntry("photo.HEIC", "pics/photo.HEIC", 2048, "application/octet-stream")))
        assertTrue(RcloneConfigHelper.isImageEntry(FileEntry("banner.avif", "banner.avif", 512, "application/octet-stream")))
        assertTrue(RcloneConfigHelper.isImageEntry(FileEntry("raw_no_ext", "raw_no_ext", 512, "image/png")))

        assertFalse(RcloneConfigHelper.isImageEntry(FileEntry("photos.jpg", "photos.jpg", 0, "inode/directory", isDir = true)))
        assertFalse(RcloneConfigHelper.isImageEntry(FileEntry("clip.mp4", "clip.mp4", 4096, "video/mp4")))
        assertFalse(RcloneConfigHelper.isImageEntry(FileEntry("readme.md", "readme.md", 128, "text/markdown")))

        val img = FileEntry("shot.png", "album/shot.png", 4096, "image/png", modTimeMillis = 123456L)
        val k1 = RcloneConfigHelper.thumbnailCacheKey("crypt-s3", img, 400)
        val k2 = RcloneConfigHelper.thumbnailCacheKey("crypt-s3", img, 400)
        val kDiffSize = RcloneConfigHelper.thumbnailCacheKey("crypt-s3", img, 960)
        val kDiffRemote = RcloneConfigHelper.thumbnailCacheKey("local", img, 400)
        val kDiffMod = RcloneConfigHelper.thumbnailCacheKey("crypt-s3", img.copy(modTimeMillis = 999999L), 400)

        assertEquals(32, k1.length)
        assertEquals(k1, k2)
        assertFalse(k1 == kDiffSize)
        assertFalse(k1 == kDiffRemote)
        assertFalse(k1 == kDiffMod)
    }

    @Test
    fun videoAndMediaCachePathGuards() {
        assertTrue(RcloneConfigHelper.isVideoEntry(FileEntry("movie.mp4", "movie.mp4", 1024, "video/mp4")))
        assertTrue(RcloneConfigHelper.isVideoEntry(FileEntry("clip.MKV", "clip.MKV", 1024, "application/octet-stream")))
        assertFalse(RcloneConfigHelper.isVideoEntry(FileEntry("videos.mp4", "videos.mp4", 0, "inode/directory", isDir = true)))
        assertFalse(RcloneConfigHelper.isVideoEntry(FileEntry("photo.jpg", "photo.jpg", 1024, "image/jpeg")))

        assertTrue(RcloneConfigHelper.isHiddenMediaCacheFolder(FileEntry(".img", "Photos/.img", 0, "inode/directory", isDir = true)))
        assertFalse(RcloneConfigHelper.isHiddenMediaCacheFolder(FileEntry(".img", "Photos/.img", 12, "text/plain", isDir = false)))

        for ((name, hidden) in listOf(".img" to true, ".mobile-rclone" to true, ".config" to false, "img" to false)) {
            assertEquals(name, hidden, RcloneConfigHelper.isHiddenAppFolder(FileEntry(name, name, 0, "inode/directory", isDir = true)))
        }

        assertTrue(RcloneConfigHelper.isInsideMediaCachePath(".img"))
        assertTrue(RcloneConfigHelper.isInsideMediaCachePath("Photos/.img"))
        assertTrue(RcloneConfigHelper.isInsideMediaCachePath("Photos/.img/sub"))
        assertFalse(RcloneConfigHelper.isInsideMediaCachePath("Photos/my.img.backup"))
        assertEquals("Photos/.img", RcloneConfigHelper.mediaCacheDirPath("Photos"))
        assertEquals(".img", RcloneConfigHelper.mediaCacheDirPath(""))
    }

    @Test
    fun documentIdsOfOtherAppsStayInTheirFolder() {
        for (id in listOf("cloud::granted/../secret", "cloud::..", "cloud::a/./b")) {
            assertTrue(id, runCatching { RcloneConfigHelper.decodeDocumentId(id) }.isFailure)
        }
        assertEquals("cloud" to "a..b/...", RcloneConfigHelper.decodeDocumentId("cloud::a..b/..."))
    }

    @Test
    fun pathsKeepTheSpacesOfNames() {
        assertEquals(" Trip /note .txt", RcloneConfigHelper.joinPath(" Trip ", "note .txt"))
        assertEquals(" Trip ", RcloneConfigHelper.parentPath(" Trip /note .txt"))
    }

    @Test
    fun namesForThisPhone() {
        assertEquals("a_b_c_.txt", RcloneConfigHelper.localFileName("a:b?c*.txt"))
        assertEquals("Ferien 🏖️.jpg", RcloneConfigHelper.localFileName("Ferien 🏖️.jpg"))
        assertEquals("_", RcloneConfigHelper.localFileName(".."))
        assertEquals("a (2).txt", RcloneConfigHelper.freeName("a.txt", setOf("a.txt", "a (1).txt")))
        assertEquals(".env (1)", RcloneConfigHelper.freeName(".env", setOf(".env")))
        assertEquals("b", RcloneConfigHelper.freeName("b", setOf("a")))
    }
}
