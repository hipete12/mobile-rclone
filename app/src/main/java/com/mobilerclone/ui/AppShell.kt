package com.mobilerclone.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Cloud
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarDefaults
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.NavigationRail
import androidx.compose.material3.NavigationRailItem
import androidx.compose.material3.NavigationRailItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Snackbar
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.compositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Density
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.IconTile
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.components.color
import com.mobilerclone.ui.components.softColor
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.appColors

/**
 * Height that a visible snackbar takes at the bottom of the content area, else 0. Floating buttons add
 * it to their bottom padding so that the message never covers them.
 */
val LocalSnackbarSpace = compositionLocalOf { 0.dp }

private enum class Destination(val tab: AppTab, val label: String, val icon: ImageVector, val selectedIcon: ImageVector) {
    FILES(AppTab.EXPLORER, "Files", Icons.Outlined.Folder, AppIcons.Folder),
    REMOTES(AppTab.REMOTES, "Remotes", AppIcons.Remote, Icons.Filled.Cloud),
    TRANSFERS(AppTab.TRANSFERS, "Transfers", AppIcons.Transfers, AppIcons.Transfers),
    SETTINGS(AppTab.SETTINGS, "Settings", Icons.Outlined.Settings, Icons.Filled.Settings)
}

/**
 * Navigation around the main screens: a bar at the bottom, or a rail at the side on wide windows.
 * [content] is laid out between them, clear of the navigation bar, side cutouts and the keyboard; its
 * top bar has to extend under the status bar itself. [immersive] hides all of it.
 */
@Composable
fun AppShell(
    activeTab: AppTab,
    activeTransfersCount: Int,
    immersive: Boolean,
    snackbarHostState: SnackbarHostState,
    onSelectTab: (AppTab) -> Unit,
    content: @Composable () -> Unit
) {
    val wide = LocalConfiguration.current.screenWidthDp >= Dimens.wideLayout.value
    Row(Modifier.fillMaxSize()) {
        if (wide && !immersive) SideRail(activeTab, activeTransfersCount, onSelectTab)
        Scaffold(
            modifier = Modifier.weight(1f),
            contentWindowInsets = WindowInsets(0, 0, 0, 0),
            bottomBar = {
                if (!wide && !immersive) BottomBar(activeTab, activeTransfersCount, onSelectTab)
            }
        ) { padding ->
            val insets = when {
                immersive -> WindowInsets(0, 0, 0, 0)
                wide -> WindowInsets.safeDrawing.only(WindowInsetsSides.End + WindowInsetsSides.Bottom)
                else -> WindowInsets.safeDrawing.only(WindowInsetsSides.Horizontal)
            }
            val ownedByRail = if (wide && !immersive) {
                WindowInsets.safeDrawing.only(WindowInsetsSides.Start)
            } else {
                WindowInsets(0, 0, 0, 0)
            }
            var snackbarHeight by remember { mutableIntStateOf(0) }
            val density = LocalDensity.current
            Box(
                Modifier
                    .fillMaxSize()
                    .padding(padding)
                    .consumeWindowInsets(padding)
                    .consumeWindowInsets(ownedByRail)
                    .windowInsetsPadding(insets)
                    .imePadding()
            ) {
                val space: Dp = with(density) { snackbarHeight.toDp() }
                CompositionLocalProvider(LocalSnackbarSpace provides space, content = content)
                Box(
                    Modifier
                        .align(Alignment.BottomCenter)
                        .onSizeChanged { snackbarHeight = it.height }
                ) {
                    AppSnackbarHost(snackbarHostState)
                }
            }
        }
    }
}

@Composable
private fun DestinationIcon(destination: Destination, selected: Boolean, transfers: Int) {
    val icon = if (selected) destination.selectedIcon else destination.icon
    if (destination == Destination.TRANSFERS && transfers > 0) {
        BadgedBox(
            badge = {
                Badge(containerColor = appColors.accentFill, contentColor = appColors.onAccentFill) {
                    Text(if (transfers > 99) "99+" else transfers.toString())
                }
            }
        ) { Icon(icon, null) }
    } else {
        Icon(icon, null)
    }
}

