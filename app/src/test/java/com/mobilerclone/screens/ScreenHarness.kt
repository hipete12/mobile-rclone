package com.mobilerclone.screens

import android.content.pm.ActivityInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.HardwareRenderer
import android.graphics.Insets
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RenderNode
import android.hardware.HardwareBuffer
import android.media.ImageReader
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.ui.test.SemanticsMatcher
import androidx.compose.ui.test.SemanticsNodeInteraction
import androidx.compose.ui.test.hasClickAction
import androidx.compose.ui.test.hasContentDescription
import androidx.compose.ui.test.hasScrollToNodeAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.ComposeTestRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.performScrollTo
import androidx.compose.ui.test.performScrollToNode
import androidx.compose.ui.test.performSemanticsAction
import androidx.compose.ui.test.performTextReplacement
import androidx.compose.ui.test.performTouchInput
import androidx.compose.ui.test.swipeUp
import androidx.compose.ui.semantics.SemanticsActions
import androidx.core.view.WindowCompat
import com.mobilerclone.MobileRcloneRoot
import com.mobilerclone.ui.ImageThumbnailCache
import com.mobilerclone.ui.MainController
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.theme.AppThemeMode
import com.mobilerclone.ui.theme.MobileRcloneTheme
import kotlinx.coroutines.flow.MutableStateFlow
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows
import java.io.File
import java.io.FileOutputStream

/** A simulated phone or tablet. Insets are in dp. */
data class Device(
    val id: String,
    val widthDp: Int,
    val heightDp: Int,
    val fontScale: Float = 1f,
    val densityDpi: Int = 320,
    val statusBarDp: Int = 28,
    val navBarDp: Int = 24
) {
    companion object {
        val PHONE = Device("phone360", 360, 740)
        val PHONE_LARGE_TEXT = Device("phone360-font13", 360, 740, fontScale = 1.3f)
        val PHONE_411 = Device("phone411", 411, 891, navBarDp = 48)
        val SMALL = Device("small320", 320, 640)
        val SMALL_LARGE_TEXT = Device("small320-font13", 320, 640, fontScale = 1.3f)
        val LANDSCAPE = Device("land740", 740, 360, statusBarDp = 24)
        val TABLET = Device("tablet1024", 1024, 768, densityDpi = 240)
        val ALL = listOf(PHONE, PHONE_LARGE_TEXT, PHONE_411, SMALL, SMALL_LARGE_TEXT, LANDSCAPE, TABLET)
    }
}

/**
 * One screen state. [backend] prepares the data served by the fake backend, [state] adjusts the UI
 * state once the app has started, [act] performs taps to open menus, dialogs and the like.
 */
class Scenario(
    val name: String,
    val storagePermission: Boolean = true,
    val initializing: Boolean = false,
    val backend: DemoBackend.() -> Unit = {},
    val state: (MainUiState) -> MainUiState = { it },
    val act: Robot.() -> Unit = {}
)

/** Drives the real app root (see [MobileRcloneRoot]) in a Robolectric activity and captures all its windows. */
class Robot(private val rule: ComposeTestRule, val device: Device) {
    lateinit var controller: MainController
        private set
    private lateinit var activity: ComponentActivity

    fun setState(block: (MainUiState) -> MainUiState) {
        @Suppress("UNCHECKED_CAST")
        val flow = MainController::class.java.getDeclaredField("_state")
            .apply { isAccessible = true }
            .get(controller) as MutableStateFlow<MainUiState>
        flow.value = block(flow.value)
        settle()
    }

    /** Lets IO work (thumbnails) finish, and recomposition and animations run to the end. */
    fun settle(rounds: Int = 3) = repeat(rounds) {
        Thread.sleep(15)
        dispatchInsets()
        rule.waitForIdle()
    }

    fun waitForImages() = settle(25)

    private fun node(matcher: SemanticsMatcher, index: Int): SemanticsNodeInteraction {
        val all = rule.onAllNodes(matcher)
        val count = all.fetchSemanticsNodes().size
        check(count > 0) { "No node for ${matcher.description}" }
        return all[if (index < 0) count + index else index]
    }

