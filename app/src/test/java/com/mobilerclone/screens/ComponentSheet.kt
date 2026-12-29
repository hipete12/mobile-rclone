package com.mobilerclone.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.PauseCircle
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.Stop
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.ui.components.AppCard
import com.mobilerclone.ui.components.AppDialog
import com.mobilerclone.ui.components.AppIconButton
import com.mobilerclone.ui.components.AppIcons
import com.mobilerclone.ui.components.AppTopBar
import com.mobilerclone.ui.components.BackButton
import com.mobilerclone.ui.components.Banner
import com.mobilerclone.ui.components.BarAction
import com.mobilerclone.ui.components.ChoiceChips
import com.mobilerclone.ui.components.DangerButton
import com.mobilerclone.ui.components.DetailRow
import com.mobilerclone.ui.components.DialogAction
import com.mobilerclone.ui.components.DialogText
import com.mobilerclone.ui.components.EmptyState
import com.mobilerclone.ui.components.EqualGrid
import com.mobilerclone.ui.components.FormField
import com.mobilerclone.ui.components.FullScreenDialog
import com.mobilerclone.ui.components.GhostButton
import com.mobilerclone.ui.components.IconTile
import com.mobilerclone.ui.components.ListRow
import com.mobilerclone.ui.components.PrimaryButton
import com.mobilerclone.ui.components.ProgressRow
import com.mobilerclone.ui.components.SectionHeader
import com.mobilerclone.ui.components.SelectField
import com.mobilerclone.ui.components.SliderRow
import com.mobilerclone.ui.components.StatusBadge
import com.mobilerclone.ui.components.SwitchRow
import com.mobilerclone.ui.components.TonalButton
import com.mobilerclone.ui.components.Tone
import com.mobilerclone.ui.components.entryIcon
import com.mobilerclone.ui.components.remoteIcon

/** The shared component kit on a few pages, to check it on its own. */
internal object ComponentSheet {
    private val barActions = listOf(
        BarAction(Icons.Outlined.Search, "Search", {}),
        BarAction(Icons.Outlined.Refresh, "Refresh", {}),
        BarAction(Icons.Outlined.Share, "Share", {}),
        BarAction(Icons.Outlined.Delete, "Delete", {}, danger = true)
    )

