package com.mobilerclone.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.staggeredgrid.LazyVerticalStaggeredGrid
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridCells
import androidx.compose.foundation.lazy.staggeredgrid.StaggeredGridItemSpan
import androidx.compose.foundation.lazy.staggeredgrid.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.CleaningServices
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Pause
import androidx.compose.material.icons.outlined.PlayArrow
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.onClick
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.components.AppCard
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.AppProgressBar
import com.mobilerclone.ui.components.AppTopBar
import com.mobilerclone.ui.components.BarAction
import com.mobilerclone.ui.components.ChoiceChips
import com.mobilerclone.ui.components.EmptyState
import com.mobilerclone.ui.components.IconTile
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.components.color
import com.mobilerclone.ui.theme.Dimens
import com.mobilerclone.ui.theme.tabular
import com.mobilerclone.ui.transfers.ErrorText
import com.mobilerclone.ui.transfers.RouteLine
import com.mobilerclone.ui.transfers.StatusBadge
import com.mobilerclone.ui.transfers.TransferView
import com.mobilerclone.ui.transfers.toView
import com.mobilerclone.upload.UploadBatchStatus
import kotlinx.coroutines.delay

private enum class TransferFilter(
    val label: String,
    val emptyIcon: ImageVector,
    val emptyTitle: String,
    val emptyText: String
) {
    ALL("All", AppIcons.Transfers, "No transfers yet", "Uploads, downloads, copies and moves show up here with their progress and speed."),
    ACTIVE("Active", AppIcons.Transfers, "Nothing is running", "Transfers that are running, waiting or paused show up here."),
    DONE("Done", Icons.Outlined.CheckCircle, "No completed transfers", "Finished transfers stay here until you clear them."),
    FAILED("Failed", Icons.Outlined.ErrorOutline, "No failed transfers", "Transfers that failed, stopped or were cancelled show up here.")
}

@Composable
fun TransfersScreen(
    state: MainUiState,
    controller: MainController
) {
    var filter by remember { mutableStateOf(TransferFilter.ALL) }

    val hasActive = state.transfers.any { it.status == "running" || it.status == "pending" } ||
        state.uploadBatches.any { it.isActive }
    LaunchedEffect(hasActive) {
        controller.refreshTransfers()
        while (hasActive) {
            delay(750)
            controller.refreshTransfers()
        }
    }

    val filteredBatches = remember(state.uploadBatches, filter) {
        state.uploadBatches.filter { b ->
            when (filter) {
                TransferFilter.ALL -> true
                TransferFilter.ACTIVE -> b.isActive || b.status == UploadBatchStatus.PAUSED
                TransferFilter.DONE -> b.status == UploadBatchStatus.COMPLETED
                TransferFilter.FAILED -> b.status == UploadBatchStatus.FAILED ||
                    b.status == UploadBatchStatus.INTERRUPTED ||
                    b.status == UploadBatchStatus.CANCELLED
            }
        }
    }
    val filteredJobs = remember(state.transfers, filter) {
        state.transfers.filter { j ->
            when (filter) {
                TransferFilter.ALL -> true
                TransferFilter.ACTIVE -> j.status == "running" || j.status == "pending"
                TransferFilter.DONE -> j.status == "completed"
                TransferFilter.FAILED -> j.status == "failed" || j.status == "cancelled"
            }
        }
    }

    val filterChips = @Composable { modifier: Modifier ->
        ChoiceChips(TransferFilter.entries, filter, { filter = it }, { it.label }, modifier)
    }
    // On a low window the filters scroll away with the list.
    val low = LocalConfiguration.current.screenHeightDp < 480

    Scaffold(
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        topBar = {
            Surface(color = MaterialTheme.colorScheme.surface) {
                Column {
                    AppTopBar(
                        title = "Transfers",
                        subtitle = transfersSummary(state),
                        actions = listOf(
                            BarAction(Icons.Outlined.Refresh, "Refresh", { controller.refreshTransfers() }),
                            BarAction(Icons.Outlined.CleaningServices, "Clear finished", { controller.clearFinishedTransfers() })
                        )
                    )
                    if (!low) filterChips(Modifier.padding(start = Dimens.gutter, end = Dimens.gutter, bottom = 4.dp))
                }
            }
        }
    ) { padding ->
        if (filteredBatches.isEmpty() && filteredJobs.isEmpty()) {
            Column(Modifier.fillMaxSize().padding(padding)) {
                if (low) filterChips(Modifier.padding(start = Dimens.gutter, end = Dimens.gutter, top = 8.dp))
                EmptyState(filter.emptyIcon, filter.emptyTitle, filter.emptyText, Modifier.weight(1f))
            }
        } else {
            LazyVerticalStaggeredGrid(
                columns = StaggeredGridCells.Adaptive(300.dp),
                modifier = Modifier.fillMaxSize().padding(padding),
                contentPadding = PaddingValues(
                    start = Dimens.gutter, end = Dimens.gutter, top = if (low) 8.dp else 16.dp, bottom = 16.dp
                ),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalItemSpacing = 8.dp
            ) {
                if (low) item(key = "filters", span = StaggeredGridItemSpan.FullLine) { filterChips(Modifier) }

                items(filteredBatches, key = { "batch:${it.id}" }, contentType = { "transfer" }) { batch ->
                    TransferCard(
                        view = batch.toView(),
                        onOpenDetail = { controller.openProgressDetail(ProgressDetailTarget.Batch(batch.id)) }
                    ) {
                        when {
                            batch.isActive -> {
                                AppIconButton(Icons.Outlined.Pause, "Pause", { controller.pauseUploadBatch(batch.id) })
                                AppIconButton(Icons.Outlined.Close, "Cancel", { controller.cancelUploadBatch(batch.id) })
                            }
                            batch.canResume -> {
                                AppIconButton(
                                    Icons.Outlined.PlayArrow, "Resume", { controller.resumeUploadBatch(batch.id) },
                                    tint = MaterialTheme.colorScheme.primary
                                )
                                AppIconButton(Icons.Outlined.Close, "Cancel", { controller.cancelUploadBatch(batch.id) })
                            }
                            else -> AppIconButton(Icons.Outlined.Close, "Dismiss", { controller.removeUploadBatch(batch.id) })
                        }
                    }
                }

                items(filteredJobs, key = { it.id }, contentType = { "transfer" }) { job ->
                    val active = job.status == "running" || job.status == "pending"
                    TransferCard(
                        view = job.toView(),
                        onOpenDetail = { controller.openProgressDetail(ProgressDetailTarget.Job(job.id)) },
                        actions = if (!active) null else {
                            { AppIconButton(Icons.Outlined.Close, "Cancel", { controller.cancelTransfer(job.id) }) }
                        }
                    )
                }
            }
        }
    }
}

