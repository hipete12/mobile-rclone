package com.mobilerclone.ui.video

import android.content.pm.ActivityInfo
import android.content.res.Configuration
import androidx.activity.ComponentActivity
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.OpenInNew
import androidx.compose.material.icons.filled.Forward10
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Replay
import androidx.compose.material.icons.filled.Replay10
import androidx.compose.material.icons.outlined.Fullscreen
import androidx.compose.material.icons.outlined.FullscreenExit
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalAccessibilityManager
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleEventEffect
import com.mobilerclone.rclone.OpenStrategy
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.ListedTags
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.VideoPlayerState
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.AppTopBar
import com.mobilerclone.ui.components.BackButton
import com.mobilerclone.ui.components.BarAction
import com.mobilerclone.ui.components.EmptyState
import com.mobilerclone.ui.components.resolutionAction
import com.mobilerclone.ui.explorer.TagDialog
import com.mobilerclone.ui.explorer.TagIcon
import com.mobilerclone.ui.explorer.favoriteAction
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.MobileRcloneTheme
import kotlin.math.abs
import kotlinx.coroutines.delay

private const val SKIP_MS = 10_000L
private const val HIDE_AFTER_MS = 3_000L
private const val NOTE_MS = 700L

/** What a drag over the whole width moves, in videos that are longer than this. */
private const val DRAG_MS = 180_000L

/** Plays a video on black, in the dark colours whatever the theme of the app is. */
@Composable
fun VideoPlayerScreen(video: VideoPlayerState, state: MainUiState, controller: MainController) = MobileRcloneTheme(darkTheme = true) {
    val context = LocalContext.current
    val create = LocalVideoPlayback.current
    val url = video.stream?.url
    // Kept while the screen turns, replaced when the other copy of the video is loaded.
    val playback = remember(url) { url?.let { create(context, it, video.startMs) } }
    DisposableEffect(playback) { onDispose { playback?.release() } }
    LifecycleEventEffect(Lifecycle.Event.ON_STOP) {
        if (playback != null) {
            playback.pause()
            controller.rememberVideoPosition(playback.positionMs)
        }
    }
    LaunchedEffect(playback) {
        while (playback != null) {
            playback.refresh()
            delay(200)
        }
    }
    // Not turned off while something plays.
    val view = LocalView.current
    val awake = playback?.playing == true
    DisposableEffect(awake) {
        view.keepScreenOn = awake
        onDispose { view.keepScreenOn = false }
    }
    PlayerContent(video, state.tags, playback, controller)
}