    @Composable
    private fun Page(content: @Composable () -> Unit) = Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Column(Modifier.navigationBarsPadding().verticalScroll(rememberScrollState())) { content() }
    }

    @OptIn(ExperimentalLayoutApi::class)
    @Composable
    fun Controls() = Page {
        AppTopBar(DemoData.LONG_REMOTE, subtitle = "/projects/2025/December/中文资料库", navigationIcon = { BackButton({}) }, actions = barActions)
        SectionHeader("Buttons")
        FlowRow(Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
            PrimaryButton("Add remote", {}, icon = Icons.Outlined.Add)
            TonalButton("Import", {})
            TonalButton("Remove", {}, danger = true)
            GhostButton("Cancel", {})
            DangerButton("Delete", {})
            PrimaryButton("Disabled", {}, enabled = false)
        }
        SectionHeader("Status")
        FlowRow(
            Modifier.padding(horizontal = 16.dp), horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            StatusBadge("Encrypted", Tone.SECURE, icon = AppIcons.Crypt)
            StatusBadge("Paused", Tone.WARN, icon = Icons.Outlined.PauseCircle)
            StatusBadge("Failed", Tone.DANGER, icon = Icons.Outlined.Close)
            StatusBadge("Uploading", Tone.INFO, icon = AppIcons.Transfers)
            StatusBadge("Queued", Tone.NEUTRAL)
        }
        Column(Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Banner("Encrypted vault is on", Tone.SECURE, message = "Your remote settings are stored encrypted on this device.", actionLabel = "Details")
            Banner("All files access needed", Tone.WARN, message = "Allow access to browse and transfer files on this device.", actionLabel = "Allow")
            Banner(
                "Streaming ${DemoData.LONG_NAME}", Tone.INFO,
                trailing = { AppIconButton(Icons.Outlined.Stop, "Stop", {}) }, progress = 0.4f
            )
            Banner("Could not load folder", Tone.DANGER, message = "webdav: 507 Insufficient Storage: quota exceeded for user zhangwei on cloud.example.cn")
        }
        AppCard(Modifier.padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            ProgressRow(0.42f, "17.0 MB of 48.1 MB, 2.4 MB/s, 13 s left", "42%")
            ProgressRow(null, "Preparing", "6 of 24")
            DetailRow("Destination", "${DemoData.LONG_REMOTE}:backup/2025/${DemoData.LONG_NAME}")
        }
        SectionHeader("Grid", trailing = { GhostButton("More", {}) })
        EqualGrid(DemoData.templates.take(5), 150.dp, Modifier.padding(horizontal = 16.dp)) { t, m ->
            AppCard(m, onClick = {}) { Text(t.displayName, style = MaterialTheme.typography.titleSmall) }
        }
    }

    @Composable
    fun Rows() = Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        Column(Modifier.navigationBarsPadding()) {
            AppTopBar("Files", subtitle = "14 items", actions = barActions.take(2), menuContent = {})
            LazyColumn {
                items(DemoData.root) { e ->
                    ListRow(
                        e.name,
                        supporting = if (e.isDir) "Folder" else RcloneConfigHelper.formatBytes(e.size),
                        leading = { IconTile(entryIcon(e)) },
                        trailing = { AppIconButton(Icons.Outlined.MoreVert, "Actions", {}) },
                        selected = e.name == "Camera",
                        onClick = {}
                    )
                }
                items(DemoData.manyRemotes) { r ->
                    ListRow(
                        r.name, supporting = r.endpoint, leading = { IconTile(remoteIcon(r)) },
                        trailing = { StatusBadge(r.type, Tone.NEUTRAL) }, trailingIsIconButton = false
                    )
                }
            }
        }
    }

    @Composable
    fun Form() = FullScreenDialog(
        "Add remote", {}, subtitle = "Amazon S3 compatible storage", confirmLabel = "Save",
        extraAction = DialogAction("Test", {})
    ) {
        FormField("Remote name", "公司网盘", {}, help = "Letters, digits, - and _")
        SelectField("Provider", DemoData.templates[1], DemoData.templates, {}, { it.displayName }, optionDetail = { it.category })
        FormField(
            "Endpoint", "https://s3.eu-central-1.backup-provider.example.com:9000/path", {}, required = true,
            error = "Endpoint must not include a trailing path",
            labelTrailing = { AppIconButton(Icons.Outlined.Close, "Remove", {}) }
        )
        FormField("Region", "", {}, placeholder = "us-east-1")
        FormField("Key", "", {}, enabled = false, placeholder = "Disabled")
        SwitchRow("Encrypt directory names", true, {}, supporting = "Folder names on the server are unreadable without the password.")
        SwitchRow("Show hidden folders", false, {})
        SliderRow("Image quality", "60% (balanced)", 60f, {}, 10f..95f)
        ChoiceChips(listOf("720 px", "1080 px", "1440 px", "4K", "Original"), "1440 px", {}, { it })
    }

    @Composable
    fun ShortForm() = FullScreenDialog("Short form", {}, confirmLabel = "Save") { FormField("Name", "x", {}) }

    @Composable
    fun Dialog() = AppDialog(
        "Delete 14 items?", {}, "Delete", destructive = true, extraAction = DialogAction("Discard", {}, danger = true)
    ) {
        DialogText("This permanently deletes them from local.")
        FormField("New name", DemoData.LONG_NAME, {})
    }

    @Composable
    fun Empty() = Surface(Modifier.fillMaxSize().fillMaxWidth(), color = MaterialTheme.colorScheme.background) {
        EmptyState(
            Icons.Outlined.CheckCircle, "No transfers yet", "Uploads, downloads and copies appear here with their progress.",
            actionLabel = "Browse files"
        )
    }
}
