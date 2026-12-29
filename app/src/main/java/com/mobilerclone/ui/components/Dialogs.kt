package com.mobilerclone.ui.components

import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.WindowInsetsSides
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.only
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.paneTitle
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.mobilerclone.ui.theme.Dimens

/** A further button of a dialog footer, left of Cancel. */
data class DialogAction(
    val label: String,
    val onClick: () -> Unit,
    val danger: Boolean = false,
    val enabled: Boolean = true
)

/**
 * Short dialog: a question, one or two inputs, or a short text. The title stays at the top, [content]
 * scrolls if it has to, and the buttons stay at the bottom right: [extraAction], [dismissLabel], then
 * the filled [confirmLabel] (red when [destructive]). A `null` label leaves the button out.
 *
 * [onDismissRequest] runs for the back gesture and taps outside; [onDismiss] for the dismiss button.
 * Content starts on the 24dp line of the title; its children are spaced by 12dp.
 */
@Composable
fun AppDialog(
    title: String,
    onDismissRequest: () -> Unit,
    confirmLabel: String?,
    onConfirm: () -> Unit = {},
    modifier: Modifier = Modifier,
    confirmEnabled: Boolean = true,
    destructive: Boolean = false,
    dismissLabel: String? = "Cancel",
    onDismiss: () -> Unit = onDismissRequest,
    extraAction: DialogAction? = null,
    content: @Composable ColumnScope.() -> Unit
) {
    Dialog(onDismissRequest = onDismissRequest, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .pointerInput(onDismissRequest) { detectTapGestures { onDismissRequest() } }
                .padding(horizontal = 20.dp, vertical = 24.dp),
            contentAlignment = Alignment.Center
        ) {
            Surface(
                modifier = modifier
                    .widthIn(max = Dimens.dialogMaxWidth)
                    .fillMaxWidth()
                    .pointerInput(Unit) { detectTapGestures { } }
                    .semantics { paneTitle = title },
                shape = MaterialTheme.shapes.extraLarge,
                color = MaterialTheme.colorScheme.surfaceContainerHigh,
                contentColor = MaterialTheme.colorScheme.onSurface,
                shadowElevation = 8.dp
            ) {
                Column {
                    Text(
                        title,
                        style = MaterialTheme.typography.titleLarge,
                        maxLines = 3,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier
                            .padding(start = 24.dp, end = 24.dp, top = 20.dp, bottom = 12.dp)
                            .semantics { heading() }
                    )
                    Column(
                        modifier = Modifier
                            .weight(1f, fill = false)
                            .fillMaxWidth()
                            .verticalScroll(rememberScrollState())
                            .padding(horizontal = 24.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                        content = content
                    )
                    DialogFooter(
                        confirmLabel = confirmLabel,
                        onConfirm = onConfirm,
                        confirmEnabled = confirmEnabled,
                        destructive = destructive,
                        dismissLabel = dismissLabel,
                        onDismiss = onDismiss,
                        extraAction = extraAction,
                        modifier = Modifier.padding(start = 16.dp, end = 24.dp, top = 12.dp, bottom = 16.dp)
                    )
                }
            }
        }
    }
}

/** Plain paragraph for [AppDialog]. */
@Composable
fun DialogText(text: String, modifier: Modifier = Modifier) = Text(
    text,
    modifier = modifier,
    style = MaterialTheme.typography.bodyMedium,
    color = MaterialTheme.colorScheme.onSurfaceVariant
)

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun DialogFooter(
    confirmLabel: String?,
    onConfirm: () -> Unit,
    confirmEnabled: Boolean,
    destructive: Boolean,
    dismissLabel: String?,
    onDismiss: () -> Unit,
    extraAction: DialogAction?,
    modifier: Modifier = Modifier
) {
    FlowRow(
        modifier = modifier.fillMaxWidth(),
        horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.End)
    ) {
        if (extraAction != null) {
            GhostButton(extraAction.label, extraAction.onClick, enabled = extraAction.enabled, danger = extraAction.danger)
        }
        if (dismissLabel != null) GhostButton(dismissLabel, onDismiss)
        if (confirmLabel != null) {
            if (destructive) {
                DangerButton(confirmLabel, onConfirm, enabled = confirmEnabled)
            } else {
                PrimaryButton(confirmLabel, onConfirm, enabled = confirmEnabled)
            }
        }
    }
}