@Composable
private fun PlayerContent(video: VideoPlayerState, tags: ListedTags, playback: VideoPlayback?, controller: MainController) {
    var showControls by remember { mutableStateOf(true) }
    var touches by remember { mutableIntStateOf(0) }
    // Where a drag would go to.
    var scrubMs by remember { mutableStateOf<Long?>(null) }
    var showTags by remember { mutableStateOf(false) }
    var note by remember { mutableStateOf<Pair<ImageVector, String>?>(null) }
    val error = video.error ?: playback?.error
    val position = { playback?.positionMs ?: video.startMs }

    val skip: (Long) -> Unit = { by ->
        playback?.seekTo(playback.positionMs + by)
        note = if (by < 0) Icons.Filled.Replay10 to "-10 s" else Icons.Filled.Forward10 to "+10 s"
        touches++
    }
    val toggle: () -> Unit = {
        if (playback != null) if (playback.playing) playback.pause() else playback.play()
        touches++
    }

    val hideAfter = LocalAccessibilityManager.current
        ?.calculateRecommendedTimeoutMillis(HIDE_AFTER_MS, containsControls = true) ?: HIDE_AFTER_MS
    val running = playback != null && playback.playing && !playback.loading && error == null
    LaunchedEffect(showControls, running, touches, scrubMs != null) {
        if (showControls && running && scrubMs == null) {
            delay(hideAfter)
            showControls = false
        }
    }
    LaunchedEffect(note, touches) {
        if (note != null) {
            delay(NOTE_MS)
            note = null
        }
    }
    val controlsVisible = showControls || error != null
    HideSystemBars(!controlsVisible)

    Box(Modifier.fillMaxSize().background(MaterialTheme.colorScheme.scrim)) {
        val currentSkip by rememberUpdatedState(skip)
        val currentToggle by rememberUpdatedState(toggle)
        Box(
            Modifier
                .fillMaxSize()
                .semantics { onClick(if (showControls) "Hide controls" else "Show controls") { showControls = !showControls; true } }
                .pointerInput(playback) {
                    detectTapGestures(
                        onTap = { showControls = !showControls },
                        onDoubleTap = { at ->
                            when {
                                at.x < size.width * 0.35f -> currentSkip(-SKIP_MS)
                                at.x > size.width * 0.65f -> currentSkip(SKIP_MS)
                                else -> currentToggle()
                            }
                        }
                    )
                }
                .pointerInput(playback) {
                    // Sideways: move through the video. Down: close it.
                    var from = 0L
                    var dx = 0f
                    var dy = 0f
                    var sideways: Boolean? = null
                    detectDragGestures(
                        onDragStart = {
                            from = playback?.positionMs ?: 0
                            dx = 0f
                            dy = 0f
                            sideways = null
                        },
                        onDragCancel = { scrubMs = null },
                        onDragEnd = {
                            scrubMs?.let { playback?.seekTo(it) }
                            scrubMs = null
                            if (sideways == false && dy > 120.dp.toPx()) controller.closeVideoPlayer()
                        }
                    ) { change, amount ->
                        change.consume()
                        dx += amount.x
                        dy += amount.y
                        val along = sideways ?: (abs(dx) > abs(dy)).also { sideways = it }
                        val duration = playback?.durationMs ?: 0
                        if (along && duration > 0) {
                            val moved = (dx / size.width * minOf(duration, DRAG_MS)).toLong()
                            scrubMs = (from + moved).coerceIn(0, duration)
                        }
                    }
                },
            contentAlignment = Alignment.Center
        ) {
            if (error == null) playback?.Picture(Modifier)
        }

        if (error != null) {
            PlayerError(
                error,
                onRetry = { if (video.error == null && playback != null) playback.retry() else controller.retryVideo() }
            )
        }

        val target = scrubMs
        val shown = note
        if (target != null) {
            val by = target - position()
            Note(null, "${formatClock(target)}  (${if (by < 0) "-" else "+"}${formatClock(abs(by))})", Modifier.align(Alignment.Center))
        } else if (shown != null && !controlsVisible) {
            Note(shown.first, shown.second, Modifier.align(Alignment.Center))
        }

        AnimatedVisibility(controlsVisible, Modifier.align(Alignment.TopCenter), enter = fadeIn(), exit = fadeOut()) {
            val prefersCopy = controller.state.value.mediaCacheConfig.prefersCopy(video = true)
            PlayerBar(video, prefersCopy, tags.isFavorite(video.entry), onToggleFavorite = {
                controller.tagging.toggleFavorite(video.entry)
                touches++
            }, onTags = {
                playback?.pause()
                showTags = true
            }, onSwitchCopy = { small -> controller.switchVideoCopy(small, position()) }, onOpenWith = {
                controller.closeVideoPlayer()
                controller.openFile(
                    video.entry,
                    forcedStrategy = OpenStrategy.HTTP_STREAM,
                    alwaysChoose = true,
                    forceOriginal = !video.showCopy
                )
            }, onClose = controller::closeVideoPlayer)
        }
        val busy = error == null && (playback == null || playback.loading)
        if (error == null && target == null) {
            AnimatedVisibility(controlsVisible, Modifier.align(Alignment.Center), enter = fadeIn(), exit = fadeOut()) {
                CentreButtons(playback, busy, onToggle = toggle, onSkip = skip)
            }
            if (busy && !controlsVisible && shown == null) {
                CircularProgressIndicator(Modifier.align(Alignment.Center).size(48.dp), strokeWidth = 3.dp)
            }
        }
        AnimatedVisibility(
            controlsVisible && error == null,
            Modifier.align(Alignment.BottomCenter),
            enter = fadeIn(),
            exit = fadeOut()
        ) {
            TimeControls(video, playback, scrubMs, onScrub = { scrubMs = it }, onSeek = {
                playback?.seekTo(it)
                scrubMs = null
                touches++
            })
        }
    }
    if (showTags) TagDialog(listOf(video.entry), tags, controller, onDismiss = { showTags = false })
}