@Composable
private fun DestinationLabel(destination: Destination) {
    // Four names side by side on a narrow phone with large text would be cut off.
    val narrow = LocalConfiguration.current.screenWidthDp < 360
    val density = LocalDensity.current
    val scale = if (narrow) density.fontScale.coerceAtMost(1.1f) else density.fontScale
    CompositionLocalProvider(LocalDensity provides Density(density.density, scale)) {
        Text(destination.label, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
private fun BottomBar(activeTab: AppTab, transfers: Int, onSelectTab: (AppTab) -> Unit) {
    val scheme = MaterialTheme.colorScheme
    val inset = NavigationBarDefaults.windowInsets.asPaddingValues().calculateBottomPadding()
    // Lower than the usual 80dp. Large text gets the room that it needs.
    val labels = 16.dp * (LocalDensity.current.fontScale - 1f).coerceAtLeast(0f)
    NavigationBar(
        Modifier.height(Dimens.bottomBarHeight + labels + inset), containerColor = scheme.surface, tonalElevation = 0.dp
    ) {
        Destination.entries.forEach { destination ->
            val selected = destination.tab == activeTab
            NavigationBarItem(
                selected = selected,
                onClick = { onSelectTab(destination.tab) },
                icon = { DestinationIcon(destination, selected, transfers) },
                label = { DestinationLabel(destination) },
                colors = NavigationBarItemDefaults.colors(
                    selectedIconColor = scheme.primary,
                    selectedTextColor = scheme.primary,
                    indicatorColor = scheme.primaryContainer,
                    unselectedIconColor = scheme.onSurfaceVariant,
                    unselectedTextColor = scheme.onSurfaceVariant
                )
            )
        }
    }
}

@Composable
private fun SideRail(activeTab: AppTab, transfers: Int, onSelectTab: (AppTab) -> Unit) {
    val scheme = MaterialTheme.colorScheme
    NavigationRail(
        containerColor = scheme.surface,
        windowInsets = WindowInsets.safeDrawing.only(WindowInsetsSides.Vertical + WindowInsetsSides.Start)
    ) {
        // Beside the title on tablets, centred on the low landscape phone.
        if (LocalConfiguration.current.screenHeightDp >= 480) Spacer(Modifier.height(8.dp)) else Spacer(Modifier.weight(1f))
        Destination.entries.forEach { destination ->
            val selected = destination.tab == activeTab
            NavigationRailItem(
                selected = selected,
                onClick = { onSelectTab(destination.tab) },
                icon = { DestinationIcon(destination, selected, transfers) },
                label = { DestinationLabel(destination) },
                colors = NavigationRailItemDefaults.colors(
                    selectedIconColor = scheme.primary,
                    selectedTextColor = scheme.primary,
                    indicatorColor = scheme.primaryContainer,
                    unselectedIconColor = scheme.onSurfaceVariant,
                    unselectedTextColor = scheme.onSurfaceVariant
                )
            )
        }
        Spacer(Modifier.weight(1f))
    }
}

/** Snackbars in the app's colours, at most 560dp wide. */
@Composable
fun AppSnackbarHost(hostState: SnackbarHostState, modifier: Modifier = Modifier) {
    SnackbarHost(hostState, modifier) { data ->
        Snackbar(
            snackbarData = data,
            modifier = Modifier.widthIn(max = 560.dp),
            shape = MaterialTheme.shapes.medium,
            containerColor = MaterialTheme.colorScheme.inverseSurface,
            contentColor = MaterialTheme.colorScheme.inverseOnSurface,
            actionColor = MaterialTheme.colorScheme.inversePrimary
        )
    }
}

/** Shown while the engine starts and the configuration vault is being opened. */
@Composable
fun LoadingScreen() {
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Column(
            modifier = Modifier.windowInsetsPadding(WindowInsets.systemBars).padding(Dimens.xl),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(Dimens.l, Alignment.CenterVertically)
        ) {
            IconTile(AppIcons.Vault, tint = Tone.SECURE.color(), containerColor = Tone.SECURE.softColor(), size = 64.dp)
            Text(
                "Unlocking your encrypted vault…",
                style = MaterialTheme.typography.titleMedium,
                textAlign = TextAlign.Center
            )
            CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.5.dp)
        }
    }
}