    private fun labelled(label: String) = hasText(label) or hasContentDescription(label)

    /** Clicks the control with this text or content description. A negative [index] counts from the end. */
    fun tap(label: String, index: Int = 0) {
        val clickable = hasClickAction() and
            (labelled(label) or androidx.compose.ui.test.hasAnyDescendant(labelled(label)))
        val target = node(clickable, index)
        runCatching { target.performScrollTo() }
        target.performSemanticsAction(SemanticsActions.OnClick)
        settle()
    }

    /** Taps the first of [labels] which exists, so that scenarios survive a reworded control. */
    fun tapAny(vararg labels: String) {
        for (label in labels) if (runCatching { tap(label) }.isSuccess) return
        error("None of ${labels.toList()} can be tapped")
    }

    fun longPress(label: String) {
        node(labelled(label), 0).performTouchInput { longClick() }
        settle()
    }

    fun type(label: String, text: String) {
        node(labelled(label) and androidx.compose.ui.test.hasSetTextAction(), 0).performTextReplacement(text)
        settle()
    }

    fun swipeUp() {
        node(androidx.compose.ui.test.hasScrollAction(), -1).performTouchInput { swipeUp() }
        settle()
    }

    /** Scrolls the [list]-th lazy list until [label] is visible. */
    fun scrollListTo(label: String, list: Int = 0) {
        node(hasScrollToNodeAction(), list).performScrollToNode(labelled(label))
        settle()
    }

    /** Scrolls a plain scrolling column until [label] is visible. */
    fun scrollTo(label: String, index: Int = 0) {
        node(labelled(label), index).performScrollTo()
        settle()
    }

    fun launch(scenario: Scenario, theme: AppThemeMode, content: (@androidx.compose.runtime.Composable () -> Unit)? = null) {
        val night = if (theme == AppThemeMode.DARK) "night" else "notnight"
        val orientation = if (device.widthDp > device.heightDp) "land" else "port"
        RuntimeEnvironment.setQualifiers(
            "en-rUS-sw${minOf(device.widthDp, device.heightDp)}dp-w${device.widthDp}dp-h${device.heightDp}dp" +
                "-$orientation-$night-${device.densityDpi}dpi"
        )
        RuntimeEnvironment.setFontScale(device.fontScale)
        val app = RuntimeEnvironment.getApplication()
        Shadows.shadowOf(app.packageManager).addOrUpdateActivity(
            ActivityInfo().apply {
                name = ComponentActivity::class.java.name
                packageName = app.packageName
                this.theme = app.applicationInfo.theme
            }
        )
        val backend = DemoBackend().apply(scenario.backend)
        controller = MainController(backend, initialThemeMode = theme)
        if (!scenario.initializing) controller.start()
        val thumbs = ImageThumbnailCache(backend, File(app.cacheDir, "ui-${System.nanoTime()}"))
        activity = Robolectric.buildActivity(ComponentActivity::class.java).setup().get()
        WindowCompat.setDecorFitsSystemWindows(activity.window, false)
        activity.setContent {
            MobileRcloneTheme(darkTheme = theme == AppThemeMode.DARK) {
                if (content != null) {
                    content()
                } else {
                    MobileRcloneRoot(
                        controller = controller,
                        thumbnailCache = thumbs,
                        hasAllFilesPermission = { scenario.storagePermission },
                        requestAllFilesPermission = {},
                        onOpenExternalStream = { _, _, _, _, _ -> },
                        onOpenProxyContent = { _, _, _ -> },
                        onDownloadAndOpen = { _, _, _ -> },
                        onLaunchOAuth = {},
                        onTransfersStarted = {},
                        onShareText = { _, _ -> }
                    )
                }
            }
        }
        settle()
        if (!scenario.initializing) setState(scenario.state)
        scenario.act(this)
        settle()
    }

    fun close() {
        controller.dispose()
        activity.finish()
        Shadows.shadowOf(android.os.Looper.getMainLooper()).idle()
        // Detach the windows so that the next scenario starts with an empty screen.
        val wm = activity.getSystemService(WindowManager::class.java)
        windows().asReversed().forEach { runCatching { wm.removeViewImmediate(it) } }
    }

