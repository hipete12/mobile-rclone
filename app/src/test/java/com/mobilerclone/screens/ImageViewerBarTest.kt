package com.mobilerclone.screens

import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.assertIsNotSelected
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import com.mobilerclone.ui.theme.AppThemeMode
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class ImageViewerBarTest {
    @get:Rule
    val rule = createEmptyComposeRule()
    private val robot = Robot(rule, Device.PHONE)
    private val res: SemanticsMatcher = hasContentDescription("Original quality")
    private val state get() = robot.controller.state.value

    private fun open(scenario: String) = robot.launch(Scenarios.all.first { it.name == scenario }, AppThemeMode.DARK)

    @After
    fun close() = robot.close()

    @Test
    fun `Res switches to the originals and back and is remembered`() {
        open("83_viewer_copies")
        robot.controller.switchViewerCopies(small = true)
        robot.settle()
        for (small in listOf(false, true)) {
            robot.tap("Original quality")
            rule.onNode(res).run { if (small) assertIsNotSelected() else assertIsSelected() }
            assertEquals(small, state.imageViewer!!.preferCached)
            assertEquals(small, state.mediaCacheConfig.prefersCopy(video = false))
        }
    }

    @Test
    fun `without small copies there is no Res`() {
        open("80_viewer")
        assertEquals(0, rule.onAllNodes(res).fetchSemanticsNodes().size)
    }
}
