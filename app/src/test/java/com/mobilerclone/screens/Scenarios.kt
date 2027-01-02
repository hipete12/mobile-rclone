package com.mobilerclone.screens

import com.mobilerclone.JobHold
import com.mobilerclone.cache.BackgroundCacheStatus
import com.mobilerclone.cache.CachePause
import com.mobilerclone.cache.FolderCacheStatus
import com.mobilerclone.cache.CacheLocation
import com.mobilerclone.cache.CachedMediaEntry
import com.mobilerclone.cache.MediaCacheConfig
import com.mobilerclone.cache.MediaCacheManifest
import com.mobilerclone.cache.MediaKind
import com.mobilerclone.rclone.ClipboardEntry
import com.mobilerclone.rclone.ClipboardMode
import com.mobilerclone.rclone.ClipboardState
import com.mobilerclone.rclone.FileEntry
import com.mobilerclone.rclone.RcloneConfigHelper
import com.mobilerclone.rclone.StreamRegistration
import com.mobilerclone.upload.UploadBatchStatus
import com.mobilerclone.ui.AppTab
import com.mobilerclone.ui.EditorDocument
import com.mobilerclone.ui.ExplorerViewMode
import com.mobilerclone.ui.GridViewConfig
import com.mobilerclone.ui.ImageViewerState
import com.mobilerclone.tags.TagCondition
import com.mobilerclone.tags.TagFilter
import com.mobilerclone.tags.TagTable
import com.mobilerclone.tags.TagTest
import com.mobilerclone.ui.ListedTags
import com.mobilerclone.ui.MainUiState
import com.mobilerclone.ui.Mixed
import com.mobilerclone.ui.SortOrder
import com.mobilerclone.ui.SubfolderView
import com.mobilerclone.ui.ProgressDetailTarget
import com.mobilerclone.ui.VideoPlayerState

/** Every screen, dialog, sheet and menu. The numeric prefix groups the gallery by area. */
object Scenarios {
    private fun MainUiState.inAlbum(grid: Boolean = false) = copy(
        currentRemote = "公司网盘",
        currentPath = "Camera",
        entries = DemoData.album,
        currentFolderCacheManifest = DemoData.albumManifest,
        viewMode = if (grid) ExplorerViewMode.GRID else ExplorerViewMode.LIST
    )

    private val demoTags = ListedTags(
        tables = mapOf(
            "Camera" to TagTable.parse(
                "file,favorite,beach,blurry,家人 family\n" +
                    "夏日旅行 上海外滩.jpg,1,0.9,,1\nsunset.png,1,1,0.1,\nharbour.jpg,,0.85,0.2,\nmarket.jpg,,,1,1\n" +
                    "VID_20251209_101500.mp4,1,,,\nREADME.txt,,,1,\nEdited/,1,1,,\n"
            )
        ),
        known = listOf("favorite", "beach", "Work", "to print", "2026")
    )

    private fun MainUiState.tagged(grid: Boolean = false, filter: TagFilter? = null) =
        inAlbum(grid).copy(tags = demoTags.copy(filter = filter))

    private fun MainUiState.withSubfolders(change: (SubfolderView) -> SubfolderView = { it }): MainUiState {
        val edited = DemoData.album.filter { it.mimeType.startsWith("image/") }.take(4)
            .map { it.copy(path = "Camera/Edited/2025/A longer name of a folder/${it.name}") }
        return tagged(grid = true).copy(
            entries = DemoData.album.filterNot { it.isDir || it.mimeType.startsWith("text/") } + edited,
            subfolders = change(
                SubfolderView(
                    folders = setOf("Camera", "Camera/Edited", "Camera/Edited/2025", "Camera/Edited/2025/A longer name of a folder"),
                    manifests = mapOf("Camera" to DemoData.albumManifest), isRunning = false
                )
            )
        )
    }

    private fun MainUiState.held(hold: JobHold) = copy(
        jobHold = hold,
        uploadBatches = uploadBatches.map { if (it.status == UploadBatchStatus.UPLOADING) it.copy(status = UploadBatchStatus.QUEUED) else it }
    )

