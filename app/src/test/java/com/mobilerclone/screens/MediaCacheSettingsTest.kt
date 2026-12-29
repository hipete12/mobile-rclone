package com.mobilerclone.screens

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performSemanticsAction
import com.mobilerclone.ui.theme.AppThemeMode
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

@RunWith(RobolectricTestRunner::class)
class MediaCacheSettingsTest {
    @get:Rule
    val rule = createEmptyComposeRule()
    private val robot = Robot(rule, Device.PHONE)
    private val label = "Files to convert at once"
    private val saved get() = robot.controller.state.value.mediaCacheConfig.parallelJobs

    @Before
    fun open() = robot.launch(Scenarios.all.first { it.name == "37_dialog_media_cache" }, AppThemeMode.LIGHT)

    @After
    fun close() = robot.close()

    private fun shown(text: String) = rule.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().isNotEmpty()

    private fun slideTo(value: Float) {
        rule.onNode(hasContentDescription(label)).performSemanticsAction(SemanticsActions.SetProgress) { it(value) }
        robot.settle()
    }

    @Test
    fun `the box takes more than the slider`() {
        assertEquals(3, saved)
        robot.type("$label, number", "100")
        assertTrue(shown("slow down your phone"))
        robot.tap("Save")
        assertEquals(100, saved)
    }

    @Test
    fun `wrong numbers can't be saved`() {
        for (wrong in listOf("", "0", "257", "-3", "2.5", "many", "99999999999")) {
            robot.type("$label, number", wrong)
            assertTrue(wrong, shown("Enter a whole number from 1 to 256."))
            rule.onNode(hasText("Save")).assertIsNotEnabled()
        }
        robot.type("$label, number", "12")
        robot.tap("Save")
        assertEquals(12, saved)
    }

    @Test
    fun `the slider sets the box`() {
        robot.type("$label, number", "100")
        slideTo(20f)
        assertTrue(shown("20"))
        slideTo(32f)
        robot.tap("Save")
        assertEquals(32, saved)
    }
}
