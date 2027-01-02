package com.mobilerclone.screens

import androidx.compose.ui.test.click
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performTouchInput
import com.mobilerclone.tags.FAVORITE
import com.mobilerclone.ui.ExplorerViewMode
import com.mobilerclone.ui.theme.AppThemeMode
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Two taps on a picture of the grid make it a favorite. */
@RunWith(RobolectricTestRunner::class)
class DoubleTapTest {
    @get:Rule
    val rule = createEmptyComposeRule()
    private val robot = Robot(rule, Device.PHONE)
    private val state get() = robot.controller.state.value
    private val favorites get() = state.entries.filter { state.tags.isFavorite(it) }.map { it.name }

    @Before
    fun open() {
        robot.launch(Scenario("grid"), AppThemeMode.DARK)
        robot.controller.navigateToPath("Camera")
        robot.settle()
        robot.setState { it.copy(viewMode = ExplorerViewMode.GRID) }
        robot.waitForImages()
    }

    @After
    fun close() = robot.close()

    private fun tapOnce(name: String) {
        rule.onNode(hasContentDescription(name)).performTouchInput { click() }
        rule.mainClock.advanceTimeBy(500)
        robot.settle()
    }

    @Test
    fun `it becomes a favorite and stays one`() {
        repeat(2) {
            robot.doubleTap("harbour.jpg")
            assertEquals(listOf("harbour.jpg"), favorites)
            assertNull(state.imageViewer)
        }
    }

    @Test
    fun `another tag can be chosen for it`() {
        robot.controller.tagging.setGridTag(" to   print")
        robot.controller.tagging.setGridTag("file")
        robot.settle()
        assertEquals("to print", state.tags.gridTag)
        repeat(2) { robot.doubleTap("harbour.jpg") }
        assertEquals(listOf("to print"), state.tags.otherTags(state.entries.first { it.name == "harbour.jpg" }))
        assertTrue(favorites.isEmpty())
        assertEquals(1, rule.onAllNodes(hasContentDescription("to print")).fetchSemanticsNodes().size)
        robot.controller.navigateToPath("")
        robot.settle()
        assertEquals("it stays when the folder is left", "to print", state.tags.gridTag)
        robot.controller.tagging.setGridTag("Favorite")
        assertEquals(FAVORITE, state.tags.gridTag)
    }

    @Test
    fun `one tap still opens it`() {
        tapOnce("harbour.jpg")
        assertNotNull(state.imageViewer)
        assertTrue(favorites.isEmpty())
    }

    @Test
    fun `taps select while files are selected`() {
        robot.longPress("harbour.jpg")
        tapOnce("market.jpg")
        assertEquals(setOf("Camera/harbour.jpg", "Camera/market.jpg"), state.selectedPaths)
        robot.doubleTap("market.jpg")
        assertEquals(setOf("Camera/harbour.jpg", "Camera/market.jpg"), state.selectedPaths)
        assertTrue(favorites.isEmpty())
    }
}
