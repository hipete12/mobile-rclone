package com.mobilerclone.screens

import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import com.mobilerclone.rclone.TransferLimits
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
class TransferLimitsTest {
    @get:Rule
    val rule = createEmptyComposeRule()
    private val robot = Robot(rule, Device.PHONE)
    private val saved get() = robot.controller.state.value.transferLimits

    @Before
    fun open() = robot.launch(Scenarios.all.first { it.name == "37g_dialog_transfer_limits" }, AppThemeMode.LIGHT)

    @After
    fun close() = robot.close()

    private fun shown(text: String) = rule.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().size

    @Test
    fun `each direction has its own number, also beyond the slider`() {
        assertEquals(TransferLimits(4, 4), saved)
        robot.type("Files to upload at once, number", "9")
        robot.type("Files to download at once, number", "200")
        assertEquals(1, shown("some providers refuse so many connections"))
        robot.tap("Save")
        assertEquals(TransferLimits(9, 200), saved)
        robot.tap("More options")
        assertEquals(1, shown("9 up, 200 down"))
    }

    @Test
    fun `wrong numbers can't be saved`() {
        for (wrong in listOf("", "0", "1001", "2.5")) {
            robot.type("Files to download at once, number", wrong)
            assertTrue(wrong, shown("Enter a whole number from 1 to 1000.") == 1)
            rule.onNode(hasText("Save")).assertIsNotEnabled()
        }
    }
}
