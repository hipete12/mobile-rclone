package com.mobilerclone.ui.video

import android.content.Context
import android.net.Uri
import android.view.SurfaceView
import androidx.annotation.OptIn
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.VideoSize
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultLoadControl
import androidx.media3.exoplayer.ExoPlayer

/** What the player screen needs of a player. Its properties are Compose state. */
@Stable
interface VideoPlayback {
    /** The user wants the video to play, also while it still loads. */
    val playing: Boolean
    val loading: Boolean
    val ended: Boolean
    val positionMs: Long

    /** 0 while it is unknown. */
    val durationMs: Long

    /** The player has everything up to here. */
    val bufferedMs: Long
    val error: String?

    fun play()
    fun pause()
    fun seekTo(positionMs: Long)
    fun retry()

    /** Reads the position again. Called several times a second while it is shown. */
    fun refresh()
    fun release()

    @Composable
    fun Picture(modifier: Modifier)
}

/** Makes the player for a stream address and a position to start at. Tests replace it. */
val LocalVideoPlayback = staticCompositionLocalOf<(Context, String, Long) -> VideoPlayback> { ::ExoPlayback }

/** Plays with the decoders of the phone. */
@OptIn(UnstableApi::class)
class ExoPlayback(context: Context, url: String, startMs: Long) : VideoPlayback, Player.Listener {
    // The stream server on this phone already loads ahead, so the player itself keeps only little.
    private val player = ExoPlayer.Builder(context)
        .setLoadControl(
            DefaultLoadControl.Builder()
                .setBufferDurationsMs(5_000, 15_000, 500, 1_000)
                .setTargetBufferBytes(24 * 1024 * 1024)
                .setPrioritizeTimeOverSizeThresholds(false)
                .build()
        )
        .setAudioAttributes(
            AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build(),
            // Pauses for calls and other players.
            true
        )
        .setHandleAudioBecomingNoisy(true)
        .build()

    override var playing by mutableStateOf(true)
        private set
    override var loading by mutableStateOf(true)
        private set
    override var ended by mutableStateOf(false)
        private set
    override var positionMs by mutableLongStateOf(startMs)
        private set
    override var durationMs by mutableLongStateOf(0L)
        private set
    override var bufferedMs by mutableLongStateOf(startMs)
        private set
    override var error by mutableStateOf<String?>(null)
        private set
    private var aspect by mutableFloatStateOf(0f)

    init {
        player.addListener(this)
        player.setMediaItem(MediaItem.fromUri(Uri.parse(url)), startMs)
        player.playWhenReady = true
        player.prepare()
    }

    override fun play() {
        if (ended) player.seekTo(0)
        player.play()
    }

    override fun pause() = player.pause()

    override fun seekTo(positionMs: Long) {
        player.seekTo(if (durationMs > 0) positionMs.coerceIn(0, durationMs) else positionMs.coerceAtLeast(0))
        refresh()
    }

    override fun retry() {
        error = null
        player.prepare()
        player.play()
    }

    override fun refresh() {
        positionMs = player.currentPosition
        bufferedMs = player.bufferedPosition
        durationMs = player.duration.takeIf { it != C.TIME_UNSET } ?: 0
    }

    override fun release() {
        player.removeListener(this)
        player.release()
    }

    override fun onEvents(player: Player, events: Player.Events) {
        playing = player.playWhenReady && player.playbackState != Player.STATE_ENDED
        loading = player.playbackState == Player.STATE_BUFFERING
        ended = player.playbackState == Player.STATE_ENDED
        refresh()
    }

    override fun onVideoSizeChanged(videoSize: VideoSize) {
        if (videoSize.width > 0 && videoSize.height > 0) {
            aspect = videoSize.width * videoSize.pixelWidthHeightRatio / videoSize.height
        }
    }

    override fun onPlayerError(error: PlaybackException) {
        this.error = when (error.errorCode) {
            in PlaybackException.ERROR_CODE_IO_UNSPECIFIED until PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED ->
                "The connection to the storage was lost or the file can't be read."
            else -> "The file may be damaged, or in a format that this phone can't play."
        }
    }

    @Composable
    override fun Picture(modifier: Modifier) {
        AndroidView(
            factory = { SurfaceView(it).also(player::setVideoSurfaceView) },
            onRelease = player::clearVideoSurfaceView,
            modifier = if (aspect > 0) modifier.aspectRatio(aspect) else modifier
        )
    }
}
