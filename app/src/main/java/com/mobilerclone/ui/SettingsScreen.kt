package com.mobilerclone.ui

import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import com.mobilerclone.JobHold
import com.mobilerclone.cache.AndroidMediaCompressor
import com.mobilerclone.cache.CacheLocation
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.rclone.TransferLimits
import com.mobilerclone.tags.FAVORITE
import com.mobilerclone.tags.tagProblem
import com.mobilerclone.ui.components.AppCard
import com.mobilerclone.ui.components.AppTopBar
import com.mobilerclone.ui.components.ChoiceChips
import com.mobilerclone.ui.components.FieldFrame
import com.mobilerclone.ui.components.FormField
import com.mobilerclone.ui.components.NumberRow
import com.mobilerclone.ui.components.SectionHeader
import com.mobilerclone.ui.components.SelectField
import com.mobilerclone.ui.components.SwitchRow
import com.mobilerclone.ui.components.TonalButton
import com.mobilerclone.ui.components.parseCount
import com.mobilerclone.ui.explorer.OTHER_TAG
import com.mobilerclone.ui.explorer.tagLabel
import com.mobilerclone.ui.theme.AppThemeMode
import com.mobilerclone.ui.theme.Dimens
import kotlinx.coroutines.delay

/** All settings of the app. Every change applies and is saved right away. */
@Composable
fun SettingsScreen(state: MainUiState, controller: MainController) {
    var showFormats by remember { mutableStateOf(false) }
    Scaffold(
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        topBar = { AppTopBar("Settings", subtitle = "Changes are saved right away") }
    ) { padding ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(horizontal = Dimens.gutter)
                .padding(bottom = 16.dp)
                .widthIn(max = Dimens.formMaxWidth)
        ) {
            // Takes the initial focus, which would otherwise go to the first box and open the keyboard.
            Section("Transfers", Modifier.focusable()) { Transfers(state.transferLimits, controller) }
            Section("Background jobs") { BackgroundJobSwitches(state, controller) }
            Section("Grid") { GridTag(state.tags, controller) }
            Section("Media cache") { MediaCache(state, controller, onOpenFormats = { showFormats = true }) }
            Section("Appearance") { Appearance(state, controller) }
        }
    }
    if (showFormats) {
        MediaFormatsDialog(
            initialConfig = state.mediaCacheConfig,
            onDismiss = { showFormats = false },
            onSave = { chosen ->
                showFormats = false
                controller.updateMediaCacheConfig(chosen)
            }
        )
    }
}

@Composable
private fun Section(title: String, modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) =
    Column(modifier) {
        SectionHeader(title, contentPadding = androidx.compose.foundation.layout.PaddingValues(top = 16.dp, bottom = 8.dp))
        AppCard(verticalArrangement = Arrangement.spacedBy(16.dp), content = content)
    }

@Composable
private fun Hint(text: String) =
    Text(text, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)

@Composable
private fun Transfers(limits: TransferLimits, controller: MainController) {
    val many = "This many can be slower, and some providers refuse so many connections."
    val range = 1..TransferLimits.MAX
    SavedNumberRow("Files to upload at once", limits.uploads, range, TransferLimits.SLIDER_MAX, many) {
        controller.setTransferLimits(controller.state.value.transferLimits.copy(uploads = it))
    }
    SavedNumberRow("Files to download at once", limits.downloads, range, TransferLimits.SLIDER_MAX, many) {
        controller.setTransferLimits(controller.state.value.transferLimits.copy(downloads = it))
    }
    Hint(
        "Counts single files over all running transfers together, not transfers. Applies to running transfers " +
            "too. Copies between two online remotes count as uploads."
    )
}