/**
 * Long form, picker or detail view in its own window. On phones it fills the screen: a top bar with a
 * close cross, the body, and a footer that stays above the keyboard and the navigation bar. On wide
 * windows it is a centred dialog. Without [confirmLabel], [dismissLabel] and [footer] there is no footer.
 *
 * With [scrollable] the content scrolls as one column with 16dp gaps. Otherwise it gets the bounded height,
 * for a `LazyColumn(Modifier.weight(1f))`; then add [contentPadding] yourself where rows need the gutter.
 */
@Composable
fun FullScreenDialog(
    title: String,
    onDismissRequest: () -> Unit,
    subtitle: String? = null,
    confirmLabel: String? = null,
    onConfirm: () -> Unit = {},
    confirmEnabled: Boolean = true,
    dismissLabel: String? = if (confirmLabel != null) "Cancel" else null,
    extraAction: DialogAction? = null,
    actions: List<BarAction> = emptyList(),
    navigationIcon: @Composable () -> Unit = { CloseButton(onDismissRequest) },
    scrollable: Boolean = true,
    contentPadding: PaddingValues = PaddingValues(horizontal = Dimens.gutter, vertical = 16.dp),
    footer: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit
) {
    EdgeToEdgeDialog(onDismissRequest) {
        val configuration = LocalConfiguration.current
        val wide = configuration.screenWidthDp >= Dimens.wideLayout.value
        val hasFooter = footer != null || confirmLabel != null || dismissLabel != null || extraAction != null
        val bars = WindowInsets.systemBars.union(WindowInsets.displayCutout)
        val bottomInsets = WindowInsets.ime.union(bars.only(WindowInsetsSides.Bottom + WindowInsetsSides.Horizontal))

        val sheet = @Composable { modifier: Modifier ->
            Surface(
                modifier = modifier.semantics { paneTitle = title },
                shape = if (wide) MaterialTheme.shapes.extraLarge else androidx.compose.ui.graphics.RectangleShape,
                color = if (wide) MaterialTheme.colorScheme.surfaceContainerHigh else MaterialTheme.colorScheme.background,
                contentColor = MaterialTheme.colorScheme.onSurface
            ) {
                Column {
                    AppTopBar(
                        title = title,
                        subtitle = subtitle,
                        navigationIcon = navigationIcon,
                        actions = actions,
                        containerColor = if (wide) MaterialTheme.colorScheme.surfaceContainerHigh else MaterialTheme.colorScheme.surface,
                        windowInsets = if (wide) WindowInsets(0, 0, 0, 0) else topBarInsets
                    )
                    val body = Modifier
                        .weight(1f, fill = !wide || !scrollable)
                        .fillMaxWidth()
                        .then(if (hasFooter || wide) Modifier else Modifier.windowInsetsPadding(bottomInsets))
                    if (scrollable) {
                        Column(
                            modifier = body.verticalScroll(rememberScrollState()).padding(contentPadding),
                            verticalArrangement = Arrangement.spacedBy(16.dp),
                            content = content
                        )
                    } else {
                        Column(modifier = body, content = content)
                    }
                    if (hasFooter) {
                        Surface(color = if (wide) MaterialTheme.colorScheme.surfaceContainerHigh else MaterialTheme.colorScheme.surface) {
                            Column(if (wide) Modifier else Modifier.windowInsetsPadding(bottomInsets)) {
                                HorizontalDivider()
                                Box(Modifier.padding(horizontal = Dimens.gutter, vertical = 8.dp)) {
                                    if (footer != null) {
                                        footer()
                                    } else {
                                        DialogFooter(
                                            confirmLabel, onConfirm, confirmEnabled, false,
                                            dismissLabel, onDismissRequest, extraAction
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        if (wide) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .pointerInput(onDismissRequest) { detectTapGestures { onDismissRequest() } }
                    .windowInsetsPadding(WindowInsets.safeDrawing)
                    .padding(if (configuration.screenHeightDp < 480) 8.dp else 32.dp),
                contentAlignment = Alignment.Center
            ) {
                sheet(
                    Modifier
                        .widthIn(max = Dimens.formMaxWidth)
                        .fillMaxWidth()
                        .then(if (scrollable) Modifier else Modifier.fillMaxHeight())
                        .pointerInput(Unit) { detectTapGestures { } }
                )
            }
        } else {
            sheet(Modifier.fillMaxSize())
        }
    }
}