@Composable
private fun PlayerError(message: String, onRetry: () -> Unit) = EmptyState(
    icon = AppIcons.Video,
    title = "This video can't be played",
    message = message,
    modifier = Modifier.padding(top = 56.dp),
    actionLabel = "Try again",
    actionIcon = Icons.Outlined.Refresh,
    onAction = onRetry
)

@Composable
private fun PlayerBar(
    video: VideoPlayerState,
    /** The user wants small copies, where there are some. */
    prefersCopy: Boolean,
    isFavorite: Boolean,
    onToggleFavorite: () -> Unit,
    onTags: () -> Unit,
    onSwitchCopy: (Boolean) -> Unit,
    onOpenWith: () -> Unit,
    onClose: () -> Unit
) {
    val scrim = MaterialTheme.colorScheme.scrim
    val shade = Brush.verticalGradient(0f to scrim.copy(alpha = 0.8f), 0.75f to scrim.copy(alpha = 0.7f), 1f to Color.Transparent)
    Column(Modifier.background(shade).padding(bottom = 24.dp)) {
        AppTopBar(
            title = video.entry.name,
            subtitle = listOfNotNull(
                if (video.showCopy) "Small copy" else if (video.copy == null && prefersCopy) "No small copy" else "Original",
                video.source.size.takeIf { it > 0 }?.let(RcloneConfigHelper::formatBytes)
            ).joinToString(", "),
            containerColor = Color.Transparent,
            navigationIcon = { BackButton(onClose, contentDescription = "Close player") },
            actions = listOfNotNull(
                if (video.copy != null) resolutionAction(original = !video.showCopy) { original -> onSwitchCopy(!original) } else null,
                favoriteAction(isFavorite, onToggleFavorite),
                BarAction(TagIcon, "Tags…", onTags),
                BarAction(Icons.AutoMirrored.Outlined.OpenInNew, "Open with…", onOpenWith)
            )
        )
    }
}

@Composable
private fun CentreButtons(playback: VideoPlayback?, busy: Boolean, onToggle: () -> Unit, onSkip: (Long) -> Unit) {
    // Back is left and ahead is right in every language, as on the time line.
    CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(24.dp)) {
            RoundButton(Icons.Filled.Replay10, "Back 10 seconds", 52.dp, enabled = playback != null) { onSkip(-SKIP_MS) }
            Box(contentAlignment = Alignment.Center) {
                val (icon, label) = when {
                    playback?.ended == true -> Icons.Filled.Replay to "Play again"
                    playback != null && !playback.playing -> Icons.Filled.PlayArrow to "Play"
                    else -> Icons.Filled.Pause to "Pause"
                }
                RoundButton(icon, label, 68.dp, enabled = playback != null, onClick = onToggle)
                if (busy) CircularProgressIndicator(Modifier.size(68.dp), strokeWidth = 3.dp)
            }
            RoundButton(Icons.Filled.Forward10, "Ahead 10 seconds", 52.dp, enabled = playback != null) { onSkip(SKIP_MS) }
        }
    }
}

@Composable
private fun RoundButton(icon: ImageVector, label: String, size: Dp, enabled: Boolean, onClick: () -> Unit) {
    val scheme = MaterialTheme.colorScheme
    IconButton(
        onClick = onClick,
        enabled = enabled,
        modifier = Modifier.size(size).clip(CircleShape).background(scheme.scrim.copy(alpha = 0.6f))
    ) {
        Icon(icon, label, Modifier.size(size * 0.5f), tint = scheme.onSurface.copy(alpha = if (enabled) 1f else 0.4f))
    }
}

