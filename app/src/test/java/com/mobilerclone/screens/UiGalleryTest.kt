package com.mobilerclone.screens

import androidx.compose.ui.test.junit4.createEmptyComposeRule
import com.mobilerclone.ui.theme.AppThemeMode
import org.junit.Assume.assumeTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.ParameterizedRobolectricTestRunner
import java.io.File

/**
 * Renders [Scenarios] to PNG files for visual review. Skipped unless requested:
 *
 * `./gradlew testDebugUnitTest --tests '*UiGalleryTest*' -PuiShots=<dir> [-PuiShotsDevice=phone360-dark] [-PuiShotsName=files]`
 *
 * Both filters are comma-separated substrings of `<device>-<theme>` and of the scenario name.
 */
@RunWith(ParameterizedRobolectricTestRunner::class)
class UiGalleryTest(private val id: String, private val device: Device, private val theme: AppThemeMode) {
    @get:Rule
    val rule = createEmptyComposeRule()

    @Test
    fun render() {
        val out = System.getProperty("ui.shots.dir")
        assumeTrue("Pass -PuiShots to render the gallery", !out.isNullOrBlank())
        val robot = Robot(rule, device)
        val scenario = Scenarios.all.first { it.name == id.substringAfter('/') }
        try {
            robot.launch(scenario, theme)
        } finally {
            robot.capture(File(out, "$id.png"))
            robot.close()
        }
    }

    companion object {
        private fun matches(value: String, property: String): Boolean {
            val filters = System.getProperty(property).orEmpty().split(',').filter { it.isNotBlank() }
            return filters.isEmpty() || filters.any { it.trim() in value }
        }

        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}")
        fun parameters(): List<Array<Any>> {
            if (System.getProperty("ui.shots.dir").isNullOrBlank()) {
                return listOf(arrayOf("disabled", Device.PHONE, AppThemeMode.DARK))
            }
            return Device.ALL.flatMap { device ->
                listOf(AppThemeMode.DARK, AppThemeMode.LIGHT).flatMap { theme ->
                    val folder = "${device.id}-${theme.name.lowercase()}"
                    if (!matches(folder, "ui.shots.device")) {
                        emptyList()
                    } else {
                        Scenarios.all.filter { matches(it.name, "ui.shots.name") }
                            .map { arrayOf("$folder/${it.name}", device, theme) }
                    }
                }
            }
        }
    }
}
