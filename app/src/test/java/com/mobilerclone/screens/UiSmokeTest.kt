package com.mobilerclone.screens

import androidx.compose.ui.test.junit4.createEmptyComposeRule
import com.mobilerclone.ui.theme.AppThemeMode
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** The main screens must compose on the smallest supported phone with enlarged text. */
@RunWith(RobolectricTestRunner::class)
class UiSmokeTest {
    @get:Rule
    val rule = createEmptyComposeRule()

    private fun render(name: String, theme: AppThemeMode = AppThemeMode.DARK) {
        val robot = Robot(rule, Device.SMALL_LARGE_TEXT)
        try {
            robot.launch(Scenarios.all.first { it.name == name }, theme)
        } finally {
            robot.close()
        }
    }

    @Test
    fun filesList() = render("16_files_all_banners")

    @Test
    fun filesGrid() = render("30_grid", AppThemeMode.LIGHT)

    @Test
    fun remotes() = render("40_remotes")

    @Test
    fun transfers() = render("60_transfers", AppThemeMode.LIGHT)

    @Test
    fun transferDetail() = render("65_detail_batch")

    @Test
    fun settings() = render("75_settings")

    @Test
    fun editor() = render("70_editor")

    @Test
    fun imageViewer() = render("80_viewer")

    @Test
    fun videoPlayer() = render("85_video")
}
