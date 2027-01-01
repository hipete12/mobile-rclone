package com.mobilerclone.screens

import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.test.hasProgressBarRangeInfo
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.isRoot
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeRight
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.TransferLimits
import com.mobilerclone.ui.ExplorerViewMode
import com.mobilerclone.ui.theme.AppThemeMode
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Whoever opens a file far down in a folder finds the folder at the same place afterwards. */
@RunWith(RobolectricTestRunner::class)
class ReturnToFolderTest {
    @get:Rule
    val rule = createEmptyComposeRule()
    private val robot = Robot(rule, Device.PHONE)
    private val state get() = robot.controller.state.value

    private fun file(name: String, type: String) = FileEntry(name, "Big/$name", 4_000, type, 1_700_000_000_000)

    @Before
    fun open() {
        val folder = List(1000) { file(name(it), "image/jpeg") } +
            file("0489b.mp4", "video/mp4") + file("0489c.txt", "text/plain")
        val other = List(300) { FileEntry("other$it.jpg", "Other/other$it.jpg", 4_000, "image/jpeg", 1_700_000_000_000) }
        val scenario = Scenario("big", backend = {
            val before = listing
            listing = { remote, path ->
                when (path) {
                    "Big" -> folder
                    "Other" -> other
                    else -> before(remote, path)
                }
            }
        })
        robot.launch(scenario, AppThemeMode.LIGHT)
        go("Big")
    }

    @After
    fun close() = robot.close()

    private fun go(path: String) {
        robot.controller.navigateToPath(path)
        robot.settle()
    }

    private fun useGrid() = robot.setState { it.copy(viewMode = ExplorerViewMode.GRID) }

    private fun name(number: Int) = "%04d.jpg".format(number)

    /** Below the top of the list, which itself moves when the bars of the system appear. */
    private fun place(name: String): Rect? {
        val list = rule.onAllNodes(hasScrollToNodeAction()).fetchSemanticsNodes().firstOrNull() ?: return null
        return rule.onAllNodes(hasText(name)).fetchSemanticsNodes().firstOrNull()?.boundsInRoot
            ?.translate(0f, -list.boundsInRoot.top)
    }

    /** In view, and not cut off by an edge. */
    private fun isWhole(name: String) = rule.onAllNodes(hasText(name)).fetchSemanticsNodes().firstOrNull()
        ?.let { it.boundsInRoot.height == it.size.height.toFloat() } == true

    /** Tiles of the grid get their height from the picture. */
    private fun waitForTiles() = waitUntil("the pictures are loaded") {
        rule.onAllNodes(hasProgressBarRangeInfo(ProgressBarRangeInfo.Indeterminate)).fetchSemanticsNodes().isEmpty()
    }

    private fun waitUntil(what: String, isSo: () -> Boolean) {
        repeat(100) { round ->
            if (isSo()) return
            robot.settle(2)
            // On a busy computer a change sometimes isn't drawn here until something else changes too.
            if (round % 10 == 9) robot.setState { it.copy(transferLimits = TransferLimits(4, 5 + round)) }
        }
        check(isSo()) { "Waited too long until $what" }
    }

    private fun isFileOpen() = state.run { imageViewer != null || videoPlayer != null || editorDoc != null }

    /** The viewer, the player and the editor have the name of one file as their title. */
    private fun isFolderOnScreen() = rule.onAllNodes(hasText(".jpg", substring = true)).fetchSemanticsNodes().size > 1

    private fun back() {
        robot.activity.onBackPressedDispatcher.onBackPressed()
        assertFalse(isFileOpen())
        waitUntil("the folder is on the screen again") { isFolderOnScreen() }
    }

    private fun staysAfterOpening(name: String) {
        robot.scrollListTo(name)
        waitForTiles()
        val before = place(name)
        assertNotNull(before)
        robot.tap(name)
        assertTrue(isFileOpen())
        assertFalse(isFolderOnScreen())
        // As when the large pictures of the viewer need the memory.
        robot.thumbnails.clearMemoryCache()
        back()
        assertEquals("while the pictures are loading", before, place(name))
        waitForTiles()
        assertEquals(before, place(name))
    }

    @Test
    fun `a picture in the list`() = staysAfterOpening("0489.jpg")

    @Test
    fun `a video in the list`() = staysAfterOpening("0489b.mp4")

    @Test
    fun `a text in the list`() = staysAfterOpening("0489c.txt")

    @Test
    fun `a picture in the grid`() {
        useGrid()
        staysAfterOpening("0489.jpg")
    }

    @Test
    fun `a picture in the full screen grid`() {
        robot.setState { it.copy(viewMode = ExplorerViewMode.GRID, isGridFullScreen = true) }
        staysAfterOpening("0489.jpg")
    }

    @Test
    fun `the last picture is in view after going on in the viewer`() {
        for (grid in listOf(false, true)) {
            if (grid) useGrid()
            robot.scrollListTo("0489.jpg")
            waitForTiles()
            // One that is in view anyway: nothing moves.
            val (previous, first) = (450..530).filter { isWhole(name(it)) }
            val before = place(name(previous))
            robot.tap(name(first))
            rule.onNode(isRoot()).performTouchInput { swipeRight() }
            robot.settle(10)
            assertEquals(previous, state.imageViewer?.currentIndex)
            back()
            waitForTiles()
            assertEquals("grid $grid", before, place(name(previous)))

            for (far in listOf(700, 3, 999)) {
                robot.tap(name((0 until 1000).first { place(name(it)) != null }))
                robot.controller.setImageViewerIndex(far)
                robot.settle()
                back()
                val at = place(name(far))
                assertNotNull("grid $grid, $far", at)
                assertTrue("grid $grid, $far: $at", at!!.height > 0 && at.top >= 0)
            }
        }
    }

    @Test
    fun `another folder starts at the top`() {
        robot.scrollListTo("0489.jpg")
        go("Other")
        assertNotNull(place("other0.jpg"))
        robot.scrollListTo("other250.jpg")
        go("Big")
        assertNotNull(place("0000.jpg"))
        robot.scrollListTo("0489.jpg")
        robot.controller.openRemote("gdrive", "Other")
        robot.settle()
        assertNotNull(place("other0.jpg"))
    }

    @Test
    fun `the place stays when the folder is loaded again or another page was open`() {
        robot.scrollListTo("0489.jpg")
        val before = place("0489.jpg")
        robot.controller.refreshCurrentDirectory()
        robot.settle()
        assertEquals(before, place("0489.jpg"))
        robot.tap("Settings")
        robot.tap("Files")
        assertEquals(before, place("0489.jpg"))
    }
}
