package com.mobilerclone.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import com.mobilerclone.ui.video.VideoPlayback

/** Stands in for the player of the phone. It shows a sunset and stays where it is. */
class FakePlayback(val url: String, startMs: Long) : VideoPlayback {
    override var playing by mutableStateOf(true)
    override var loading by mutableStateOf(false)
    override var ended by mutableStateOf(false)
    override var positionMs by mutableLongStateOf(startMs)
    override var durationMs by mutableLongStateOf(DURATION)
    override val bufferedMs get() = minOf(positionMs + 15_000, durationMs)
    override var error by mutableStateOf<String?>(null)
    var released = false

    override fun play() { playing = true }
    override fun pause() { playing = false }
    override fun seekTo(positionMs: Long) { this.positionMs = positionMs.coerceIn(0, durationMs) }
    override fun retry() { error = null }
    override fun refresh() = Unit
    override fun release() { released = true }

    @Composable
    override fun Picture(modifier: Modifier) {
        val sky = Brush.verticalGradient(0f to Color(0xFFFFA978), 0.55f to Color(0xFFFBD5A8), 0.56f to Color(0xFF44597F), 1f to Color(0xFF20283D))
        Box(modifier.aspectRatio(16f / 9f).background(sky))
    }

    companion object {
        const val DURATION = 754_000L
    }
}
