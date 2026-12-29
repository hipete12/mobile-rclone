package com.mobilerclone.ui.components

import android.content.Context
import android.graphics.Color
import android.os.Build
import android.view.WindowManager
import androidx.activity.ComponentDialog
import androidx.activity.addCallback
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCompositionContext
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.platform.ComposeView
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.platform.ViewCompositionStrategy
import androidx.core.view.WindowCompat
import com.mobilerclone.ui.theme.appColors

/**
 * A dialog window which covers the whole screen on every Android version and reports the system bar and
 * keyboard insets to its content. (`Dialog(decorFitsSystemWindows = false)` is measured without the
 * system bars before Android 15.)
 */
@Composable
internal fun EdgeToEdgeDialog(onDismissRequest: () -> Unit, content: @Composable () -> Unit) {
    val view = LocalView.current
    val parent = rememberCompositionContext()
    val currentContent by rememberUpdatedState(content)
    val currentDismiss by rememberUpdatedState(onDismissRequest)
    val lightBars = !appColors.isDark

    val dialog = remember(view) {
        EdgeToEdgeWindow(view.context) { currentDismiss() }.apply {
            setContentView(
                ComposeView(context).apply {
                    setViewCompositionStrategy(ViewCompositionStrategy.DisposeOnDetachedFromWindowOrReleasedFromPool)
                    setParentCompositionContext(parent)
                    setContent { currentContent() }
                }
            )
        }
    }
    SideEffect { dialog.setLightBars(lightBars) }
    DisposableEffect(dialog) {
        dialog.show()
        onDispose { dialog.dismiss() }
    }
}

private class EdgeToEdgeWindow(context: Context, onBack: () -> Unit) :
    ComponentDialog(context, android.R.style.Theme_Translucent_NoTitleBar) {

    init {
        onBackPressedDispatcher.addCallback(this) { onBack() }
        window?.apply {
            WindowCompat.setDecorFitsSystemWindows(this, false)
            addFlags(
                WindowManager.LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS or WindowManager.LayoutParams.FLAG_DIM_BEHIND
            )
            setDimAmount(0.6f)
            @Suppress("DEPRECATION")
            statusBarColor = Color.TRANSPARENT
            @Suppress("DEPRECATION")
            navigationBarColor = Color.TRANSPARENT
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) isNavigationBarContrastEnforced = false
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                attributes = attributes.apply {
                    layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                }
            }
            @Suppress("DEPRECATION")
            setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
            setWindowAnimations(android.R.style.Animation_Dialog)
            setLayout(WindowManager.LayoutParams.MATCH_PARENT, WindowManager.LayoutParams.MATCH_PARENT)
        }
    }

    fun setLightBars(light: Boolean) {
        val target = window ?: return
        WindowCompat.getInsetsController(target, target.decorView).apply {
            isAppearanceLightStatusBars = light
            isAppearanceLightNavigationBars = light
        }
    }
}
