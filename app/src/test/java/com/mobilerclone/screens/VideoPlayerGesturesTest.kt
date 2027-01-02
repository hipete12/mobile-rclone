package com.mobilerclone.screens

import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.test.TouchInjectionScope
import androidx.compose.ui.test.doubleClick
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.semantics.SemanticsActions
import com.mobilerclone.ui.theme.AppThemeMode
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class VideoPlayerGesturesTest {
    @get:Rule
    val rule = createEmptyComposeRule()
    private val robot = Robot(rule, Device.PHONE)
    private val player get() = robot.playback!!

    @Before
    fun open() = robot.launch(Scenarios.all.first { it.name == "85b_video_paused" }, AppThemeMode.LIGHT)

    @After
    fun close() = robot.close()

    private fun touch(block: TouchInjectionScope.() -> Unit) {
        rule.onNode(isRoot()).performTouchInput(block)
        // Longer than the wait for the second tap of a double tap.
        pass(500)
    }

    private fun pass(ms: Long) {
        rule.mainClock.advanceTimeBy(ms)
        robot.settle()
    }

    private fun TouchInjectionScope.at(x: Float, y: Float) = Offset(width * x, height * y)

    private fun count(label: String) = rule.onAllNodes(hasContentDescription(label)).fetchSemanticsNodes().size

    @Test
    fun `double taps skip at the sides and pause in the middle`() {
        val start = player.positionMs
        touch { doubleClick(at(0.1f, 0.3f)) }
        assertEquals(start - 10_000, player.positionMs)
        touch { doubleClick(at(0.9f, 0.3f)) }
        touch { doubleClick(at(0.9f, 0.3f)) }
        assertEquals(start + 10_000, player.positionMs)
        assertFalse(player.playing)
        touch { doubleClick(at(0.5f, 0.3f)) }
        assertTrue(player.playing)
    }

    @Test
    fun `a tap hides and shows the controls and they hide on their own while it plays`() {
        assertEquals(1, count("Play"))
        touch { down(at(0.5f, 0.3f)); up() }
        assertEquals(0, count("Play"))
        touch { down(at(0.5f, 0.3f)); up() }
        assertEquals(1, count("Play"))
        pass(5_000)
        assertEquals("they stay while it is paused", 1, count("Play"))
        robot.tap("Play")
        assertEquals(1, count("Pause"))
        pass(5_000)
        assertEquals(0, count("Pause"))
    }

    @Test
    fun `dragging sideways moves through the video`() {
        val start = player.positionMs
        touch {
            down(at(0.2f, 0.3f))
            repeat(10) { moveBy(Offset(width * 0.05f, 0f)) }
        }
        assertEquals("only shown until the finger is lifted", start, player.positionMs)
        touch { up() }
        // Half the width is half of three minutes, less the little it takes to be a drag.
        assertEquals(start + 88_000f, player.positionMs.toFloat(), 6_000f)
    }

    @Test
    fun `the time line can be touched and dragged and works with a screen reader`() {
        val line = rule.onNode(hasContentDescription("Position"))
        line.performTouchInput { down(Offset(width * 0.75f, height / 2f)); up() }
        robot.settle()
        assertEquals(FakePlayback.DURATION * 0.75f, player.positionMs.toFloat(), 3_000f)
        line.performTouchInput {
            down(Offset(width * 0.75f, height / 2f))
            moveTo(Offset(width * 0.5f, height / 2f))
            moveTo(Offset(width * 0.25f, height / 2f))
            up()
        }
        robot.settle()
        assertEquals(FakePlayback.DURATION * 0.25f, player.positionMs.toFloat(), 3_000f)
        line.performSemanticsAction(SemanticsActions.SetProgress) { it(0.5f) }
        assertEquals(FakePlayback.DURATION * 0.5f, player.positionMs.toFloat(), 1_000f)
    }

    @Test
    fun `swiping down closes the player and gives it back`() {
        touch {
            down(at(0.5f, 0.25f))
            repeat(10) { moveBy(Offset(0f, height * 0.04f)) }
            up()
        }
        assertNull(robot.controller.state.value.videoPlayer)
        assertTrue(player.released)
    }

    @Test
    fun `the original goes on where the small copy was`() {
        val copy = player
        val at = copy.positionMs
        robot.tap("Original quality")
        assertTrue(copy.released)
        assertFalse(robot.controller.state.value.videoPlayer!!.showCopy)
        assertEquals(at, robot.controller.state.value.videoPlayer!!.startMs)
        robot.tap("Original quality")
        assertTrue(robot.controller.state.value.videoPlayer!!.showCopy)
    }

    @Test
    fun `there is no switch without a small copy`() {
        robot.tap("Original quality")
        robot.controller.closeVideoPlayer()
        robot.settle()
        // The listed folder has no copy of it.
        val state = robot.controller.state.value
        robot.controller.openVideoPlayer(state.entries.first(com.mobilerclone.rclone.RcloneConfigHelper::isVideoEntry))
        robot.settle()
        assertEquals(0, rule.onAllNodes(androidx.compose.ui.test.hasContentDescription("Original quality")).fetchSemanticsNodes().size)
    }
}