/** "3 active, 3.7 MB/s, 2 failed, 3 done": what matters most comes first, as the line may be cut. */
private fun transfersSummary(state: MainUiState): String {
    val active = state.uploadBatches.count { it.isActive } +
        state.transfers.count { it.status == "running" || it.status == "pending" }
    val done = state.uploadBatches.count { it.status == UploadBatchStatus.COMPLETED } +
        state.transfers.count { it.status == "completed" }
    val failed = state.uploadBatches.count {
        it.status == UploadBatchStatus.FAILED || it.status == UploadBatchStatus.INTERRUPTED
    } + state.transfers.count { it.status == "failed" }
    val speed = RcloneConfigHelper.formatSpeed(
        state.uploadBatches.filter { it.isActive }.sumOf { it.speedBytesPerSec } +
            state.transfers.filter { it.status == "running" }.sumOf { it.speedBytesPerSec }
    )
    return buildList {
        add(if (active > 0) "$active active" else "Nothing running")
        if (speed.isNotBlank() && active > 0) add(speed)
        if (failed > 0) add("$failed failed")
        if (done > 0) add("$done done")
    }.joinToString(", ")
}

/** One transfer: what goes where, how far it is, and its status beside the buttons. */
@Composable
private fun TransferCard(
    view: TransferView,
    onOpenDetail: () -> Unit,
    actions: (@Composable () -> Unit)?
) {
    val unfinished = view.active || view.status.tone == Tone.WARN || view.status.tone == Tone.DANGER
    AppCard(
        onClick = onOpenDetail,
        contentPadding = PaddingValues(top = 12.dp),
        modifier = Modifier.semantics { onClick(label = "Show details", action = null) }
    ) {
        val side = Modifier.padding(horizontal = 12.dp)
        Row(side, verticalAlignment = Alignment.CenterVertically) {
            IconTile(view.icon, contentDescription = view.verb)
            Column(Modifier.weight(1f).padding(start = 12.dp)) {
                Text(
                    view.title,
                    style = MaterialTheme.typography.titleMedium,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis
                )
                RouteLine(view.from, view.to, Modifier.padding(top = 2.dp))
            }
        }

        if (unfinished) {
            AppProgressBar(
                // A transfer that rests has no moving bar, even if its size is not known.
                progress = view.fraction ?: if (view.active) null else 0f,
                modifier = side.padding(top = 12.dp),
                color = view.status.tone.color()
            )
            Column(side.padding(top = 8.dp)) {
                StatPair(view.percent, view.amount, view.speed.ifEmpty { null })
                StatPair(null, listOfNotNull(view.files, view.cached).joinToString(", ").ifEmpty { null }, view.timeLeft?.let { "$it left" })
            }
        }
        if (view.error.isNotBlank()) ErrorText(view.error, side.padding(top = 8.dp), maxLines = 4)

        Row(
            Modifier.fillMaxWidth().heightIn(min = 48.dp).padding(start = 12.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            FinishedFacts(view, showFacts = !unfinished, Modifier.weight(1f).padding(vertical = 8.dp))
            actions?.invoke()
        }
    }
}

/** Progress on the left, speed or time on the right. What does not fit moves to a line of its own. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun StatPair(strong: String?, start: String?, end: String?) {
    if (strong == null && start == null && end == null) return
    FlowRow(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
        Row(Modifier.padding(end = 12.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            if (strong != null) StatText(strong, weight = FontWeight.SemiBold, color = MaterialTheme.colorScheme.onSurface)
            StatText(start.orEmpty())
        }
        if (end != null) StatText(end)
    }
}

@Composable
private fun StatText(
    text: String,
    modifier: Modifier = Modifier,
    weight: FontWeight = FontWeight.Normal,
    color: Color = MaterialTheme.colorScheme.onSurfaceVariant
) = Text(text, style = MaterialTheme.typography.bodySmall.tabular(), fontWeight = weight, color = color, maxLines = 1, modifier = modifier)

/** The status; for a transfer that is over also its size, file count and average speed. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun FinishedFacts(view: TransferView, showFacts: Boolean, modifier: Modifier) {
    FlowRow(
        modifier,
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        StatusBadge(view.status)
        if (showFacts) {
            val centred = Modifier.align(Alignment.CenterVertically)
            val amount = if (view.transferred == view.total && view.total > 0L) {
                RcloneConfigHelper.formatBytes(view.total)
            } else {
                view.amount
            }
            amount?.let { StatText(it, centred) }
            view.files?.let { StatText(it, centred) }
            view.cached?.let { StatText(it, centred) }
            view.speed.ifEmpty { null }?.let { StatText("$it on average", centred) }
        }
    }
}