@Composable
private fun BackgroundJobSwitches(state: MainUiState, controller: MainController) = Column {
    SwitchRow(
        "Suspend all background jobs",
        state.jobSettings.suspended,
        controller::suspendJobs,
        supporting = "Uploads, downloads, copies and small copies of pictures wait until you turn this off."
    )
    SwitchRow(
        "Wait for Wi-Fi on mobile data",
        state.jobSettings.waitForWifi,
        controller::setWaitForWifi,
        supporting = if (state.jobHold == JobHold.MOBILE_DATA) {
            "You are on mobile data, so transfers and caching wait now."
        } else {
            "Transfers and caching stop on mobile data and go on with Wi-Fi. Opening files still works."
        }
    )
}

@Composable
private fun MediaCache(state: MainUiState, controller: MainController, onOpenFormats: () -> Unit) {
    val config = state.mediaCacheConfig
    fun change(edit: (MediaCacheConfig) -> MediaCacheConfig) =
        controller.updateMediaCacheConfig(edit(controller.state.value.mediaCacheConfig))

    Column {
        SwitchRow(
            "Keep small copies of pictures and videos",
            config.enabled,
            { on -> change { it.copy(enabled = on) } },
            supporting = "They go into a hidden .img folder next to your files, so previews load faster. " +
                "Your own files are never changed."
        )
        SwitchRow(
            "Continue in the background",
            config.backgroundCrawlEnabled,
            { on -> change { it.copy(backgroundCrawlEnabled = on) } },
            supporting = backgroundText(state.backgroundCacheStatus)
        )
    }
    FieldFrame("Folders that take part") {
        Column(verticalArrangement = Arrangement.spacedBy(16.dp)) {
            CachePlaces(config, onChange = { changed -> change { it.copy(enabled = changed.enabled, locations = changed.locations) } })
            AddPlace(state, config.locations) { place -> change { it.withPlace(place) } }
        }
    }
    SavedNumberRow(
        "Files to convert at once",
        config.parallelJobs,
        1..MediaCacheConfig.MAX_PARALLEL_JOBS,
        MediaCacheConfig.SLIDER_PARALLEL_JOBS,
        many = MANY_CONVERSIONS,
        help = CONVERSIONS_HELP
    ) { number -> change { it.copy(parallelJobs = number) } }
    TonalButton("Formats and quality…", onOpenFormats, Modifier.fillMaxWidth(), icon = Icons.Outlined.Tune)
    Column {
        SwitchRow(
            "Open the small copy of pictures first",
            config.prefersCopy(video = false),
            { on -> change { it.copy(preferCachedWhenOpening = on) } }
        )
        SwitchRow(
            "Open the small copy of videos first",
            config.prefersCopy(video = true),
            { on -> change { it.copy(preferCachedVideos = on) } },
            supporting = COPIES_FIRST_HELP
        )
        SwitchRow(
            "Show .img folders",
            config.showHiddenCacheFolders,
            { on -> change { it.copy(showHiddenCacheFolders = on) } },
            supporting = "Lists the hidden folders with the small copies. They are never cached themselves."
        )
    }
}

/** Adds the folder that is open under Files, or one that is typed in. */
@Composable
private fun AddPlace(state: MainUiState, places: List<CacheLocation>, onAdd: (CacheLocation) -> Unit) {
    val open = CacheLocation(state.currentRemote, state.currentPath)
    if (state.currentPath.isNotEmpty() && !state.isOnThisDevice && !state.mediaCacheConfig.covers(open.remote, open.path)) {
        TonalButton("Add the open folder", { onAdd(open) }, icon = Icons.Outlined.Add)
        Hint("${open.remote}:/${open.path}")
    }
    val remotes = state.onlineRemotes
    if (remotes.isEmpty()) {
        Hint("There are no online remotes yet. Add one under Remotes.")
        return
    }
    var chosen by remember { mutableStateOf<String?>(null) }
    var path by remember { mutableStateOf("") }
    val remote = chosen?.takeIf { it in remotes } ?: remotes.first()
    val place = CacheLocation(remote, path.trim().trim('/'))
    if (remotes.size > 1) SelectField("Remote", remote, remotes, { chosen = it }, { it })
    FormField(
        label = "Folder",
        value = path,
        onValueChange = { path = it },
        placeholder = "Pictures/2025",
        help = "With everything in it. Leave it empty for the whole remote."
    )
    TonalButton(
        if (place.path.isEmpty()) "Add the whole remote" else "Add folder",
        { onAdd(place); path = "" },
        enabled = place !in places,
        icon = Icons.Outlined.Add
    )
}