    private fun MainUiState.remotes() = copy(activeTab = AppTab.REMOTES)

    private val CHOSEN_PLACES = MediaCacheConfig(
        enabled = true,
        locations = listOf(CacheLocation("vault"), CacheLocation("gdrive", "Pictures/2025/A folder with quite a long name/Originals"))
    )

    private fun MainUiState.settings(config: MediaCacheConfig = MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("公司网盘")))) =
        inAlbum().copy(activeTab = AppTab.SETTINGS, mediaCacheConfig = config)

    private fun MainUiState.transfers() = copy(
        activeTab = AppTab.TRANSFERS,
        uploadBatches = DemoData.batches,
        transfers = DemoData.transfers
    )

    private val withJobs: DemoBackend.() -> Unit = { jobs = DemoData.transfers }

    private val images = DemoData.album.filter { it.mimeType.startsWith("image/") }

    /** An action of the folder: in the top bar where there is room, else in its menu. */
    private fun Robot.tapMenu(label: String) =
        if (runCatching { tap(label) }.isFailure) { tap("More options"); tap(label) } else Unit

    private fun viewer(index: Int): (MainUiState) -> MainUiState = {
        it.inAlbum().copy(
            imageViewer = ImageViewerState("公司网盘", images, index),
            currentFolderCacheManifest = DemoData.albumManifest
        )
    }

    private fun video(ready: Boolean = true, copy: Boolean = false): (MainUiState) -> MainUiState = {
        val entry = DemoData.root.first(RcloneConfigHelper::isVideoEntry)
        it.copy(
            videoPlayer = VideoPlayerState(
                "local", entry,
                copy = if (copy) entry.copy(name = "small.mp4", size = 48L * 1024 * 1024) else null,
                showCopy = copy,
                stream = if (ready) StreamRegistration("t", "http://127.0.0.1:1/stream/t/clip.mp4", "video/mp4", 1, "clip.mp4") else null,
                startMs = 245_000,
                loaded = listOf(0f..0.02f, 0.28f..0.46f)
            )
        )
    }

    private fun withCopies(s: MainUiState) = s.copy(
        currentFolderCacheManifest = MediaCacheManifest(
            entries = images.associate {
                it.name to CachedMediaEntry(it.name, it.size, it.modTimeMillis, MediaKind.IMAGE, cachedFileName = "${it.name}.webp")
            }
        )
    )

    private fun editor(isNew: Boolean = false, dirty: Boolean = false, name: String = "会议记录 notes.md"): (MainUiState) -> MainUiState = {
        val text = if (isNew) "" else DemoData.editorText
        it.copy(
            editorDoc = EditorDocument(
                "公司网盘", "资料/2025/December/$name", name,
                content = if (dirty) "$text\nchanged" else text, originalContent = text, isNew = isNew
            )
        )
    }

    private fun busyExplorer(s: MainUiState) = s.inAlbum().copy(
        mediaCacheConfig = MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("公司网盘"))),
        activeStream = StreamRegistration("t", "http://127.0.0.1:1/x", "video/mp4", 1, "Holiday clip 4K 60fps with a very long name.mp4"),
        clipboard = ClipboardState(ClipboardMode.COPY, listOf(ClipboardEntry("local", DemoData.root[4]))),
        folderCacheStatus = FolderCacheStatus(
            "公司网盘", "Camera", isSyncing = true, processedCount = 3, totalToProcess = 9, cachedItemCount = 3,
            totalOriginalBytes = 40_000_000, totalCachedBytes = 3_000_000
        ),
        backgroundCacheStatus = BackgroundCacheStatus(true, paused = CachePause.TRANSFER, processedFiles = 1204, totalFiles = 5310),
        uploadBatches = DemoData.batches.take(1)
    )

    val all: List<Scenario> = listOf(
        // Shell
        Scenario("00_loading", initializing = true),
        Scenario("01_snackbar_error", state = { it.copy(errorMessage = "webdav: 507 Insufficient Storage: quota exceeded for user zhangwei on cloud.example.cn") }),

        // Files
        Scenario("10_files_root"),
        Scenario("11_files_folder", state = { it.inAlbum() }, act = { waitForImages() }),
        Scenario("12_files_deep_path", state = {
            it.copy(
                currentRemote = DemoData.LONG_REMOTE,
                currentPath = "projects/2025/December/A folder with an exceptionally long descriptive name/中文资料库"
            )
        }),
        Scenario("13_files_empty", state = { it.copy(currentPath = "Empty", entries = emptyList()) }),
        Scenario("14_files_loading", state = { it.copy(entries = emptyList(), isLoadingFiles = true) }),
        Scenario("14b_files_reloading", state = { it.copy(isLoadingFiles = true) }),
        Scenario("14c_files_error", state = { it.copy(entries = emptyList(), isLoadingFiles = true) }, act = {
            setState { it.copy(isLoadingFiles = false, errorMessage = "couldn't list files: dial tcp 192.168.1.20:22: connect: no route to host") }
        }),
        Scenario("15_files_permission", storagePermission = false),
        Scenario("15b_files_permission_empty", storagePermission = false, state = { it.copy(entries = emptyList()) }),
        Scenario("16_files_all_banners", storagePermission = false, state = { busyExplorer(it).copy(currentRemote = "local") }),
        Scenario("17_files_banners", state = ::busyExplorer),
        Scenario("17c_files_suspended", state = { busyExplorer(it).held(JobHold.SUSPENDED) }),
        Scenario("17d_files_mobile_data", state = { busyExplorer(it).held(JobHold.MOBILE_DATA) }),
        Scenario("17e_files_suspended_quiet", state = { it.inAlbum().copy(jobHold = JobHold.SUSPENDED) }),
        Scenario("60b_transfers_mobile_data", backend = withJobs, state = { it.transfers().held(JobHold.MOBILE_DATA) }),
        Scenario("60c_transfers_suspended_empty", state = { it.copy(activeTab = AppTab.TRANSFERS, jobHold = JobHold.SUSPENDED) }),
        Scenario("75c_settings_mobile_data", state = { it.settings().copy(jobHold = JobHold.MOBILE_DATA) }, act = { scrollTo("Wait for Wi-Fi on mobile data") }),
        Scenario("17b_files_cached", state = {
            it.inAlbum().copy(
                mediaCacheConfig = MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("公司网盘"))),
                folderCacheStatus = FolderCacheStatus("公司网盘", "Camera", cachedItemCount = 8, totalOriginalBytes = 40_000_000, totalCachedBytes = 3_000_000),
                uploadBatches = DemoData.batches.filter { batch -> batch.id == "b-paused" }
            )
        }, act = { waitForImages() }),
        Scenario("18_files_selection", state = { s -> s.copy(selectedPaths = s.entries.take(5).map(FileEntry::path).toSet()) }),
        Scenario("19_files_search", act = { tap("Search"); setState { it.copy(searchQuery = "notes") } }),
        Scenario("19b_files_search_none", act = { tap("Search"); setState { it.copy(searchQuery = "zzz no such file") } }),
        Scenario("20_menu_remote", act = { tap("Switch storage") }),
        Scenario("21_menu_more", act = { tap("More options") }),
        Scenario("22_menu_add", act = { tap("Create or upload") }),
        Scenario("23_menu_file", state = { it.inAlbum() }, act = { tap("Actions", 2) }),
        Scenario("24_menu_folder", act = { tap("Actions") }),
        Scenario("24b_menu_folder_online", state = { it.inAlbum() }, act = { tap("Actions") }),
        Scenario("24c_menu_folder_chosen", state = {
            it.inAlbum().copy(mediaCacheConfig = MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("公司网盘", "Camera/Edited"))))
        }, act = { tap("Actions") }),
        Scenario("25_dialog_new_folder", act = { tap("Create or upload"); tap("New folder") }),
        Scenario("26_dialog_new_file", act = { tap("Create or upload"); tap("New note or text file") }),
        Scenario("27_dialog_rename", act = { scrollListTo("build.gradle.kts"); tap("Actions", 3); tap("Rename") }),
        Scenario("28_dialog_delete", state = { s -> s.copy(selectedPaths = s.entries.map(FileEntry::path).toSet()) }, act = { tapMenu("Delete") }),
        Scenario("29_dialog_device_upload", state = { it.inAlbum() }, act = {
            tap("Create or upload"); tap("Upload from this device…"); waitForImages()
        }),
        Scenario("30_grid", state = { it.inAlbum(grid = true) }, act = { waitForImages() }),
        Scenario("31_grid_no_labels", state = {
            it.inAlbum(grid = true).copy(gridConfig = GridViewConfig(4, 2, showLabels = false))
        }, act = { waitForImages() }),
        Scenario("32_grid_one_column", state = {
            it.inAlbum(grid = true).copy(gridConfig = GridViewConfig(1, 16))
        }, act = { waitForImages() }),
        Scenario("33_grid_six_columns", state = {
            it.inAlbum(grid = true).copy(gridConfig = GridViewConfig(6, 4))
        }, act = { waitForImages() }),
        Scenario("34_grid_selection", state = {
            it.inAlbum(grid = true).copy(selectedPaths = DemoData.album.drop(1).take(3).map(FileEntry::path).toSet())
        }, act = { waitForImages() }),
        Scenario("35_grid_fullscreen", state = { it.inAlbum(grid = true).copy(isGridFullScreen = true) }, act = { waitForImages() }),
        Scenario("36_dialog_grid_config", state = { it.inAlbum(grid = true) }, act = { waitForImages(); tapMenu("Grid layout") }),
        Scenario("37_dialog_media_cache", state = ::busyExplorer, act = { tapMenu("Media cache") }),
        Scenario("37b_dialog_media_cache_places", state = {
            busyExplorer(it).copy(
                folderCacheStatus = null,
                mediaCacheConfig = MediaCacheConfig(
                    enabled = true,
                    locations = listOf(CacheLocation("vault"), CacheLocation("gdrive", "Pictures/2025/A folder with quite a long name/Originals"))
                )
            )
        }, act = { tapMenu("Media cache"); scrollTo("Add the open folder") }),
        Scenario("37c_dialog_media_cache_local", act = { tapMenu("Media cache"); scrollTo("Cache now") }),
        Scenario("37d_dialog_media_cache_folder", state = ::busyExplorer, act = {
            tapMenu("Media cache"); scrollTo("Pictures")
        }),
        Scenario("37e_dialog_media_cache_many", state = ::busyExplorer, act = {
            tapMenu("Media cache"); type("Files to convert at once, number", "100")
        }),
        Scenario("37f_dialog_media_cache_wrong_number", state = ::busyExplorer, act = {
            tapMenu("Media cache"); type("Files to convert at once, number", "257")
        }),
        Scenario("37i_cache_other_folders", state = { s ->
            s.inAlbum().copy(
                mediaCacheConfig = MediaCacheConfig(enabled = true, locations = listOf(CacheLocation("公司网盘"))),
                backgroundCacheStatus = BackgroundCacheStatus(true, processedFiles = 1204, totalFiles = 5310, elsewhere = true)
            )
        }),
        Scenario("75d_settings_nothing_chosen", state = { it.settings(MediaCacheConfig(enabled = true)) }, act = { scrollTo("Files to convert at once") }),
        Scenario("38_dialog_media_cache_end", state = ::busyExplorer, act = {
            tapMenu("Media cache"); scrollTo("Show .img folders")
        }),

        Scenario("39_files_list_end", act = { swipeUp(); swipeUp(); swipeUp() }),
        Scenario("39b_menu_more_grid", state = { it.inAlbum(grid = true) }, act = { waitForImages(); tap("More options") }),
        Scenario("39c_grid_end", state = { it.inAlbum(grid = true) }, act = { waitForImages(); swipeUp(); swipeUp() }),
        Scenario("39d_dialog_delete_one", act = { scrollListTo("build.gradle.kts"); tap("Actions", 3); tap("Delete") }),
        Scenario("39e_menu_selection", state = { s -> s.copy(selectedPaths = s.entries.take(5).map(FileEntry::path).toSet()) }, act = {
            tapAny("More options", "Select all")
        }),
        Scenario("39f_grid_root", state = { it.copy(viewMode = ExplorerViewMode.GRID) }, act = { waitForImages() }),
        Scenario("39g_device_upload_picked", state = { it.inAlbum() }, act = {
            tap("Create or upload"); tap("Upload from this device…"); waitForImages(); tap("Camera"); waitForImages(); tap("Select all")
        }),

        // Tags
        Scenario("100_tags_list", state = { it.tagged() }, act = { waitForImages() }),
        Scenario("101_tags_grid", state = { it.tagged(grid = true) }, act = { waitForImages() }),
        Scenario("101b_tags_grid_other_tag", state = { it.tagged(grid = true).run { copy(tags = tags.copy(gridTag = "beach")) } }, act = { waitForImages() }),
        Scenario("77b_settings_grid_tag", state = { it.settings() }, act = { scrollTo("Keep small copies of pictures and videos") }),
        Scenario("77c_settings_grid_tag_typed", state = { it.settings() }, act = {
            scrollTo("Double tap adds"); tap("Double tap adds"); tap("Another tag…"); scrollTo("Use this tag")
        }),
        Scenario("102_tags_menu", state = { it.tagged() }, act = { tap("Actions", 2) }),
        Scenario("102b_tags_menu_folder", state = { it.tagged() }, act = { tap("Actions", 0) }),
        Scenario("103_tags_dialog", state = { it.tagged() }, act = { tap("Actions", 1); tap("Tags…") }),
        Scenario("104_tags_dialog_several", state = { s ->
            s.tagged().copy(selectedPaths = DemoData.album.drop(1).take(4).map(FileEntry::path).toSet())
        }, act = { tapMenu("Tags…") }),
        Scenario("105_tags_filtered", state = { it.tagged(filter = TagFilter.has("beach")) }, act = { waitForImages() }),
        Scenario("105b_tags_filtered_full_screen", state = {
            it.tagged(grid = true, filter = TagFilter.has("beach")).copy(isGridFullScreen = true)
        }, act = { waitForImages() }),
        Scenario("106_tags_filter", state = { it.tagged(filter = TagFilter.has("beach")) }, act = { tapMenu("Filter by tags") }),
        Scenario("106b_tags_filter_several", state = { it.tagged() }, act = { tapMenu("Filter by tags"); tap("beach"); tap("家人 family"); tap("Any of them") }),
        Scenario("106c_tags_filter_subfolders", state = { s ->
            s.tagged().copy(tags = ListedTags(known = demoTags.known))
        }, act = { tapMenu("Filter by tags") }),
        Scenario("106d_tags_filter_typed", state = { it.inAlbum() }, act = { tapMenu("Filter by tags"); tap("Type a tag…") }),
        Scenario("119a_double_tap", state = { it.inAlbum(grid = true) }, act = { waitForImages(); doubleTap("harbour.jpg", frames = 4) }),
        Scenario("119b_double_tap", state = { it.inAlbum(grid = true) }, act = { waitForImages(); doubleTap("harbour.jpg", frames = 10) }),
        Scenario("119c_double_tap", state = { it.inAlbum(grid = true) }, act = { waitForImages(); doubleTap("harbour.jpg", frames = 28) }),
        Scenario("118_tag_search", state = { s ->
            s.withSubfolders { it.copy(filter = TagFilter.has("beach"), seen = 312, isOnlyTagged = true) }
                .let { it.copy(tags = it.tags.copy(filter = TagFilter.has("beach"))) }
        }, act = { waitForImages() }),
        Scenario("118b_tag_search_running", state = { s ->
            s.withSubfolders { it.copy(filter = TagFilter.has("beach"), seen = 312, isRunning = true) }
                .let { it.copy(entries = emptyList(), sortOrder = SortOrder.RANDOM, tags = it.tags.copy(filter = TagFilter.has("beach"))) }
        }),
        Scenario("118c_tag_search_none", state = { s ->
            s.withSubfolders { it.copy(filter = TagFilter.has("beach"), seen = 312) }
                .let { it.copy(entries = emptyList(), tags = it.tags.copy(filter = TagFilter.has("beach"))) }
        }),
        Scenario("107_tags_filter_values", state = {
            it.tagged(
                filter = TagFilter(listOf(TagCondition("beach", TagTest.Above(0.8)), TagCondition("blurry", TagTest.Below(0.3))))
            )
        }, act = { tapMenu("Filter by tags") }),
        Scenario("107b_tags_filter_none", state = { it.inAlbum() }, act = { tapMenu("Filter by tags") }),
        Scenario("107c_tags_no_match", state = { it.tagged(filter = TagFilter.has("nothing")) }),
        Scenario("108_tags_sort", state = { s -> s.tagged().let { it.copy(tags = it.tags.copy(sortBy = "beach")) } }, act = { tap("More options") }),
        Scenario("108b_tags_sort_end", state = { s -> s.tagged().let { it.copy(tags = it.tags.copy(sortBy = "beach")) } }, act = {
            tap("More options"); scrollTo("Tag: 家人 family")
        }),
        Scenario("109_tags_damaged", state = { s ->
            s.inAlbum().copy(tags = ListedTags(errors = mapOf("Camera" to "The tags of this folder can't be used: .tags.csv can't be read, its first column isn't called “file”")))
        }),
        Scenario("110_subfolders", state = { it.withSubfolders() }, act = { waitForImages() }),
        Scenario("110b_subfolders_end", state = { it.withSubfolders() }, act = { waitForImages(); swipeUp(); waitForImages() }),
        Scenario("111_subfolders_random", state = { it.withSubfolders().copy(sortOrder = SortOrder.RANDOM, mixed = Mixed(5)) }, act = { waitForImages() }),
        Scenario("112_subfolders_searching", state = { it.withSubfolders { view -> view.copy(isRunning = true) } }, act = { waitForImages() }),
        Scenario("113_subfolders_notes", state = {
            it.withSubfolders { view -> view.copy(isFull = true, wasStopped = true, failed = mapOf("Camera/x" to "webdav: 403 Forbidden")) }
        }, act = { waitForImages() }),
        Scenario("114_subfolders_none", state = { it.withSubfolders().copy(entries = emptyList()) }),
        Scenario("115_subfolders_full_screen", state = {
            it.withSubfolders().copy(isGridFullScreen = true, gridConfig = GridViewConfig(4, 0))
        }, act = { waitForImages() }),
        Scenario("116_tags_viewer", state = { viewer(0)(it).copy(tags = demoTags) }, act = { waitForImages() }),
        Scenario("117_tags_viewer_dialog", state = { viewer(0)(it).copy(tags = demoTags) }, act = { tapMenu("Tags…") }),

        // Remotes
        Scenario("40_remotes", state = { it.remotes() }),
        Scenario("41_remotes_end", state = { it.remotes() }, act = { swipeUp(); swipeUp(); swipeUp() }),
        Scenario("41b_remotes_missing_base", backend = { remotes = DemoData.manyRemotes.filter { it.isCrypt } }, state = { it.remotes() }),
        Scenario("42_remotes_only_local", backend = { remotes = DemoData.manyRemotes.take(1) }, state = { it.remotes() }),
        Scenario("43_menu_remote_actions", state = { it.remotes() }, act = { tap("Remote actions", 1) }),
        Scenario("43b_menu_remotes_more", state = { it.remotes() }, act = { tap("More options") }),
        Scenario("44_dialog_security", state = { it.remotes().copy(security = DemoData.security) }, act = { tap("Details") }),
        Scenario("45_dialog_add_remote", state = { it.remotes() }, act = { tap("Add remote") }),
        Scenario("45b_dialog_add_remote_checked", state = { it.remotes() }, act = {
            tap("Add remote"); type("Name", "名字 not valid"); tap("Validate")
        }),
        Scenario("45c_dialog_add_drive", state = { it.remotes() }, act = {
            swipeUp(); swipeUp(); swipeUp(); tap("Google Drive", -1)
        }),
        Scenario("46_dialog_add_remote_type_menu", state = { it.remotes() }, act = { tap("Add remote"); tap("Type") }),
        Scenario("46b_dialog_add_remote_provider_menu", state = { it.remotes() }, act = { tap("Add remote"); tap("Provider") }),
        Scenario("47_dialog_edit_remote", state = { it.remotes() }, act = { tap("Remote actions", 1); tap("Edit") }),
        Scenario("48_dialog_edit_remote_end", state = { it.remotes() }, act = {
            tap("Remote actions", 1); tap("Edit"); scrollTo("Some legacy key")
        }),
        Scenario("48b_dialog_edit_remote_warning", state = { it.remotes() }, act = {
            tap("Remote actions", 1); tap("Edit"); scrollTo("some_legacy_key is not a known option for s3 and will be ignored by rclone")
        }),
        Scenario("49_dialog_option_picker", state = { it.remotes() }, act = { tap("Add remote"); tap("Add option") }),
        Scenario("49b_dialog_option_picker_custom", state = { it.remotes() }, act = {
            tap("Add remote"); tap("Add option"); type("Search options", "nothing like it"); tap("Add an option that is not listed")
        }),
        Scenario("50_dialog_crypt", state = { it.remotes() }, act = { tap("Remote actions", 1); tap("Add encrypted remote here") }),
        Scenario("51_dialog_crypt_end", state = { it.remotes() }, act = {
            tap("Remote actions", 0); tap("Add encrypted remote here")
            type("Password", "correct horse battery"); scrollTo("Encrypt folder names")
        }),
        Scenario("51b_dialog_crypt_generate", state = { it.remotes() }, act = {
            tap("Remote actions", 0); tap("Add encrypted remote here"); tap("Generate")
        }),
        Scenario("52_dialog_import", state = { it.remotes() }, act = { tap("More options"); tap("Import rclone.conf", -1) }),
        Scenario("52b_dialog_import_found", state = { it.remotes() }, act = {
            tap("More options"); tap("Import rclone.conf", -1); type("Contents of rclone.conf", DemoData.CONF)
            scrollTo("Keep the remotes I already have")
        }),
        Scenario("53_dialog_export", state = { it.remotes() }, act = { tap("More options"); tap("Export rclone.conf") }),
        Scenario("53b_dialog_backup", state = { it.remotes() }, act = { tap("More options"); tap("Encrypted backup") }),
        Scenario("53c_dialog_backup_restore", state = { it.remotes() }, act = {
            tap("More options"); tap("Encrypted backup"); tap("Restore")
        }),
        Scenario("54_dialog_remove_remote", state = { it.remotes() }, act = { tap("Remote actions", 1); tap("Remove") }),

        // Transfers
        Scenario("60_transfers", backend = withJobs, state = { it.transfers() }),
        Scenario("61_transfers_end", backend = withJobs, state = { it.transfers() }, act = { swipeUp(); swipeUp(); swipeUp() }),
        Scenario("62_transfers_empty", state = { it.copy(activeTab = AppTab.TRANSFERS) }),
        Scenario("62b_transfers_none_failed", backend = { jobs = DemoData.transfers.take(1) }, state = {
            it.copy(activeTab = AppTab.TRANSFERS, transfers = DemoData.transfers.take(1))
        }, act = { tap("Failed") }),
        Scenario("63_transfers_filter_failed", backend = withJobs, state = { it.transfers() }, act = { tap("Failed") }),
        Scenario("65_detail_batch", backend = withJobs, state = { it.transfers().copy(progressDetailTarget = ProgressDetailTarget.Batch("b-up")) }),
        Scenario("66_detail_batch_failed", backend = withJobs, state = { it.transfers().copy(progressDetailTarget = ProgressDetailTarget.Batch("b-fail")) }),
        Scenario("66b_detail_batch_done", backend = withJobs, state = { it.transfers().copy(progressDetailTarget = ProgressDetailTarget.Batch("b-done")) }),
        Scenario("67_detail_job", backend = withJobs, state = { it.transfers().copy(progressDetailTarget = ProgressDetailTarget.Job("job-7f3a91c2")) }),
        Scenario("68_detail_job_failed", backend = withJobs, state = { it.transfers().copy(progressDetailTarget = ProgressDetailTarget.Job("job-3")) }),
        Scenario("69_detail_media_cache", state = { busyExplorer(it).copy(progressDetailTarget = ProgressDetailTarget.MediaCache) }),
        Scenario("69b_detail_media_cache_idle", state = { it.copy(progressDetailTarget = ProgressDetailTarget.MediaCache) }),
        Scenario("69c_detail_gone", state = { it.copy(progressDetailTarget = ProgressDetailTarget.Job("nope")) }),

        // Settings
        Scenario("75_settings", state = { it.settings() }),
        Scenario("75b_settings_numbers", state = { it.settings() }, act = {
            type("Files to upload at once, number", "0")
            type("Files to download at once, number", "200")
        }),
        Scenario("76_settings_cache", state = { it.settings() }, act = { scrollTo("Formats and quality…") }),
        Scenario("76b_settings_places", state = { it.settings(CHOSEN_PLACES) }, act = { scrollTo("Files to convert at once") }),
        Scenario("77_settings_end", state = { it.settings() }, act = { scrollTo("Use the built-in video player") }),
        Scenario("78_settings_formats", state = { it.settings() }, act = { tap("Formats and quality…") }),

        // Editor
        Scenario("70_editor", state = editor()),
        Scenario("71_editor_new", state = editor(isNew = true, name = "a-new-note-with-a-really-long-file-name-that-does-not-fit.md")),
        Scenario("72_editor_saving", state = { editor(dirty = true)(it).copy(isSavingEditor = true) }),
        Scenario("72b_editor_dirty", state = editor(dirty = true)),
        Scenario("72c_editor_menu", state = editor(), act = { tap("More options") }),
        Scenario("73_editor_unsaved", state = editor(dirty = true), act = { tap("Close editor") }),

        // Image viewer
        Scenario("80_viewer", state = viewer(0), act = { waitForImages() }),
        Scenario("81_viewer_portrait", state = viewer(1), act = { waitForImages() }),
        Scenario("82_viewer_error", state = viewer(images.lastIndex), act = { waitForImages() }),
        Scenario("83_viewer_copies", state = { withCopies(viewer(4)(it)) }, act = { waitForImages() }),
        Scenario("83b_viewer_originals", state = { withCopies(viewer(4)(it)) }, act = { tap("Original quality"); waitForImages() }),

        // Video player
        Scenario("85_video", state = video()),
        Scenario("85b_video_paused", state = video(copy = true), act = { playback!!.pause(); settle() }),
        Scenario("85c_video_playing_plain", state = video(), act = { waitUntilHidden() }),
        Scenario("86_video_loading", state = video(ready = false)),
        Scenario("86b_video_ended", state = video(), act = {
            playback!!.run { positionMs = durationMs; playing = false; ended = true }
            settle()
        }),
        Scenario("87_video_original", state = video(copy = true), act = { tap("Original quality"); playback!!.pause(); settle() }),
        Scenario("88_video_error", state = video(), act = {
            playback!!.error = "The file may be damaged, or in a format that this phone can't play."
            settle()
        }),

        // Component kit
        Scenario("90_kit_controls", content = { ComponentSheet.Controls() }),
        Scenario("91_kit_rows", content = { ComponentSheet.Rows() }),
        Scenario("92_kit_form", content = { ComponentSheet.Form() }),
        Scenario("93_kit_form_end", content = { ComponentSheet.Form() }, act = { scrollTo("Original") }),
        Scenario("94_kit_form_menu", content = { ComponentSheet.Form() }, act = { tap("Provider") }),
        Scenario("95_kit_form_short", content = { ComponentSheet.ShortForm() }),
        Scenario("96_kit_dialog", content = { ComponentSheet.Dialog() }),
        Scenario("97_kit_empty", content = { ComponentSheet.Empty() })
    )
}
