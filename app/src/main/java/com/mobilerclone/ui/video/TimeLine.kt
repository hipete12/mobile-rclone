package com.mobilerclone.ui.video

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.unit.dp

/** A time in a video, for example `4:05` or `1:02:03`. */
fun formatClock(ms: Long): String {
    val all = ms.coerceAtLeast(0) / 1000
    val (h, m, s) = Triple(all / 3600, all / 60 % 60, all % 60)
    fun two(n: Long) = n.toString().padStart(2, '0')
    return if (h > 0) "$h:${two(m)}:${two(s)}" else "$m:${two(s)}"
}

/**
 * What was played, what is loaded, and the rest, each in its own colour. [loaded] are parts of the
 * file from 0 to 1; the player itself has everything up to [bufferedMs].
 */
@Composable
internal fun TimeLine(
    positionMs: Long,
    durationMs: Long,
    bufferedMs: Long,
    loaded: List<ClosedFloatingPointRange<Float>>,
    onScrub: (Long) -> Unit,
    onSeek: (Long) -> Unit,
    modifier: Modifier = Modifier
) {
    val scheme = MaterialTheme.colorScheme
    val scrub by rememberUpdatedState(onScrub)
    val seek by rememberUpdatedState(onSeek)
    val part = if (durationMs > 0) (positionMs.toFloat() / durationMs).coerceIn(0f, 1f) else 0f
    val buffered = if (durationMs > 0) (bufferedMs.toFloat() / durationMs).coerceIn(part, 1f) else 0f
    Canvas(
        modifier
            .fillMaxWidth()
            .height(40.dp)
            .systemGestureExclusion()
            .semantics {
                contentDescription = "Position"
                stateDescription = "${formatClock(positionMs)} of ${formatClock(durationMs)}"
                progressBarRangeInfo = ProgressBarRangeInfo(part, 0f..1f)
                setProgress { to -> (durationMs > 0).also { if (it) seek((to.coerceIn(0f, 1f) * durationMs).toLong()) } }
            }
            .pointerInput(durationMs) {
                if (durationMs <= 0) return@pointerInput
                awaitEachGesture {
                    fun timeAt(x: Float) = ((x / size.width).coerceIn(0f, 1f) * durationMs).toLong()
                    val down = awaitFirstDown()
                    down.consume()
                    var time = timeAt(down.position.x)
                    scrub(time)
                    do {
                        val event = awaitPointerEvent()
                        val finger = event.changes.firstOrNull { it.id == down.id } ?: break
                        time = timeAt(finger.position.x)
                        if (finger.pressed) scrub(time)
                        finger.consume()
                    } while (finger.pressed)
                    seek(time)
                }
            }
    ) {
        val y = size.height / 2
        fun line(from: Float, to: Float, color: Color) {
            if (to > from) drawLine(color, Offset(from * size.width, y), Offset(to * size.width, y), 4.dp.toPx(), StrokeCap.Round)
        }
        line(0f, 1f, scheme.onSurface.copy(alpha = 0.25f))
        val ready = scheme.onSurface.copy(alpha = 0.6f)
        // Drawn as one where they touch, as the colour is see-through.
        merge(loaded + listOf(part..buffered)).forEach { line(it.start, it.endInclusive, ready) }
        line(0f, part, scheme.primary)
        if (durationMs > 0) drawCircle(scheme.primary, 8.dp.toPx(), Offset(part * size.width, y))
    }
}

/** Joins ranges that overlap or touch. */
internal fun merge(parts: List<ClosedFloatingPointRange<Float>>): List<ClosedFloatingPointRange<Float>> =
    parts.filter { it.endInclusive > it.start }.sortedBy { it.start }
        .fold(mutableListOf()) { all, next ->
            val last = all.lastOrNull()
            if (last != null && next.start <= last.endInclusive) {
                all[all.lastIndex] = last.start..maxOf(last.endInclusive, next.endInclusive)
            } else {
                all += next
            }
            all
        }
