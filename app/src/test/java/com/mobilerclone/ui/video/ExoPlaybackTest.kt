package com.mobilerclone.ui.video

import android.net.Uri
import androidx.media3.test.utils.robolectric.ShadowMediaCodecConfig
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import android.os.Looper
import java.io.File
import java.util.concurrent.TimeUnit

/** Plays a real file. Only the decoders of the phone are replaced. */
@RunWith(RobolectricTestRunner::class)
class ExoPlaybackTest {
    @get:Rule
    val codecs: ShadowMediaCodecConfig = ShadowMediaCodecConfig.forAllSupportedMimeTypes()

    private val clip = File(RuntimeEnvironment.getApplication().cacheDir, "clip.mp4")
    private val made = mutableListOf<ExoPlayback>()

    @Before
    fun copyClip() {
        javaClass.getResourceAsStream("/clip.mp4")!!.use { from -> clip.outputStream().use(from::copyTo) }
    }

    @After
    fun release() = made.forEach { it.release() }

    private fun open(file: File, startMs: Long = 0) =
        ExoPlayback(RuntimeEnvironment.getApplication(), Uri.fromFile(file).toString(), startMs).also { made += it }

    /** Lets time pass in small steps, as the player does its work on another thread. */
    private fun ExoPlayback.until(what: String, done: ExoPlayback.() -> Boolean) {
        repeat(4000) {
            shadowOf(Looper.getMainLooper()).idleFor(10, TimeUnit.MILLISECONDS)
            refresh()
            if (done()) return
            Thread.sleep(1)
        }
        throw AssertionError("never happened: $what (at $positionMs of $durationMs, loading $loading, error $error)")
    }

    @Test
    fun playsPausesSeeksAndEnds() {
        val video = open(clip)
        assertTrue(video.playing && video.loading)
        video.until("playing") { !loading && positionMs > 500 }
        assertEquals(12_000f, video.durationMs.toFloat(), 200f)
        assertTrue(video.bufferedMs > video.positionMs)

        video.pause()
        shadowOf(Looper.getMainLooper()).idle()
        assertFalse(video.playing)
        val paused = video.positionMs
        shadowOf(Looper.getMainLooper()).idleFor(1, TimeUnit.SECONDS)
        video.refresh()
        assertEquals(paused.toFloat(), video.positionMs.toFloat(), 100f)

        video.seekTo(-5_000)
        assertEquals(0, video.positionMs)
        video.seekTo(9_000)
        video.play()
        video.until("playing after the seek") { !loading && positionMs in 9_100..11_000 }
        video.until("the end") { ended }
        assertFalse(video.playing)
        video.play()
        video.until("playing again from the start") { !ended && playing && positionMs in 100..3_000 }
    }

    @Test
    fun startsWhereTheOtherCopyWas() {
        val video = open(clip, startMs = 6_000)
        assertEquals(6_000, video.positionMs)
        video.until("playing") { !loading && positionMs > 6_200 }
        assertTrue(video.positionMs < 9_000)
    }

    @Test
    fun tellsWhatIsWrongAndCanTryAgain() {
        val broken = File(clip.parentFile, "broken.mp4").apply { writeText("not a video") }
        val bad = open(broken)
        bad.until("an error") { error != null }
        assertTrue(bad.error!!.contains("damaged"))

        val missing = File(clip.parentFile, "later.mp4").apply { delete() }
        val lost = open(missing)
        lost.until("an error") { error != null }
        assertTrue(lost.error!!.contains("connection"))
        clip.copyTo(missing)
        lost.retry()
        lost.until("playing after a retry") { error == null && positionMs > 300 }
    }
}
