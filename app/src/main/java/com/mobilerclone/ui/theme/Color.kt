package com.mobilerclone.ui.theme

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.Immutable
import androidx.compose.runtime.ReadOnlyComposable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

/**
 * Colours which Material 3 has no role for. Read them through [appColors].
 *
 * In [MaterialTheme.colorScheme]: `background` is the window, `surface` the bars, `surfaceContainer*`
 * raised cards, menus and dialogs, `surfaceContainerHighest` tonal controls and inputs, `primary` the
 * accent for text and icons, `primaryContainer`/`secondaryContainer` the soft accent of selected
 * things, `onSurfaceVariant` secondary text, `outlineVariant` dividers, `error*` danger.
 */
@Immutable
data class AppColors(
    val isDark: Boolean,
    /** Fill of the one primary button of a view; pair with [onAccentFill]. */
    val accentFill: Color,
    val onAccentFill: Color,
    /** Encryption, vault and success only. */
    val secure: Color,
    val secureSoft: Color,
    val warn: Color,
    val warnSoft: Color,
    /** Of favorites. */
    val star: Color,
    /** Fill of the confirming button of a destructive dialog; pair with [onDangerFill]. */
    val dangerFill: Color,
    val onDangerFill: Color,
    /** Tertiary text, at least 12sp and never for essential information. */
    val textTertiary: Color
)

internal val DarkAppColors = AppColors(
    isDark = true,
    accentFill = Color(0xFF3069DB),
    onAccentFill = Color.White,
    secure = Color(0xFF34D399),
    secureSoft = Color(0xFF11332D),
    warn = Color(0xFFF5B94A),
    warnSoft = Color(0xFF38290F),
    star = Color(0xFFF5B94A),
    dangerFill = Color(0xFFC62828),
    onDangerFill = Color.White,
    textTertiary = Color(0xFF7585A3)
)

internal val LightAppColors = AppColors(
    isDark = false,
    accentFill = Color(0xFF2563EB),
    onAccentFill = Color.White,
    secure = Color(0xFF047857),
    secureSoft = Color(0xFFDFF5EA),
    warn = Color(0xFF985600),
    warnSoft = Color(0xFFFDF1DA),
    star = Color(0xFFC98400),
    dangerFill = Color(0xFFC62828),
    onDangerFill = Color.White,
    textTertiary = Color(0xFF6B7A94)
)

internal val LocalAppColors = staticCompositionLocalOf { DarkAppColors }

/** The colours of the current theme that go beyond [MaterialTheme.colorScheme]. */
val appColors: AppColors
    @Composable @ReadOnlyComposable
    get() = LocalAppColors.current

internal val DarkColors = darkColorScheme(
    primary = Color(0xFF6BA6FF),
    onPrimary = Color(0xFF0A1A36),
    primaryContainer = Color(0xFF1C2F55),
    onPrimaryContainer = Color(0xFFCFE0FF),
    inversePrimary = Color(0xFF8FBCFF),
    secondary = Color(0xFFA3B0C8),
    onSecondary = Color(0xFF0E1320),
    secondaryContainer = Color(0xFF1C2F55),
    onSecondaryContainer = Color(0xFFCFE0FF),
    tertiary = Color(0xFF34D399),
    onTertiary = Color(0xFF06281D),
    tertiaryContainer = Color(0xFF11332D),
    onTertiaryContainer = Color(0xFF34D399),
    background = Color(0xFF0E1320),
    onBackground = Color(0xFFE8EDF7),
    surface = Color(0xFF131A2A),
    onSurface = Color(0xFFE8EDF7),
    surfaceVariant = Color(0xFF222D45),
    onSurfaceVariant = Color(0xFFA3B0C8),
    surfaceTint = Color(0xFF131A2A),
    surfaceDim = Color(0xFF0E1320),
    surfaceBright = Color(0xFF2A3753),
    surfaceContainerLowest = Color(0xFF0E1320),
    surfaceContainerLow = Color(0xFF1A2337),
    surfaceContainer = Color(0xFF1A2337),
    surfaceContainerHigh = Color(0xFF1A2337),
    surfaceContainerHighest = Color(0xFF222D45),
    inverseSurface = Color(0xFF2A3753),
    inverseOnSurface = Color(0xFFE8EDF7),
    outline = Color(0xFF7585A3),
    outlineVariant = Color(0xFF263149),
    error = Color(0xFFFF8080),
    onError = Color(0xFF3D0A0E),
    errorContainer = Color(0xFF3D1B22),
    onErrorContainer = Color(0xFFFF8080),
    scrim = Color.Black
)

internal val LightColors = lightColorScheme(
    primary = Color(0xFF2563EB),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFE3ECFF),
    onPrimaryContainer = Color(0xFF1B4FCB),
    inversePrimary = Color(0xFF8FBCFF),
    secondary = Color(0xFF51607A),
    onSecondary = Color.White,
    secondaryContainer = Color(0xFFE3ECFF),
    onSecondaryContainer = Color(0xFF1B4FCB),
    tertiary = Color(0xFF047857),
    onTertiary = Color.White,
    tertiaryContainer = Color(0xFFDFF5EA),
    onTertiaryContainer = Color(0xFF047857),
    background = Color(0xFFF5F7FB),
    onBackground = Color(0xFF131B2E),
    surface = Color.White,
    onSurface = Color(0xFF131B2E),
    surfaceVariant = Color(0xFFEAEFF7),
    onSurfaceVariant = Color(0xFF51607A),
    surfaceTint = Color.White,
    surfaceDim = Color(0xFFDFE7F3),
    surfaceBright = Color.White,
    surfaceContainerLowest = Color(0xFFF5F7FB),
    surfaceContainerLow = Color.White,
    surfaceContainer = Color.White,
    surfaceContainerHigh = Color.White,
    surfaceContainerHighest = Color(0xFFEAEFF7),
    inverseSurface = Color(0xFF1F2A42),
    inverseOnSurface = Color(0xFFE8EDF7),
    outline = Color(0xFF6B7A94),
    outlineVariant = Color(0xFFDDE4EF),
    error = Color(0xFFC62828),
    onError = Color.White,
    errorContainer = Color(0xFFFDE7E7),
    onErrorContainer = Color(0xFFB71F1F),
    scrim = Color.Black
)