/** Chooses the tag that a double tap in the grid adds, from those that are known or by its name. */
@Composable
private fun GridTag(tags: ListedTags, controller: MainController) {
    var typed by remember { mutableStateOf<String?>(null) }
    val options = (listOf(FAVORITE, tags.gridTag) + tags.listed + tags.suggested).distinctBy { it.lowercase() }
    SelectField(
        "Double tap adds", if (typed == null) tags.gridTag else OTHER_TAG, options + OTHER_TAG,
        { tag ->
            typed = if (tag == OTHER_TAG) "" else null
            controller.tagging.setGridTag(tag)
        },
        { if (it == OTHER_TAG) "Another tag…" else tagLabel(it) },
        help = "Two quick taps on a picture or video in the grid add this tag. They never take it away."
    )
    val name = typed ?: return
    FormField(
        label = "Name of the tag",
        value = name,
        onValueChange = { typed = it },
        error = if (name.isBlank()) null else tagProblem(name)
    )
    TonalButton("Use this tag", { controller.tagging.setGridTag(name); typed = null }, enabled = tagProblem(name) == null)
}

@Composable
private fun Appearance(state: MainUiState, controller: MainController) {
    FieldFrame("Theme") {
        ChoiceChips(AppThemeMode.entries, state.themeMode, controller::setThemeMode, { it.displayName })
    }
    Column {
        SwitchRow(
            "Use the built-in image viewer",
            state.useBuiltinImageViewer,
            controller::setUseBuiltinImageViewer,
            supporting = "When off, pictures open in another app."
        )
        SwitchRow(
            "Use the built-in video player",
            state.useBuiltinVideoPlayer,
            controller::setUseBuiltinVideoPlayer,
            supporting = "When off, videos open in another app."
        )
    }
}

/**
 * A [NumberRow] that saves on its own, shortly after the last change, so that not every step of the
 * slider and every digit counts. Nothing is saved while the box holds something else than a number.
 */
@Composable
private fun SavedNumberRow(
    label: String,
    saved: Int,
    range: IntRange,
    sliderMax: Int,
    many: String,
    help: String? = null,
    onSave: (Int) -> Unit
) {
    var text by remember { mutableStateOf("$saved") }
    var sent by remember { mutableIntStateOf(saved) }
    LaunchedEffect(saved) {
        // Changed somewhere else, for example in the dialog under Files.
        if (saved != sent) {
            sent = saved
            text = "$saved"
        }
    }
    val save by rememberUpdatedState {
        parseCount(text, range)?.takeIf { it != sent }?.let { sent = it; onSave(it) }
        Unit
    }
    LaunchedEffect(text) {
        delay(SAVE_AFTER_MS)
        save()
    }
    DisposableEffect(Unit) { onDispose { save() } }
    NumberRow(label, text, { text = it }, range, sliderMax, many, help = help)
}

private const val SAVE_AFTER_MS = 400L

internal const val MANY_CONVERSIONS = "This many need a lot of free space and can slow down your phone."
internal const val COPIES_FIRST_HELP = "Where there is no copy, the original opens. The picture viewer and the video player " +
    "have a switch for this too, and remember what you chose last."

internal const val CONVERSIONS_HELP = "More is faster, but uses more battery and data. The phone works on at most " +
    "${AndroidMediaCompressor.MAX_CONVERTERS} at the same moment; the others load or save meanwhile."