    private fun windows(): List<View> {
        val cls = Class.forName("android.view.WindowManagerGlobal")
        val global = cls.getMethod("getInstance").invoke(null)
        val views = cls.getDeclaredField("mViews").apply { isAccessible = true }.get(global) as List<*>
        return views.map { it as View }
    }

    private fun px(dp: Int) = dp * device.densityDpi / 160

    private fun isFullScreenWindow(v: View) = v.height >= px(device.heightDp) - 1

    private fun dispatchInsets() {
        val bars = WindowInsets.Builder()
            .setInsets(WindowInsets.Type.statusBars(), Insets.of(0, px(device.statusBarDp), 0, 0))
            .setInsets(WindowInsets.Type.navigationBars(), Insets.of(0, 0, 0, px(device.navBarDp)))
            .setVisible(WindowInsets.Type.systemBars(), true)
            .build()
        windows().filter(::isFullScreenWindow).forEach { it.dispatchApplyWindowInsets(bars) }
    }

    /** Draws every window (activity, dialogs, menus) in order, then the system bars, into a PNG. */
    fun capture(file: File): Bitmap {
        dispatchInsets()
        rule.waitForIdle()
        val w = px(device.widthDp)
        val h = px(device.heightDp)
        val root = RenderNode("screen").apply { setPosition(0, 0, w, h) }
        val canvas = root.beginRecording()
        canvas.drawColor(Color.BLACK)
        val loc = IntArray(2)
        windows().filter { it.visibility == View.VISIBLE }.forEach { v ->
            val lp = v.layoutParams as? WindowManager.LayoutParams
            if (lp != null && lp.flags and WindowManager.LayoutParams.FLAG_DIM_BEHIND != 0) {
                canvas.drawColor(Color.argb((lp.dimAmount * 255).toInt(), 0, 0, 0))
            }
            v.getLocationOnScreen(loc)
            canvas.save()
            canvas.translate(loc[0].toFloat(), loc[1].toFloat())
            v.draw(canvas)
            canvas.restore()
        }
        drawSystemBars(canvas, w, h)
        root.endRecording()

        val bitmap = ImageReader.newInstance(
            w, h, PixelFormat.RGBA_8888, 1,
            HardwareBuffer.USAGE_GPU_COLOR_OUTPUT or HardwareBuffer.USAGE_GPU_SAMPLED_IMAGE
        ).use { reader ->
            val renderer = HardwareRenderer()
            renderer.setSurface(reader.surface)
            renderer.setLightSourceGeometry(w / 2f, 0f, px(600).toFloat(), px(800).toFloat())
            renderer.setLightSourceAlpha(0.04f, 0.19f)
            renderer.setContentRoot(root)
            renderer.createRenderRequest().syncAndDraw()
            val image = reader.acquireNextImage()
            val plane = image.planes[0]
            val bmp = Bitmap.createBitmap(plane.rowStride / plane.pixelStride, h, Bitmap.Config.ARGB_8888)
            bmp.copyPixelsFromBuffer(plane.buffer)
            image.close()
            renderer.destroy()
            Bitmap.createBitmap(bmp, 0, 0, w, h)
        }
        file.parentFile?.mkdirs()
        FileOutputStream(file).use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return bitmap
    }

    /** A stand-in clock, battery and gesture pill, so that content under the bars is easy to spot. */
    private fun drawSystemBars(canvas: Canvas, w: Int, h: Int) {
        if (controller.state.value.isGridFullScreen) return
        val paint = Paint(Paint.ANTI_ALIAS_FLAG).apply {
            color = Color.rgb(128, 128, 128)
            textSize = px(13).toFloat()
        }
        val base = px(device.statusBarDp) * 0.68f
        canvas.drawText("9:41", px(20).toFloat(), base, paint)
        canvas.drawRoundRect(w - px(44).toFloat(), base - px(9), w - px(20).toFloat(), base, px(3).toFloat(), px(3).toFloat(), paint)
        val y = h - px(device.navBarDp) / 2f
        canvas.drawRoundRect(w / 2f - px(54), y - px(2), w / 2f + px(54), y + px(2), px(2).toFloat(), px(2).toFloat(), paint)
    }
}
