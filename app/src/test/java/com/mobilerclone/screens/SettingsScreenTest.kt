package com.mobilerclone.screens

import androidx.compose.ui.semantics.SemanticsActions
import androidx.compose.ui.test.assertIsNotEnabled
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.performSemanticsAction
import com.mobilerclone.JobHold
import com.mobilerclone.JobSettings
import com.mobilerclone.cache.CacheLocation
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.cache.ImageCompressionAlgorithm
import com.mobilerclone.rclone.TransferLimits
import com.mobilerclone.ui.AppTab
import com.mobilerclone.ui.theme.AppThemeMode
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner

/** Every control of the settings page has to change the setting that it names. */
@RunWith(RobolectricTestRunner::class)
class SettingsScreenTest {
    @get:Rule
    val rule = createEmptyComposeRule()
    private val robot = Robot(rule, Device.PHONE)
    private val state get() = robot.controller.state.value
    private val cache get() = state.mediaCacheConfig

    @Before
    fun open() {
        robot.launch(Scenarios.all.first { it.name == "10_files_root" }, AppThemeMode.LIGHT)
        robot.tap("Settings")
        assertEquals(AppTab.SETTINGS, state.activeTab)
    }

    @After
    fun close() = robot.close()

    private fun shown(text: String) = rule.onAllNodes(hasText(text, substring = true)).fetchSemanticsNodes().size

    /** The numbers are saved a moment after the last change. */
    private fun waitUntilSaved() {
        rule.mainClock.advanceTimeBy(1_000)
        robot.settle()
    }

    private fun number(label: String, value: String) {
        robot.type("$label, number", value)
        waitUntilSaved()
    }

    @Test
    fun `background jobs`() {
        robot.scrollTo("Suspend all background jobs")
        robot.tap("Suspend all background jobs")
        assertEquals(JobSettings(suspended = true), state.jobSettings)
        assertEquals(JobHold.SUSPENDED, state.jobHold)
        robot.tap("Wait for Wi-Fi on mobile data")
        assertEquals(JobSettings(suspended = true, waitForWifi = false), state.jobSettings)
        // Every page with jobs says so, and can change it.
        for (page in listOf("Transfers", "Files")) {
            robot.tap(page)
            assertEquals(page, 1, shown("Background jobs are suspended"))
        }
        robot.tap("Resume")
        assertNull(state.jobHold)
        assertEquals(0, shown("Background jobs are suspended"))
    }

    @Test
    fun `the tag for a double tap in the grid`() {
        robot.scrollTo("Double tap adds")
        robot.tap("Double tap adds")
        robot.tap("Another tag…")
        robot.scrollTo("Use this tag")
        rule.onNode(hasText("Use this tag")).assertIsNotEnabled()
        robot.type("Name of the tag", "To print")
        robot.tap("Use this tag")
        assertEquals("To print", state.tags.gridTag)
        robot.tap("Double tap adds")
        robot.tap("Favorite")
        assertEquals("favorite", state.tags.gridTag)
    }

    @Test
    fun `files at once in each direction, also beyond the slider`() {
        assertEquals(TransferLimits(4, 4), state.transferLimits)
        number("Files to upload at once", "9")
        number("Files to download at once", "200")
        assertEquals(1, shown("some providers refuse so many connections"))
        assertEquals(TransferLimits(9, 200), state.transferLimits)
        assertEquals(TransferLimits(9, 200), robot.backend.limits)
        for (wrong in listOf("", "0", "1001", "2.5")) {
            number("Files to download at once", wrong)
            assertEquals(wrong, 1, shown("Enter a whole number from 1 to 1000."))
            assertEquals(TransferLimits(9, 200), state.transferLimits)
        }
    }

