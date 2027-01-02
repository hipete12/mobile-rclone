package com.mobilerclone.cache

import android.graphics.Bitmap
import androidx.test.core.app.ApplicationProvider
import com.mobilerclone.rclone.RcloneBackend
import com.mobilerclone.ui.FakeRcloneBackend
import java.io.File
import java.nio.file.Files
import java.util.Base64
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.Json
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.GraphicsMode

@RunWith(RobolectricTestRunner::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class ImageFingerprintTest {

    /** The same picture is in `fingerprint.rs`. */
    private fun drawn(w: Int, h: Int) = IntArray(w * h) { i ->
        val x = i % w * 640 / w
        val y = i / w * 480 / h
        val hill = 240 + (x - 200) * (x - 200) / 400 - x / 4
        val (r, g, b) = when {
            y > hill -> Triple(40 + x / 8, 120 + y / 10, 60)
            (x - 480) * (x - 480) + (y - 110) * (y - 110) < 3600 -> Triple(250, 230, 120)
            else -> Triple(200 - y / 3, 170 - y / 4, 150 + x / 7)
        }
        (0xff shl 24) or ((r and 0xff) shl 16) or ((g and 0xff) shl 8) or (b and 0xff)
    }

    private fun jpeg(file: File, w: Int, h: Int, quality: Int = 95) = file.apply {
        val bitmap = Bitmap.createBitmap(drawn(w, h), w, h, Bitmap.Config.ARGB_8888)
        outputStream().use { bitmap.compress(Bitmap.CompressFormat.JPEG, quality, it) }
    }

    private fun differentBits(a: String, b: String): Int {
        val (x, y) = listOf(a, b).map { Base64.getDecoder().decode(it) }
        return (0 until 48).sumOf { ((x[it].toInt() xor y[it].toInt()) and 0xff).countOneBits() }
    }

    @Test
    fun bothAppsMakeTheSameFingerprint() {
        assertEquals(EXPECTED, ImageFingerprint.of(drawn(640, 480), 640, 480))
    }

    @Test
    fun picturesWithNothingInThemHaveNoFingerprint() {
        val red = IntArray(300 * 300) { 0xffc80a0a.toInt() }
        assertEquals("", ImageFingerprint.of(red, 300, 300))
        assertEquals("", ImageFingerprint.of(IntArray(300 * 300), 300, 300))
        assertEquals("", ImageFingerprint.of(drawn(16, 12), 16, 12))
    }

    @Test
    fun fingerprintsAreSavedNextToTheCopiesAndKeepTheOthers() = runBlocking {
        val dir = Files.createTempDirectory("prints").toFile()
        val fake = FakeRcloneBackend()
        val backend = object : RcloneBackend by fake {
            override suspend fun downloadLocal(remote: String, path: String, destLocalPath: String): Long {
                val bytes = fake.files.getValue(remote).getValue(path)!!
                File(destLocalPath).writeBytes(bytes)
                return bytes.size.toLong()
            }

            override suspend fun uploadLocal(localPath: String, remote: String, path: String) {
                synchronized(fake) { fake.files.getValue(remote)[path] = File(localPath).readBytes() }
            }
        }
        val remote = fake.files.getOrPut("cloud") { linkedMapOf() }
        remote["trip"] = null
        remote["trip/a.jpg"] = jpeg(File(dir, "a.jpg"), 640, 480).readBytes()
        remote["trip/b.jpg"] = jpeg(File(dir, "b.jpg"), 320, 240, 60).readBytes()
        remote["trip/c.jpg"] = "not a picture".toByteArray()
        val context = ApplicationProvider.getApplicationContext<android.content.Context>()
        val manager = FolderMediaCacheManager(backend, AndroidMediaCompressor(context), File(dir, "work"))
        val config = MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("cloud")))
        suspend fun sync() = manager.syncFolder("cloud", "trip", backend.list("cloud", "trip"), config)
        fun saved(): PrintFile {
            val raw = remote.getValue("trip/.img/fingerprints/v1.json")!!
            return Json.decodeFromString(raw.decodeToString())
        }

        sync()
        assertEquals(setOf("a.jpg", "b.jpg"), saved().images.keys)
        val a = saved().images.getValue("a.jpg")
        assertEquals(640 to 480, a.width to a.height)
        assertTrue(backend.list("cloud", "trip").filter { it.name == "a.jpg" }.all(a::describes))
        assertTrue(differentBits(EXPECTED, a.print) <= 12)
        assertTrue(differentBits(EXPECTED, saved().images.getValue("b.jpg").print) <= 20)

        // A new picture is added to what another device may have saved.
        val other = """{"images":{"z.jpg":{"size":1,"time":2,"made":3,"print":""}}}"""
        remote["trip/.img/fingerprints/v1.json"] = other.toByteArray()
        remote["trip/d.jpg"] = jpeg(File(dir, "d.jpg"), 400, 300).readBytes()
        sync()
        assertEquals(setOf("d.jpg", "z.jpg"), saved().images.keys)
        // Looking after the folder leaves the fingerprints alone, also without new pictures.
        sync()
        assertEquals(setOf("d.jpg", "z.jpg"), saved().images.keys)
        assertTrue(backend.list("cloud", "trip/.img").any { it.name == "fingerprints" && it.isDir })
        dir.deleteRecursively()
        Unit
    }

    private companion object {
        const val EXPECTED = "AgMDYIACAwH5////xwMBAAAAAAwADgAGAAYADBwAMABAAAAQABgADAAGAAYAAwADmY+drJnIP5hBW4GB"
    }
}