/** The time line with the times, and the button for full screen. */
@Composable
private fun TimeControls(
    video: VideoPlayerState,
    playback: VideoPlayback?,
    scrubMs: Long?,
    onScrub: (Long) -> Unit,
    onSeek: (Long) -> Unit
) = CompositionLocalProvider(LocalLayoutDirection provides LayoutDirection.Ltr) {
    val scheme = MaterialTheme.colorScheme
    val duration = playback?.durationMs ?: 0
    val now = scrubMs ?: playback?.positionMs ?: video.startMs
    val insets = WindowInsets.systemBars.union(WindowInsets.displayCutout)
        .only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal)
    Column(
        Modifier
            .fillMaxWidth()
            .background(Brush.verticalGradient(listOf(Color.Transparent, scheme.scrim.copy(alpha = 0.85f))))
            .windowInsetsPadding(insets)
            .padding(top = 24.dp, bottom = 4.dp)
    ) {
        Row(
            Modifier.fillMaxWidth().heightIn(min = Dimens.touchTarget)
                .padding(start = Dimens.gutter, end = Dimens.gutterForIconButton),
            verticalAlignment = Alignment.CenterVertically
        ) {
            val time = formatClock(now) + if (duration > 0) " / ${formatClock(duration)}" else ""
            Text(time, Modifier.weight(1f), style = MaterialTheme.typography.labelLarge, color = scheme.onSurface, maxLines = 1)
            FullScreenButton()
        }
        TimeLine(
            positionMs = now,
            durationMs = duration,
            bufferedMs = playback?.bufferedMs ?: 0,
            loaded = video.loaded,
            onScrub = onScrub,
            onSeek = onSeek,
            modifier = Modifier.padding(horizontal = Dimens.gutter)
        )
    }
}

/** Turns the picture sideways, where most videos fill the screen. */
@Composable
private fun FullScreenButton() {
    val activity = LocalContext.current as? ComponentActivity
    val wide = LocalConfiguration.current.orientation == Configuration.ORIENTATION_LANDSCAPE
    IconButton(onClick = {
        activity?.requestedOrientation = if (wide) {
            ActivityInfo.SCREEN_ORIENTATION_USER_PORTRAIT
        } else {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        }
    }) {
        Icon(
            if (wide) Icons.Outlined.FullscreenExit else Icons.Outlined.Fullscreen,
            if (wide) "Upright" else "Turn sideways",
            tint = MaterialTheme.colorScheme.onSurface
        )
    }
}

@Composable
private fun Note(icon: ImageVector?, text: String, modifier: Modifier) {
    val scheme = MaterialTheme.colorScheme
    Row(
        modifier
            .clip(CircleShape)
            .background(scheme.scrim.copy(alpha = 0.75f))
            .padding(horizontal = 20.dp, vertical = 12.dp)
            .semantics { liveRegion = LiveRegionMode.Polite },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        if (icon != null) Icon(icon, null, Modifier.size(24.dp), tint = scheme.onSurface)
        Text(text, style = MaterialTheme.typography.titleMedium, color = scheme.onSurface)
    }
}

/** Hides the bars of the system together with the controls, and undoes all of it on leaving. */
@Composable
private fun HideSystemBars(hidden: Boolean) {
    val activity = LocalContext.current as? ComponentActivity ?: return
    val bars = remember(activity) { WindowCompat.getInsetsController(activity.window, activity.window.decorView) }
    LaunchedEffect(hidden) {
        bars.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        if (hidden) bars.hide(WindowInsetsCompat.Type.systemBars()) else bars.show(WindowInsetsCompat.Type.systemBars())
    }
    DisposableEffect(activity) {
        onDispose {
            bars.show(WindowInsetsCompat.Type.systemBars())
            activity.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        }
    }
}
