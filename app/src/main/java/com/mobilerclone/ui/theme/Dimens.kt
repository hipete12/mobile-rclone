package com.mobilerclone.ui.theme

import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Shapes
import androidx.compose.ui.unit.dp

/** Spacing (4dp grid) and fixed sizes. */
object Dimens {
    val xs = 4.dp
    val s = 8.dp
    val m = 12.dp
    val l = 16.dp
    val xl = 24.dp
    val xxl = 32.dp

    /** Distance of all page content (titles, icons, cards, banners) from both screen edges. */
    val gutter = 16.dp

    /**
     * End padding of a row or bar that ends with a 48dp icon button: puts the 24dp glyph itself on
     * the [gutter] line.
     */
    val gutterForIconButton = 4.dp

    val topBarHeight = 56.dp
    val bottomBarHeight = 64.dp
    val touchTarget = 48.dp
    val icon = 24.dp
    val iconSmall = 20.dp
    val iconContainer = 40.dp
    val controlHeight = 40.dp
    val listRowHeight = 64.dp

    /** Where text starts in a list row with a leading icon: gutter + icon container + gap. */
    val listTextStart = 72.dp
    val progressHeight = 4.dp

    /** Lines that tell what is going on. They are often stacked above the files. */
    val lowRowHeight = 40.dp

    /** Dialogs and forms do not grow beyond these widths. */
    val dialogMaxWidth = 480.dp
    val formMaxWidth = 600.dp

    /** From this window width on, the app uses a navigation rail and forms open as centred dialogs. */
    val wideLayout = 600.dp
}

/** Controls 8dp, cards and menus 12dp, dialogs and sheets 16dp; use `CircleShape` for badges. */
internal val AppShapes = Shapes(
    extraSmall = RoundedCornerShape(8.dp),
    small = RoundedCornerShape(8.dp),
    medium = RoundedCornerShape(12.dp),
    large = RoundedCornerShape(16.dp),
    extraLarge = RoundedCornerShape(16.dp)
)
