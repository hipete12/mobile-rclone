package com.mobilerclone.screens

import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.ui.ExplorerViewMode
import com.mobilerclone.ui.theme.AppThemeMode
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Google Drive and others allow several files with one name in a folder. */
@RunWith(RobolectricTestRunner::class)
class SameNamesTest {
    @get:Rule
    val rule = createEmptyComposeRule()
    private val robot = Robot(rule, Device.PHONE)

    private fun file(name: String, size: Long, type: String = "image/jpeg") =
        FileEntry(name, "Same/$name", size, type, 1_700_000_000_000)

    @Before
    fun open() {
        val folder = listOf(
            file("照片", 0, "inode/directory").copy(isDir = true), file("照片", 0, "inode/directory").copy(isDir = true),
            file("photo.jpg", 4_000), file("photo.jpg", 5_000), file("notes.pdf", 1, "application/pdf"),
            file("notes.pdf", 2, "application/pdf"), file("other.jpg", 6_000)
        )
        robot.launch(Scenario("same", backend = {
            val before = listing
            listing = { remote, path -> if (path == "Same") folder else before(remote, path) }
        }), AppThemeMode.LIGHT)
    }

    @After
    fun close() = robot.close()

    private fun count(name: String) = rule.onAllNodes(hasText(name)).fetchSemanticsNodes().size

    private fun go() {
        robot.controller.navigateToPath("Same")
        robot.settle()
    }

    @Test
    fun list() {
        go()
        assertEquals(listOf(2, 2, 2, 1), listOf("照片", "photo.jpg", "notes.pdf", "other.jpg").map(::count))
    }

    @Test
    fun grid() {
        go()
        robot.setState { it.copy(viewMode = ExplorerViewMode.GRID) }
        assertEquals(listOf(2, 1), listOf("photo.jpg", "other.jpg").map(::count))
    }

    @Test
    fun viewer() {
        go()
        robot.tap("other.jpg")
        assertEquals(3, robot.controller.state.value.imageViewer?.entries?.size)
        robot.settle(10)
    }
}