    @Test
    fun `the slider saves too, and leaving the page saves at once`() {
        rule.onNode(hasContentDescription("Files to upload at once")).performSemanticsAction(SemanticsActions.SetProgress) { it(20f) }
        waitUntilSaved()
        assertEquals(20, state.transferLimits.uploads)
        robot.type("Files to upload at once, number", "33")
        robot.tap("Files")
        assertEquals(33, state.transferLimits.uploads)
        robot.tap("Settings")
        assertEquals(1, shown("33"))
    }

    @Test
    fun `the media cache`() {
        assertFalse(cache.enabled)
        robot.tap("Keep small copies of pictures and videos")
        assertTrue(cache.enabled)
        val background = cache.backgroundCrawlEnabled
        robot.tap("Continue in the background")
        assertEquals(!background, cache.backgroundCrawlEnabled)
        number("Files to convert at once", "100")
        assertEquals(100, cache.parallelJobs)
        assertEquals(1, shown("slow down your phone"))
        robot.tap("Open the small copy of pictures first")
        assertTrue(cache.prefersCopy(video = false))
        assertFalse(cache.prefersCopy(video = true))
        robot.tap("Open the small copy of videos first")
        assertTrue(cache.prefersCopy(video = true))
        robot.tap("Show .img folders")
        assertTrue(cache.showHiddenCacheFolders)
        // None of them undid another one.
        assertTrue(cache.enabled)
        assertEquals(100, cache.parallelJobs)
    }

    @Test
    fun `places to cache`() {
        assertEquals(MediaCacheConfig().normalized(), cache)
        val whole = CacheLocation(state.onlineRemotes.first())
        robot.tap("Add the whole remote")
        assertTrue("choosing something turns it on", cache.enabled)
        assertEquals(listOf(whole), cache.locations)
        rule.onNode(hasText("Add the whole remote")).assertIsNotEnabled()
        robot.type("Folder", "/Pictures/2025/")
        robot.tap("Add folder")
        val folder = CacheLocation(whole.remote, "Pictures/2025")
        assertEquals(listOf(whole, folder), cache.locations)
        robot.tap("Remove ${folder.remote}:/${folder.path}")
        robot.tap("Remove All of ${whole.remote}")
        assertEquals(emptyList<CacheLocation>(), cache.locations)
        assertEquals(1, shown("Nothing is chosen yet"))
    }

    @Test
    fun `the open folder can be added`() {
        robot.controller.openRemote("公司网盘", "Camera")
        robot.settle()
        robot.tap("Settings")
        robot.tap("Add the open folder")
        assertEquals(listOf(CacheLocation("公司网盘", "Camera")), cache.locations)
        assertEquals(0, shown("Add the open folder"))
    }

    @Test
    fun `formats and quality`() {
        robot.tap("Formats and quality…")
        robot.tap("JPEG")
        robot.tap("1440 px")
        assertFalse("saved before Save", cache.imageAlgorithm == ImageCompressionAlgorithm.JPEG)
        robot.tap("Save")
        assertEquals(ImageCompressionAlgorithm.JPEG, cache.imageAlgorithm)
        assertEquals(1440, cache.imageMaxDimensionPx)
    }

    @Test
    fun `theme and players`() {
        robot.tap("Dark")
        assertEquals(AppThemeMode.DARK, state.themeMode)
        robot.tap("System")
        assertEquals(AppThemeMode.SYSTEM, state.themeMode)
        robot.tap("Use the built-in image viewer")
        assertFalse(state.useBuiltinImageViewer)
        robot.tap("Use the built-in video player")
        assertFalse(state.useBuiltinVideoPlayer)
    }

    @Test
    fun `back asks before it drops changes of a text`() {
        val back = { robot.activity.onBackPressedDispatcher.onBackPressed(); robot.settle() }
        robot.setState(Scenarios.all.first { it.name == "72b_editor_dirty" }.state)
        back()
        assertNotNull(state.editorDoc)
        robot.tap("Discard")
        assertNull(state.editorDoc)
        robot.setState(Scenarios.all.first { it.name == "70_editor" }.state)
        back()
        assertNull(state.editorDoc)
    }
}
