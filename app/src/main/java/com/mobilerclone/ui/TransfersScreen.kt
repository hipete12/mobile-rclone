package com.mobilerclone.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Cancel
import androidx.compose.material.icons.filled.CleaningServices
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material3.AssistChip
import androidx.compose.material3.Card
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.RcloneConfigHelper
import kotlinx.coroutines.delay

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun TransfersScreen(
    state: MainUiState,
    controller: MainController
) {
    // Poll transfer queue every 1.5s while any transfer is active.
    val hasActive = state.transfers.any { it.status == "running" || it.status == "pending" }
    LaunchedEffect(hasActive) {
        while (hasActive) {
            delay(1500)
            controller.refreshTransfers()
        }
    }

    Scaffold(
        contentWindowInsets = androidx.compose.foundation.layout.WindowInsets(0, 0, 0, 0),
        topBar = {
            TopAppBar(
                windowInsets = androidx.compose.foundation.layout.WindowInsets(0, 0, 0, 0),
                title = { Text("Transfers") },
                actions = {
                    IconButton(onClick = { controller.refreshTransfers() }) {
                        Icon(Icons.Default.Refresh, contentDescription = "Refresh transfers")
                    }
                    IconButton(onClick = { controller.clearFinishedTransfers() }) {
                        Icon(Icons.Default.CleaningServices, contentDescription = "Clear finished")
                    }
                }
            )
        }
    ) { padding ->
        if (state.transfers.isEmpty()) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    "No transfers yet. Copy or move files between remotes to track progress here.",
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(24.dp)
                )
            }
        } else {
            LazyColumn(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(padding),
                contentPadding = PaddingValues(12.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                items(state.transfers, key = { it.id }) { job ->
                    Card(modifier = Modifier.fillMaxWidth()) {
                        Column(modifier = Modifier.padding(14.dp)) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.CenterVertically
                            ) {
                                Text(
                                    text = "${job.operation.uppercase()} • ${if (job.isDir) "Folder" else "File"}",
                                    fontWeight = FontWeight.SemiBold,
                                    modifier = Modifier.weight(1f)
                                )
                                AssistChip(onClick = {}, label = { Text(job.status.uppercase()) })
                                if (job.status == "running" || job.status == "pending") {
                                    IconButton(onClick = { controller.cancelTransfer(job.id) }) {
                                        Icon(Icons.Default.Cancel, contentDescription = "Cancel")
                                    }
                                }
                            }
                            Spacer(Modifier.height(4.dp))
                            Text(
                                text = "From: ${job.srcRemote}:${job.srcPath}",
                                style = MaterialTheme.typography.bodySmall
                            )
                            Text(
                                text = "To: ${job.dstRemote}:${job.dstPath}",
                                style = MaterialTheme.typography.bodySmall
                            )
                            if (job.totalBytes > 0) {
                                Spacer(Modifier.height(6.dp))
                                Text(
                                    text = "${RcloneConfigHelper.formatBytes(job.transferredBytes)} / ${RcloneConfigHelper.formatBytes(job.totalBytes)}",
                                    style = MaterialTheme.typography.labelSmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }
                            if (job.status == "running") {
                                Spacer(Modifier.height(6.dp))
                                LinearProgressIndicator(modifier = Modifier.fillMaxWidth())
                            }
                            if (job.error.isNotBlank()) {
                                Spacer(Modifier.height(4.dp))
                                Text(
                                    text = job.error,
                                    color = MaterialTheme.colorScheme.error,
                                    style = MaterialTheme.typography.bodySmall
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}
