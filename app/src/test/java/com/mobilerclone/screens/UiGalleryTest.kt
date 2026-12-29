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
class UiGalleryTest(private val folder: String, private val device: Device, private val theme: AppThemeMode) {
    @get:Rule
    val rule = createEmptyComposeRule()

    @Test
    fun render() {
        val out = System.getProperty("ui.shots.dir")
        assumeTrue("Pass -PuiShots to render the gallery", !out.isNullOrBlank())
        assumeTrue(matches(folder, "ui.shots.device"))
        val failures = Scenarios.all.filter { matches(it.name, "ui.shots.name") }.mapNotNull { scenario ->
            val robot = Robot(rule, device)
            runCatching {
                robot.launch(scenario, theme)
            }.also {
                runCatching { robot.capture(File(out, "$folder/${scenario.name}.png")) }.exceptionOrNull()?.printStackTrace()
                runCatching { robot.close() }
            }.exceptionOrNull()?.let { "${scenario.name}: ${it.message?.lineSequence()?.first() ?: it}" }
        }
        if (failures.isNotEmpty()) throw AssertionError("$folder:\n" + failures.joinToString("\n"))
    }

    private fun matches(value: String, property: String): Boolean {
        val filters = System.getProperty(property).orEmpty().split(',').filter { it.isNotBlank() }
        return filters.isEmpty() || filters.any { it.trim() in value }
    }

    companion object {
        @JvmStatic
        @ParameterizedRobolectricTestRunner.Parameters(name = "{0}")
        fun parameters(): List<Array<Any>> = Device.ALL.flatMap { device ->
            listOf(AppThemeMode.DARK, AppThemeMode.LIGHT).map { theme ->
                arrayOf("${device.id}-${theme.name.lowercase()}", device, theme)
            }
        }
    }
}
