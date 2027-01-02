//! `--screenshot-tour`: walks the app through its screens and saves one PNG per state.
//!
//! The base steps run on real data and are what CI checks. `--tour-states` adds steps with
//! injected demo data for states that are hard to reach on demand: failures, transfers in
//! progress, open menus, long lists. Nothing here runs outside the tour.
//!
//! To add a state, append a [`Step`] to [`STATE_STEPS`]. Every state step starts from a clean app:
//! no dialog, selection, message or injected data left over.

use super::tour_gallery::{self, Gallery};
use super::{icons, DesktopApp};
use crate::tags::{TagCondition, TagFilter, TagTest, FAVORITE};
use crate::models::SortOrder;
use crate::ui::tags::FilterDraft;
use crate::duplicates::{
    CheckStep, Comparison, DuplicateGroup, DuplicatePair, DuplicateView, Side, SidePicture, Which,
};
use crate::models::{DuplicateConfig, 
    AppTab, BackgroundCacheStatus, CacheLocation, CachePause, CachedMediaEntry, ClipboardEntry, ClipboardMode, ClipboardState, DesktopBatchItem, DesktopTransferBatch,
    ExplorerViewMode, FileEntry, FolderCacheStatus, GridViewConfig, MediaCacheConfig, ProgressDetailTarget,
    RemoteInfo, StreamRegistration, ThemeMode, TransferBatchDirection as Dir,
    TransferBatchItemStatus as ItemStatus, TransferBatchStatus as Status, TransferJob,
    ValidationResult, VideoCompressionAlgorithm,
};
use crate::state::PendingOpenWith;
use egui::{ColorImage, Context, Event, Modifiers, PointerButton, Pos2};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct ScreenshotTourConfig {
    pub output_dir: PathBuf,
    /// Folder of the local remote to open first; empty for its root.
    pub target_folder: String,
    /// Theme for all steps except `12_light_mode`; the saved setting when `None`.
    pub theme: Option<ThemeMode>,
    /// Also capture the injected states.
    pub states: bool,
}

struct Step {
    file: &'static str,
    /// Prepares the state. Returning `false` skips the step.
    setup: fn(&mut DesktopApp) -> bool,
    /// Clicks the first text on screen that contains one of these, trying them in order.
    click: &'static [&'static str],
    /// Matches to pass over before the one that is clicked.
    skip: usize,
    button: PointerButton,
    /// Drags the clicked text over this one instead of releasing the button.
    drag_to: &'static [&'static str],
    /// Frames to wait before the capture, for layout and loading to settle.
    frames: u32,
    ready: fn(&DesktopApp) -> bool,
    gallery: Option<Gallery>,
}

impl Step {
    const fn new(file: &'static str, setup: fn(&mut DesktopApp) -> bool) -> Self {
        Self {
            file,
            setup,
            click: &[],
            skip: 0,
            button: PointerButton::Primary,
            drag_to: &[],
            frames: 6,
            ready: settled,
            gallery: None,
        }
    }
    const fn click(mut self, targets: &'static [&'static str]) -> Self {
        self.click = targets;
        self
    }
    const fn right_click(mut self, targets: &'static [&'static str]) -> Self {
        self.click = targets;
        self.button = PointerButton::Secondary;
        self
    }
    const fn drag(mut self, from: &'static [&'static str], to: &'static [&'static str]) -> Self {
        self.click = from;
        self.drag_to = to;
        self
    }
    const fn skip(mut self, matches: usize) -> Self {
        self.skip = matches;
        self
    }
    const fn gallery(mut self, page: Gallery) -> Self {
        self.gallery = Some(page);
        self
    }
    const fn frames(mut self, frames: u32) -> Self {
        self.frames = frames;
        self
    }
    const fn ready(mut self, ready: fn(&DesktopApp) -> bool) -> Self {
        self.ready = ready;
        self
    }
}

fn settled(app: &DesktopApp) -> bool {
    !app.state.is_loading_files
        && app.state.in_flight_thumbs.is_empty()
        && app.state.pending_thumb_uploads.is_empty()
}

// ---------------------------------------------------------------------------------------------
// Steps
// ---------------------------------------------------------------------------------------------

const TOUR_GRID: GridViewConfig = GridViewConfig {
    columns: 3,
    spacing_px: 10,
    show_labels: true,
};

/// File names are part of the CI contract.
const BASE_STEPS: &[Step] = &[
    Step::new("01_explorer_list.png", |app| {
        app.state.active_tab = AppTab::Explorer;
        app.state.exit_grid_view();
        true
    }),
    Step::new("02_grid_options_dialog.png", |app| {
        app.explorer_dialogs.open_grid_config(&TOUR_GRID, false, true);
        true
    }),
    Step::new("03_masonry_grid.png", |app| {
        app.explorer_dialogs.show_grid_config = false;
        app.state.enter_grid_view(TOUR_GRID, false);
        true
    }),
    Step::new("04_fullscreen_grid.png", |app| {
        app.state.set_grid_full_screen(true);
        true
    }),
    Step::new("05_media_cache_dialog.png", |app| {
        app.state.set_grid_full_screen(false);
        app.explorer_dialogs.open_media_cache(&app.state.media_cache_config);
        true
    }),
    Step::new("06_remotes_vault.png", |app| {
        app.explorer_dialogs.show_media_cache = false;
        app.state.select_tab(AppTab::Remotes);
        true
    }),
    Step::new("07_add_remote_schema.png", |app| {
        app.remotes_dialogs.open_add_remote(&mut app.state);
        true
    })
    .ready(|app| app.state.active_schema.is_some()),
    Step::new("08_crypt_wizard.png", |app| {
        app.remotes_dialogs.show_add_edit = false;
        app.remotes_dialogs.open_crypt_wizard(&mut app.state);
        app.state.generate_crypt_secret(256, false);
        true
    })
    .ready(|app| app.state.last_entropy.is_some()),
    Step::new("09_text_editor.png", |app| {
        app.remotes_dialogs.show_crypt_wizard = false;
        app.state.select_tab(AppTab::Explorer);
        app.state.create_new_text_file("field_notes.md");
        if let Some(doc) = &mut app.state.editor_doc {
            doc.content = "# Field notes\n\n- Harbour survey, second visit\n- Photos are in the Camera Roll folder\n- 中文测试 · 繁體中文 · 日本語「写真・動画」 · 한국어 · Привет · Ελληνικά\n\n## To do\n\n1. Upload the panorama\n2. Check the encrypted backup\n".to_string();
        }
        true
    }),
    Step::new("10_transfers.png", |app| {
        app.state.close_editor();
        app.state.select_tab(AppTab::Transfers);
        true
    }),
    Step::new("11_image_viewer.png", |app| {
        app.state.select_tab(AppTab::Explorer);
        let image = app
            .state
            .visible_entries()
            .to_vec()
        .into_iter()
            .find(|e| !e.is_dir && crate::helpers::is_image_entry(e));
        match image {
            Some(entry) => {
                app.state.open_image_viewer(entry, false);
                true
            }
            None => false,
        }
    })
    .frames(30)
    .ready(|app| settled(app) && app.state.in_flight_viewer_images.is_empty()),
    Step::new("12_light_mode.png", |app| {
        app.state.close_image_viewer();
        app.state.select_tab(AppTab::Explorer);
        app.state.set_theme_mode(ThemeMode::Light);
        true
    }),
];

const STATE_STEPS: &[Step] = &[
    // Explorer
    Step::new("20_selection_and_clipboard.png", |app| {
        select_some(app, 3);
        set_clipboard(app, ClipboardMode::Copy);
        true
    }),
    Step::new("21_single_selection.png", |app| {
        select_some(app, 1);
        true
    }),
    Step::new("22_row_context_menu.png", |_| true).right_click(&["README", ".jpg", ".png"]),
    Step::new("23_row_more_menu.png", |_| true).click(&[icons::MORE]),
    Step::new("24_sort_menu.png", |_| true).click(&["Sort", icons::SORT]),
    Step::new("25_add_menu.png", |_| true).click(&["Add", icons::ADD]),
    Step::new("26_remote_select_open.png", |_| true).click(&["local"]),
    Step::new("27_rename_dialog.png", |app| {
        let Some(entry) = longest_name(app) else {
            return false;
        };
        app.explorer_dialogs.rename_value = entry.name.clone();
        app.explorer_dialogs.rename_target = Some(entry);
        true
    }),
    Step::new("28_delete_dialog.png", |app| {
        let entries = app.state.visible_entries();
        app.explorer_dialogs.delete_targets = Some(entries.iter().take(12).cloned().collect());
        true
    }),
    Step::new("29_new_folder_dialog.png", |app| {
        app.explorer_dialogs.new_folder_name = "New folder 新建文件夹".into();
        app.explorer_dialogs.show_new_folder = true;
        true
    }),
    Step::new("30_new_file_dialog.png", |app| {
        app.explorer_dialogs.new_file_name = "note.md".into();
        app.explorer_dialogs.show_new_file = true;
        true
    }),
    Step::new("31_open_with_dialog.png", |app| {
        app.state.pending_open_with = Some(PendingOpenWith {
            display_name: "holiday_clip.mp4".into(),
            target: "http://127.0.0.1:43121/stream/5f0c1b7ab35e4a0e/holiday_clip.mp4".into(),
            extension: "mp4".into(),
            is_stream: true,
        });
        true
    }),
    Step::new("32_upload_picker.png", |app| {
        app.state.load_local_picker_dir("");
        app.explorer_dialogs.show_local_upload_picker = true;
        true
    })
    .ready(|app| !app.state.local_picker_loading),
    Step::new("33_search_no_results.png", |app| {
        app.state.search_query = "invoice 2031".into();
        true
    }),
    Step::new("34_empty_folder.png", |app| {
        app.state.entries.clear();
        app.state.current_path = "Documents/Clients/2026/Empty folder".into();
        true
    }),
    Step::new("35_deep_path_banners.png", |app| {
        app.state.current_path =
            "Projects 2026 – Client Deliverables and Final Approved Exports (archive)/中文资料库/Harbour survey/Raw exports".into();
        inject_transfers(app);
        set_clipboard(app, ClipboardMode::Cut);
        app.state.active_stream = Some(StreamRegistration {
            token: "demo".into(),
            url: "http://127.0.0.1:43121/stream/demo".into(),
            mime_type: "video/mp4".into(),
            size: 7_340_032,
            file_name: "Quarterly all-hands recording with live captions and speaker notes 2026-12.mp4".into(),
        });
        app.state.media_cache_config.add_place(CacheLocation::new("gdrive-personal", "Pictures"));
        app.state.folder_cache_status = Some(FolderCacheStatus {
            is_syncing: true,
            processed_count: 14,
            total_to_process: 120,
            ..Default::default()
        });
        app.state.background_cache_status = cache_progress(None);
        true
    }),
    Step::new("35_upload_copies_left.png", |app| {
        inject_transfers(app);
        app.state.batches.retain(|b| b.id == "b5");
        let batch = &mut app.state.batches[0];
        (batch.pictures_cached, batch.pictures_to_cache, batch.is_caching) = (120, 300, true);
        true
    }),
    Step::new("36_grid_selected.png", |app| {
        app.state.enter_grid_view(
            GridViewConfig {
                columns: 5,
                ..TOUR_GRID
            },
            false,
        );
        select_some(app, 4);
        true
    }),
    Step::new("40_tags_in_list.png", |app| {
        inject_tags(app);
        select_some(app, 3);
        true
    }),
    Step::new("41_tags_dialog.png", |app| {
        inject_tags(app);
        app.state.known_tags.extend(["concert".into(), "To print 打印".into()]);
        let files = app.state.entries.iter().filter(|e| !e.is_dir).take(4).cloned().collect();
        app.state.open_tag_dialog(files);
        true
    }),
    Step::new("42_tag_filter_menu.png", |app| {
        inject_tags(app);
        true
    })
    .click(&["Tags", icons::TAG]),
    Step::new("42b_several_tags_menu.png", |app| {
        inject_tags(app);
        app.state.set_tag_filter(Some(TagFilter::has_tags(&["beach".into(), "blurry".into()], true)));
        true
    })
    .click(&["Tags", icons::TAG]),
    Step::new("43_filtered.png", |app| {
        inject_tags(app);
        app.state.set_tag_filter(Some(TagFilter::has("beach")));
        true
    }),
    Step::new("44_filter_dialog.png", |app| {
        inject_tags(app);
        let conditions = vec![
            TagCondition { tag: "beach".into(), test: TagTest::Above(0.8) },
            TagCondition { tag: "海边 seaside".into(), test: TagTest::HasNot },
        ];
        let filter = TagFilter { conditions, ..Default::default() };
        let tags = app.state.listed_tags();
        app.explorer_dialogs.tag_filter = Some(FilterDraft::new(Some(&filter), &tags, true));
        true
    }),
    Step::new("45_grid_tags.png", |app| {
        inject_tags(app);
        app.state.enter_grid_view(GridViewConfig { columns: 4, ..TOUR_GRID }, false);
        true
    }),
    Step::new("45b_grid_other_tag.png", |app| {
        inject_tags(app);
        app.state.grid_tag = "beach".into();
        app.state.enter_grid_view(GridViewConfig { columns: 4, ..TOUR_GRID }, false);
        true
    }),
    Step::new("46_subfolders.png", |app| {
        inject_tags(app);
        app.state.enter_grid_view(GridViewConfig { columns: 5, ..TOUR_GRID }, false);
        app.state.show_subfolders(true);
        true
    })
    .frames(30)
    .ready(found_all),
    Step::new("47_subfolders_random.png", |app| {
        app.state.enter_grid_view(GridViewConfig { columns: 5, ..TOUR_GRID }, false);
        app.state.show_subfolders(true);
        app.state.sort_by(SortOrder::Random);
        true
    })
    .frames(30)
    .ready(found_all),
    Step::new("48_tag_search.png", |app| {
        inject_tags(app);
        app.state.enter_grid_view(GridViewConfig { columns: 5, ..TOUR_GRID }, false);
        app.state.filter_by_tags(Some(TagFilter::has("beach")), true);
        true
    })
    .frames(30)
    .ready(found_all),
    Step::new("37_loading_folder.png", |app| {
        app.state.entries.clear();
        app.state.is_loading_files = true;
        true
    })
    .ready(|_| true),
    Step::new("38_error_toast.png", |app| {
        app.state.error_message = Some("Failed to list minio-homelab: operation error S3: ListObjectsV2, https response error StatusCode: 403, RequestID: 17F2A1B9C4, api error AccessDenied: The access key you provided does not have permission to read this bucket".into());
        true
    }),
    Step::new("39_status_toast.png", |app| {
        app.state.status_message = Some("Saved 年度报告 2026 最终版.pdf (2.3 MB) to /home/user/Downloads".into());
        true
    }),
    Step::new("84_video_playing.png", |app| open_video(app, "holiday_clip.mp4"))
        .ready(|app| {
            let player = app.state.video.as_ref().and_then(|v| v.player.as_ref());
            player.is_some_and(|p| p.position() > 1.0 || p.error().is_some())
        }),
    Step::new("85_video_broken.png", |app| open_video(app, "backup-2026-12-28.tar.gz")).ready(|app| {
        let player = app.state.video.as_ref().and_then(|v| v.player.as_ref());
        player.is_some_and(|p| p.error().is_some())
    }),
    Step::new("86_video_loading.png", |app| {
        let opened = open_video(app, "holiday_clip.mp4");
        app.state.video.as_mut().is_some_and(|video| {
            // Never becomes ready, and there is a small copy to switch to.
            video.copy = Some(video.entry.clone());
            video.show_copy = true;
            opened
        })
    })
    .frames(1)
    .ready(|_| true),
    Step::new("60_view_options_menu.png", |_| true).click(&[icons::ADJUST]),
    Step::new("61_grid_no_names.png", |app| {
        let config = GridViewConfig { columns: 7, spacing_px: 0, show_labels: false };
        app.state.enter_grid_view(config, false);
        true
    })
    .click(&[icons::MORE]),
    Step::new("62_folder_cached.png", |app| {
        inject_cached_folder(app);
        app.state.current_path = "Documents".into();
        true
    }),
    Step::new("63_folder_error.png", |app| {
        app.state.entries.clear();
        app.state.error_message = Some("Failed to list minio-homelab: AccessDenied: The access key you provided does not have permission to read this bucket".into());
        true
    }),
    Step::new("64_long_storage_name.png", |app| {
        app.state.remotes = many_remotes();
        app.state.current_remote = "nextcloud-family-shared-storage-with-a-very-long-name".into();
        app.state.current_path = "Shared/Quarterly_infrastructure_cost_review_with_vendor_annotations_and_signatures/2026".into();
        true
    }),
    Step::new("65_folder_menu.png", |app| {
        set_clipboard(app, ClipboardMode::Copy);
        app.state.entries.truncate(3);
        app.state.search_query = "nothing here".into();
        true
    })
    .right_click(&["No matching files"]),
    Step::new("66_dragging.png", |_| true).drag(&["alps_sunrise"], &["Documents"]),
    Step::new("67_crumb_menu.png", |app| {
        app.state.current_path = "Projects 2026 – Client Deliverables and Final Approved Exports (archive)/中文资料库/Harbour survey/Raw exports/Selected pictures for the annual report/Second round with comments".into();
        true
    })
    .click(&[icons::ELLIPSIS]),
    Step::new("68_media_cache_active.png", |app| {
        inject_cached_folder(app);
        app.state.background_cache_status = cache_progress(Some(CachePause::Transfer));
        app.explorer_dialogs.open_media_cache(&app.state.media_cache_config);
        app.explorer_dialogs.draft_media_cache.video_algorithm =
            VideoCompressionAlgorithm::ThumbnailOnly;
        true
    }),
    Step::new("69_upload_picker_selected.png", |app| {
        app.state.load_local_picker_dir("");
        app.explorer_dialogs.show_local_upload_picker = true;
        for entry in app.state.entries.iter().take(3) {
            app.state.local_picker_selected.insert(entry.path.clone(), entry.clone());
        }
        true
    })
    .ready(|app| !app.state.local_picker_loading),
    // Settings
    Step::new("80_settings.png", |app| {
        app.state.remotes = many_remotes();
        app.state.active_tab = AppTab::Settings;
        true
    }),
    Step::new("80g_settings_grid_tag.png", |app| {
        app.state.active_tab = AppTab::Settings;
        app.settings_page.grid_tag = Some("file".into());
        true
    }),
    Step::new("80e_settings_nothing_chosen.png", |app| {
        app.state.remotes = many_remotes();
        app.state.active_tab = AppTab::Settings;
        app.state.media_cache_config.enabled = true;
        true
    }),
    Step::new("80f_duplicates_nothing_chosen.png", |app| {
        app.state.remotes = many_remotes();
        app.state.active_tab = AppTab::Duplicates;
        app.state.media_cache_config.enabled = true;
        true
    }),
    Step::new("80c_settings_suspended.png", |app| {
        app.state.active_tab = AppTab::Settings;
        app.state.suspend_jobs(true);
        true
    }),
    Step::new("80d_files_suspended.png", |app| {
        inject_cached_folder(app);
        inject_transfers(app);
        app.state.suspend_jobs(true);
        for batch in &mut app.state.batches {
            if batch.status == Status::Running {
                batch.status = Status::Waiting;
                batch.speed_bytes_per_sec = 0.0;
            }
        }
        true
    }),
    Step::new("80b_settings_many_files.png", |app| {
        app.state.active_tab = AppTab::Settings;
        app.state.set_parallel_files(64, 250);
        true
    }),
    Step::new("81_settings_chosen_places.png", |app| {
        app.state.set_parallel_files(4, 4);
        app.state.remotes = many_remotes().into_iter().take(5).collect();
        app.state.active_tab = AppTab::Settings;
        app.state.current_remote = "gdrive-personal".into();
        app.state.current_path = "Family/Summer 2025".into();
        app.state.media_cache_config = MediaCacheConfig {
            enabled: true,
            locations: vec![
                CacheLocation::new("minio-homelab", ""),
                CacheLocation::new("gdrive-personal", "Pictures/2025"),
                CacheLocation::new("vault_crypt", "照片/A folder with quite a long name/Originals/Edited"),
            ],
            ..Default::default()
        };
        let excluded = vec![
            CacheLocation::new("minio-homelab", ""),
            CacheLocation::new("gdrive-personal", "Pictures/Series and time lapses"),
        ];
        let config = DuplicateConfig { excluded, ..app.state.duplicate_config.clone() };
        app.state.set_duplicate_config(config);
        app.state.service_running = true;
        true
    }),
    Step::new("82_media_cache_chosen_places.png", |app| {
        app.state.current_remote = "gdrive-personal".into();
        app.explorer_dialogs.open_media_cache(&app.state.media_cache_config);
        true
    }),
    Step::new("83_add_menu.png", |_| true).click(&["Add"]),
    // Transfers
    Step::new("40_transfers_active.png", |app| {
        app.state.active_tab = AppTab::Transfers;
        inject_transfers(app);
        true
    }),
    Step::new("41_batch_detail.png", |app| {
        app.state.active_tab = AppTab::Transfers;
        inject_transfers(app);
        app.state.progress_detail_target = Some(ProgressDetailTarget::Batch("b1".into()));
        true
    }),
    Step::new("42_batch_detail_failed.png", |app| {
        app.state.active_tab = AppTab::Transfers;
        inject_transfers(app);
        std::sync::Arc::make_mut(&mut app.state.batches[2].items).rotate_left(16);
        app.state.progress_detail_target = Some(ProgressDetailTarget::Batch("b3".into()));
        true
    }),
    Step::new("43_job_detail.png", |app| {
        app.state.active_tab = AppTab::Transfers;
        inject_transfers(app);
        app.state.progress_detail_target = Some(ProgressDetailTarget::Job("j3".into()));
        true
    }),
    Step::new("44_batch_detail_paused.png", |app| {
        app.state.active_tab = AppTab::Transfers;
        inject_transfers(app);
        app.state.progress_detail_target = Some(ProgressDetailTarget::Batch("b4".into()));
        true
    }),
    Step::new("45_transfers_completed.png", |app| {
        app.state.active_tab = AppTab::Transfers;
        inject_transfers(app);
        true
    })
    .click(&["Completed"]),
    Step::new("46_transfers_none_failed.png", |app| {
        app.state.active_tab = AppTab::Transfers;
        true
    })
    .click(&["Failed"]),
    Step::new("47_preview_cache_detail.png", |app| {
        app.state.active_tab = AppTab::Transfers;
        inject_cache_sync(app);
        app.state.progress_detail_target = Some(ProgressDetailTarget::MediaCache);
        true
    }),
    Step::new("48_preview_cache_card.png", |app| {
        app.state.active_tab = AppTab::Transfers;
        inject_cache_sync(app);
        inject_transfers(app);
        app.state.transfers.rotate_left(2);
        app.state.batches.clear();
        true
    }),
    // Remotes
    Step::new("50_remotes_many.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.state.remotes = many_remotes();
        true
    }),
    Step::new("51_edit_remote.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        let Some(remote) = app.state.remotes.iter().find(|r| r.r#type == "s3").cloned() else {
            return false;
        };
        app.remotes_dialogs
            .open_edit_remote(&remote.name, &remote.r#type, &mut app.state);
        true
    })
    .ready(|app| app.state.active_schema.is_some()),
    Step::new("52_delete_remote.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.remotes_dialogs.delete_remote_target = Some("nextcloud-family-shared-storage".into());
        true
    }),
    Step::new("53_import_conf.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.remotes_dialogs.show_import_conf = true;
        app.remotes_dialogs.import_merge = true;
        app.remotes_dialogs.import_conf_text = "[archive-b2]\ntype = b2\naccount = demo\n\n[team-drive]\ntype = drive\nscope = drive.readonly\n\n[公司网盘]\ntype = sftp\nhost = files.example.com\n".into();
        true
    }),
    Step::new("54_pq_backup.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.remotes_dialogs.show_pq_vault = true;
        true
    }),
    Step::new("57_pq_restore.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.remotes_dialogs.show_pq_vault = true;
        app.remotes_dialogs.pq_restore = true;
        app.remotes_dialogs.pq_merge = true;
        app.remotes_dialogs.pq_import_b64 = "UFFSQ0xPTkUx7mW3s0oV9m1dD2QxYk9wZ1R1c2VyZGF0YQ".repeat(40);
        true
    }),
    Step::new("58_remote_validation_errors.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.remotes_dialogs.open_add_remote(&mut app.state);
        app.remotes_dialogs.form_name = "minio-lab".into();
        app.state.active_validation = Some(ValidationResult {
            valid: false,
            field_errors: [
                ("access_key_id", "Enter the access key of an account that can list this bucket"),
                ("region", "Invalid string value: unknown region \"eu-nowhere\""),
                ("chunk_size", "Invalid SizeSuffix value: strconv.ParseFloat: parsing \"5 potatoes\": invalid syntax"),
            ]
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .into(),
            warnings: vec!["Unknown option \"acces_key\" for backend \"s3\"".into()],
            ..Default::default()
        });
        true
    })
    .ready(|app| app.state.active_schema.is_some()),
    Step::new("59_add_drive_advanced.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.remotes_dialogs
            .open_add_remote_with("drive", "", &mut app.state);
        app.remotes_dialogs.show_advanced_options = true;
        true
    })
    .ready(|app| app.state.active_schema.is_some()),
    Step::new("60_remote_type_menu.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.remotes_dialogs.open_add_remote(&mut app.state);
        true
    })
    .ready(|app| app.state.active_schema.is_some())
    .click(&["S3 / MinIO"]),
    Step::new("61_remote_presets_menu.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.remotes_dialogs
            .open_add_remote_with("s3", "AWS", &mut app.state);
        true
    })
    .ready(|app| app.state.active_schema.is_some())
    .click(&[icons::CARET_DOWN])
    .skip(2),
    Step::new("62_remotes_header_menu.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        true
    })
    .click(&[icons::MORE]),
    Step::new("55_security_info.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.remotes_dialogs.show_security_info = true;
        true
    }),
    Step::new("56_exported_text.png", |app| {
        app.state.active_tab = AppTab::Remotes;
        app.state.exported_text_modal = Some(crate::state::ExportedTextModal {
            title: "Encrypted backup (.pqrclone)".into(),
            content: "UFFSQ0xPTkUx7mW3s0oV9m1dD2QxYk9wZ1R1c2VyZGF0YQ".repeat(40),
        });
        true
    }),
    // Editor
    Step::new("70_editor_saved.png", |app| {
        open_editor(app, "# README\n\nThis file has no changes.\n");
        if let Some(doc) = &mut app.state.editor_doc {
            doc.original_content = doc.content.clone();
            doc.is_new = false;
        }
        true
    }),
    Step::new("70b_editor_close_question.png", |app| {
        open_editor(app, "# README\n\nThis text isn't saved.\n");
        app.state.request_close_editor();
        true
    }),
    Step::new("71_editor_long_save_error.png", |app| {
        let line = "- A long line that has to wrap at the window edge, 中文内容也要正确换行, because notes are often written without any line breaks at all and the text must stay readable.\n\tindented\n";
        open_editor(app, &line.repeat(40));
        app.state.error_message = Some("Failed to save: operation error S3: PutObject, https response error StatusCode: 403, api error AccessDenied".into());
        true
    }),
    // Image viewer
    Step::new("75_viewer_portrait.png", |app| open_viewer(app, "portrait"))
        .frames(30)
        .ready(viewer_ready),
    Step::new("76_viewer_many.png", |app| {
        if !open_viewer(app, "dunes") {
            return false;
        }
        if let Some(viewer) = &mut app.state.image_viewer {
            viewer.entries = vec![viewer.entries.to_vec(); 7].concat().into();
        }
        app.state.set_image_viewer_index(20);
        true
    })
    .frames(30)
    .ready(viewer_ready),
    Step::new("76b_viewer_copies.png", |app| {
        inject_cached_folder(app);
        open_viewer(app, "dunes")
    })
    .frames(30)
    .ready(viewer_ready),
    Step::new("77_viewer_failed.png", |app| {
        let Some(entry) = app.state.entries.iter().find(|e| e.name == "README.md").cloned() else {
            return false;
        };
        app.state.open_image_viewer(entry.clone(), false);
        if let Some(viewer) = &mut app.state.image_viewer {
            viewer.entries = vec![entry].into();
            viewer.current_index = 0;
        }
        app.state.request_viewer_images_around();
        true
    })
    .frames(30)
    .ready(viewer_ready),
    Step::new("78_viewer_loading.png", |app| {
        if !open_viewer(app, "alps") {
            return false;
        }
        if let Some(viewer) = &mut app.state.image_viewer {
            std::sync::Arc::make_mut(&mut viewer.entries)[viewer.current_index].path = "still/loading.jpg".into();
        }
        true
    }),
    Step::new("79_viewer_no_bars.png", |app| {
        let opened = open_viewer(app, "forest");
        if let Some(viewer) = &mut app.state.image_viewer {
            viewer.show_chrome = false;
        }
        opened
    })
    .frames(30)
    .ready(viewer_ready),
    // Duplicates
    Step::new("65_duplicates.png", |app| show_duplicates(app, None)),
    Step::new("66_duplicates_running.png", |app| {
        show_duplicates(app, Some(CheckStep::Reading { done: 214, known: 390 }))
    }),
    Step::new("67_duplicates_none.png", |app| {
        app.state.remotes = many_remotes();
        app.state.media_cache_config.add_place(CacheLocation::new("gdrive-personal", "Pictures"));
        app.state.active_tab = AppTab::Duplicates;
        app.state.duplicates.show(Default::default());
        true
    }),
    Step::new("67b_duplicates_no_copies.png", |app| {
        app.state.active_tab = AppTab::Duplicates;
        app.state.media_cache_config.enabled = false;
        app.state.duplicates.show(Default::default());
        true
    }),
    Step::new("68_compare.png", compare_demo),
    Step::new("68b_compare_only_one.png", |app| {
        let shown = compare_demo(app);
        if let Some(data) = app.state.comparison.as_mut().and_then(|open| open.data.as_mut()) {
            let data = Arc::make_mut(data);
            data.pairs.truncate(1);
        }
        app.state.comparison.as_mut().unwrap().changed = true;
        shown
    }),
    Step::new("69_compare_large.png", |app| {
        let shown = compare_demo(app);
        app.state.comparison.as_mut().unwrap().large = Some(1);
        shown
    }),
    Step::new("69b_compare_delete.png", |app| {
        let shown = compare_demo(app);
        app.state.comparison.as_mut().unwrap().confirm = Some((Which::Right, true));
        shown
    }),
    Step::new("69c_compare_delete_pictures.png", |app| {
        let shown = compare_demo(app);
        app.state.comparison.as_mut().unwrap().confirm = Some((Which::Left, false));
        shown
    }),
    // The component kit itself
    Step::new("90_kit_controls.png", |_| true).gallery(Gallery::Controls),
    Step::new("91_kit_dialog.png", |_| true).gallery(Gallery::Dialog),
];

// ---------------------------------------------------------------------------------------------
// Demo data
// ---------------------------------------------------------------------------------------------

fn duplicate_pair(left: &str, right: &str, matched: usize, images: (usize, usize)) -> DuplicatePair {
    DuplicatePair {
        remote: "gdrive-personal".into(),
        left: left.into(),
        right: right.into(),
        matched,
        left_images: images.0,
        right_images: images.1,
    }
}

fn show_duplicates(app: &mut DesktopApp, running: Option<CheckStep>) -> bool {
    let long = "Backups/Old laptop 2019/Users/me/Documents/My pictures/Holidays and trips/Norway/Oslo (copy)";
    let groups = [
        vec![
            duplicate_pair("Pictures/2019/Oslo", long, 184, (186, 190)),
            duplicate_pair("Pictures/2019/Oslo", "Shared/照片/奥斯陆", 171, (186, 175)),
        ],
        vec![duplicate_pair("Pictures/Garden", "Phone/Garden small", 24, (120, 26))],
    ];
    let groups = groups.map(|pairs| {
        let mut folders: Vec<String> =
            pairs.iter().flat_map(|p| [p.left.clone(), p.right.clone()]).collect();
        folders.sort();
        folders.dedup();
        DuplicateGroup { remote: "gdrive-personal".into(), folders, pairs }
    });
    app.state.remotes = many_remotes();
    app.state.media_cache_config.add_place(CacheLocation::new("gdrive-personal", "Pictures"));
    app.state.active_tab = AppTab::Duplicates;
    app.state.duplicates.show(DuplicateView {
        groups: groups.into(),
        running,
        last_checked: Some(1_798_700_000_000),
        checked_by: Some("homeserver".into()),
        checked: 214,
        not_cached: 12,
        ..Default::default()
    });
    true
}

fn found_all(app: &DesktopApp) -> bool {
    settled(app) && app.state.subfolders.as_ref().is_some_and(|view| !view.is_running())
}

fn inject_tags(app: &mut DesktopApp) {
    let files: Vec<FileEntry> = app.state.entries.iter().filter(|e| !e.is_dir).cloned().collect();
    for (tag, every) in [(FAVORITE, 3), ("beach", 2), ("blurry", 5), ("海边 seaside", 4)] {
        let some: Vec<FileEntry> = files.iter().step_by(every).cloned().collect();
        app.state.set_tag(&some, tag, true);
    }
    let folder: Vec<FileEntry> = app.state.entries.iter().filter(|e| e.is_dir).take(1).cloned().collect();
    for tag in [FAVORITE, "beach"] {
        app.state.set_tag(&folder, tag, true);
    }
}

/// The pictures of the open folder, next to made up smaller copies.
fn compare_demo(app: &mut DesktopApp) -> bool {
    show_duplicates(app, None);
    let entries: Vec<FileEntry> =
        app.state.entries.iter().filter(|e| crate::helpers::is_image_entry(e)).cloned().collect();
    if entries.len() < 5 {
        return false;
    }
    let side = |path: &str, scale: u32, skip: usize| {
        let pictures: Vec<SidePicture> = entries
            .iter()
            .skip(skip)
            .map(|entry| SidePicture {
                entry: FileEntry { size: entry.size / i64::from(scale), ..entry.clone() },
                copy: None,
                width: 4032 / scale,
                height: 3024 / scale,
            })
            .collect();
        let mut entries: Vec<FileEntry> = pictures.iter().map(|p| p.entry.clone()).collect();
        let file = |name: &str| FileEntry { name: name.into(), size: 1, ..Default::default() };
        entries.extend(["clip.mp4", "notes.txt", "list.pdf"].map(file));
        if scale == 1 {
            entries.push(FileEntry { is_dir: true, ..file("Edited") });
        }
        Side { has_tags: scale > 1, path: path.into(), pictures, unchecked: scale as usize - 1, entries }
    };
    let left = side("Pictures/2019/Oslo", 1, 0);
    let right = side("Backups/Old laptop 2019/Users/me/Documents/My pictures/Oslo (copy)", 3, 1);
    let count = left.pictures.len();
    app.state.show_two_folders(Comparison {
        remote: app.state.current_remote.clone(),
        pairs: (1..count - 1).map(|i| (i, i - 1)).collect(),
        left_only: vec![0, count - 1],
        right_only: vec![count - 2],
        left,
        right,
    });
    true
}

fn select_some(app: &mut DesktopApp, n: usize) {
    for entry in app.state.visible_entries().iter().skip(4).take(n) {
        app.state.selected_paths.insert(entry.path.clone());
    }
}

fn longest_name(app: &DesktopApp) -> Option<FileEntry> {
    app.state
        .visible_entries()
        .to_vec()
        .into_iter()
        .max_by_key(|e| e.name.len())
}

fn set_clipboard(app: &mut DesktopApp, mode: ClipboardMode) {
    let remote = app.state.current_remote.clone();
    let items = app
        .state
        .visible_entries()
        .to_vec()
        .into_iter()
        .take(2)
        .map(|entry| ClipboardEntry {
            remote: remote.clone(),
            entry,
        })
        .collect();
    app.state.clipboard = Some(ClipboardState { mode, items });
}

/// The open folder with a finished media cache.
fn inject_cached_folder(app: &mut DesktopApp) {
    app.state.media_cache_config.add_place(CacheLocation::new("gdrive-personal", "Pictures"));
    app.state.folder_cache_status = Some(FolderCacheStatus {
        cached_item_count: 6,
        total_original_bytes: 48 * MB,
        total_cached_bytes: 3 * MB,
        ..Default::default()
    });
    for entry in app.state.visible_entries().iter() {
        if crate::helpers::is_image_entry(&entry) {
            let record = CachedMediaEntry {
                source_name: entry.name.clone(),
                cached_file_name: format!("{}.webp", entry.name),
                ..Default::default()
            };
            let manifest = &mut app.state.current_folder_cache_manifest;
            manifest.entries.insert(entry.name.clone(), record);
        }
    }
}

fn many_remotes() -> Vec<RemoteInfo> {
    let remote = |name: &str, kind: &str, endpoint: &str, target: &str| RemoteInfo {
        name: name.into(),
        r#type: kind.into(),
        endpoint: endpoint.into(),
        target_remote: target.into(),
        is_default_local: name == "local",
        is_local_storage: name == "local",
        is_crypt: kind == "crypt",
        supports_oauth: matches!(kind, "drive" | "onedrive" | "dropbox"),
        has_custom_endpoint: !endpoint.is_empty(),
    };
    vec![
        remote("local", "alias", "", "/home/user/Files"),
        remote("gdrive-personal", "drive", "", ""),
        remote("minio-homelab", "s3", "https://s3.homelab.example.com:9000", ""),
        remote("vault_crypt", "crypt", "", "minio-homelab:encrypted/vault"),
        remote(
            "nextcloud-family-shared-storage-with-a-very-long-name",
            "webdav",
            "https://cloud.example.com/remote.php/dav/files/family/shared/2026/",
            "",
        ),
        remote("公司网盘", "sftp", "files.example.com", ""),
        remote("公司网盘加密", "crypt", "", "公司网盘:备份/加密"),
        remote("onedrive-work", "onedrive", "", ""),
        remote("dropbox", "dropbox", "", ""),
        remote("r2-media-archive", "s3", "https://acct.r2.example.com", ""),
        remote("orphan_crypt", "crypt", "", "deleted-remote:vault"),
        remote("backup-nas", "smb", "nas.local", ""),
        remote("b2-cold", "b2", "", ""),
    ]
}

fn open_editor(app: &mut DesktopApp, text: &str) {
    app.state.create_new_text_file("Harbour survey notes 港口调查.md");
    if let Some(doc) = &mut app.state.editor_doc {
        doc.content = text.into();
    }
}

fn open_viewer(app: &mut DesktopApp, name: &str) -> bool {
    let picture = app
        .state
        .visible_entries()
        .to_vec()
        .into_iter()
        .find(|e| e.name.contains(name) && crate::helpers::is_image_entry(e));
    let found = picture.is_some();
    if let Some(entry) = picture {
        app.state.open_image_viewer(entry, false);
    }
    found
}

fn viewer_ready(app: &DesktopApp) -> bool {
    settled(app) && app.state.in_flight_viewer_images.is_empty()
}

const MB: i64 = 1024 * 1024;

fn batch(
    id: &str,
    title: &str,
    direction: Dir,
    status: Status,
    (done, failed, total): (usize, usize, usize),
    total_mb: i64,
    names: &[&str],
) -> DesktopTransferBatch {
    let per_file = total_mb * MB / total.max(1) as i64;
    let active = status == Status::Running;
    let items: Vec<DesktopBatchItem> = (0..total)
        .map(|i| {
            let name = names[i % names.len()];
            let item_status = if i < done {
                ItemStatus::Completed
            } else if i < done + failed {
                ItemStatus::Failed
            } else if active && i == done + failed {
                ItemStatus::Running
            } else {
                ItemStatus::Pending
            };
            DesktopBatchItem {
                index: i,
                display_name: name.to_string(),
                source_local_path: format!("/home/user/Pictures/{name}"),
                remote_path: format!("Camera Roll/{name}"),
                local_dest_path: String::new(),
                size_bytes: per_file,
                status: item_status,
                unchanged: false,
                error: if item_status == ItemStatus::Failed {
                    "googleapi: Error 403: The user's Drive storage quota has been exceeded, storageQuotaExceeded".into()
                } else {
                    String::new()
                },
            }
        })
        .collect();
    let (src, dst) = match direction {
        Dir::Upload => ("device", "gdrive-personal"),
        Dir::Download => ("nextcloud-family-shared-storage", "device"),
    };
    DesktopTransferBatch {
        id: id.into(),
        title: title.into(),
        direction,
        src_remote: src.into(),
        src_dir: "Pictures/2026".into(),
        dst_remote: dst.into(),
        dst_dir: "Camera Roll/2026/Harbour survey/Raw exports".into(),
        status,
        status_detail: match status {
            Status::Preparing => format!("Scanning \"{title}\"…"),
            Status::Running => format!("Uploading {done}/{total} file(s)…"),
            _ => String::new(),
        },
        last_error: if failed > 0 {
            "googleapi: Error 403: The user's Drive storage quota has been exceeded, storageQuotaExceeded".into()
        } else {
            String::new()
        },
        created_at_ms: 1_798_500_000_000,
        total_files: total,
        completed_files: done,
        failed_files: failed,
        total_bytes: per_file * total as i64,
        completed_bytes: per_file * done as i64,
        active_file_name: if active { names[(done + failed) % names.len()].into() } else { String::new() },
        active_file_transferred: if active { per_file * 2 / 3 } else { 0 },
        active_file_total: if active { per_file } else { 0 },
        speed_bytes_per_sec: if active { 11.8 * MB as f64 } else { 0.0 },
        only_changed: false,
        unchanged_files: 0,
        items: items.into(),
        pictures_to_cache: if direction == Dir::Upload { total - total / 8 } else { 0 },
        pictures_cached: if direction == Dir::Upload { done * 3 / 4 } else { 0 },
        is_caching: false,
    }
}

fn job(id: &str, op: &str, src: (&str, &str), dst: (&str, &str), status: &str, mb: (i64, i64)) -> TransferJob {
    TransferJob {
        id: id.into(),
        operation: op.into(),
        src_remote: src.0.into(),
        src_path: src.1.into(),
        dst_remote: dst.0.into(),
        dst_path: dst.1.into(),
        is_dir: false,
        status: status.into(),
        transferred_bytes: mb.0 * MB,
        total_bytes: mb.1 * MB,
        speed_bytes_per_sec: if status == "running" { 3.4 * MB as f64 } else { 0.0 },
        started_at_millis: 1_798_500_000_000,
        finished_at_millis: if status == "running" { 0 } else { 1_798_500_064_000 },
        error: if status == "failed" {
            "failed to copy: sftp: connection lost: read tcp 192.0.2.14:51022->203.0.113.9:22: i/o timeout after 3 retries".into()
        } else {
            String::new()
        },
    }
}

fn inject_transfers(app: &mut DesktopApp) {
    let photos: &[&str] = &[
        "alps_sunrise.jpg",
        "夏日旅行 上海外滩.jpg",
        "dunes_wide_panorama_export_final_v3_color_graded_4k_reviewed_by_the_whole_team.jpg",
        "coast_portrait.jpg",
        "日本語の長いファイル名の写真 2026年12月28日.heic",
    ];
    app.state.batches = vec![
        batch("b1", "Camera Roll", Dir::Upload, Status::Running, (128, 1, 342), 1840, photos),
        batch("b2", "中文资料库", Dir::Download, Status::Preparing, (0, 0, 24), 96, photos),
        batch(
            "b3",
            "Projects 2026 – Client Deliverables and Final Approved Exports (archive)",
            Dir::Upload,
            Status::Failed,
            (17, 5, 40),
            512,
            photos,
        ),
        batch("b4", "Documents", Dir::Download, Status::Paused, (3, 0, 9), 64, photos),
        batch("b5", "Invoices", Dir::Upload, Status::Completed, (12, 0, 12), 18, photos),
        batch("b6", "Old exports", Dir::Upload, Status::Cancelled, (2, 0, 30), 220, photos),
    ];
    app.state.transfers = vec![
        job("j1", "copy", ("minio-homelab", "media/holiday_clip.mp4"), ("local", "Videos/holiday_clip.mp4"), "running", (412, 1290)),
        job("j2", "move", ("local", "年度报告 2026 最终版.pdf"), ("公司网盘", "报告/年度报告 2026 最终版.pdf"), "running", (1, 2)),
        job("j3", "copy", ("nextcloud-family-shared-storage", "Shared/Quarterly_infrastructure_cost_review_with_vendor_annotations_and_signatures_v12.docx"), ("vault_crypt", "Reviews/2026/Quarterly_infrastructure_cost_review_with_vendor_annotations_and_signatures_v12.docx"), "failed", (3, 18)),
        job("j4", "copy", ("local", "backup-2026-12-28.tar.gz"), ("b2-cold", "backups/backup-2026-12-28.tar.gz"), "completed", (12, 12)),
        job("j5", "download", ("gdrive-personal", "Music/interview.mp3"), ("device", "Downloads/interview.mp3"), "cancelled", (0, 3)),
        job("j6", "upload", ("device", "README.md"), ("gdrive-personal", "README.md"), "pending", (0, 0)),
    ];
}

fn inject_cache_sync(app: &mut DesktopApp) {
    app.state.folder_cache_status = Some(FolderCacheStatus {
        is_syncing: true,
        processed_count: 14,
        total_to_process: 120,
        cached_item_count: 86,
        total_original_bytes: 912 * MB,
        total_cached_bytes: 23 * MB,
        ..Default::default()
    });
    app.state.background_cache_status = cache_progress(None);
}

fn cache_progress(paused: Option<CachePause>) -> BackgroundCacheStatus {
    BackgroundCacheStatus {
        is_running: true,
        paused,
        processed_files: 1_204,
        total_files: 5_310,
        ..Default::default()
    }
}

/// What the state steps overwrite, restored before each of them.
struct Baseline {
    remote: String,
    path: String,
    entries: Vec<FileEntry>,
    remotes: Vec<RemoteInfo>,
}

fn open_video(app: &mut DesktopApp, name: &str) -> bool {
    let Some(entry) = app.state.entries.iter().find(|e| e.name == name).cloned() else {
        return false;
    };
    app.state.open_video_player(entry, false);
    true
}

fn reset(app: &mut DesktopApp, baseline: &Baseline) {
    app.explorer_dialogs = Default::default();
    app.remotes_dialogs = Default::default();
    app.settings_page = Default::default();
    let s = &mut app.state;
    if s.jobs_suspended() {
        s.suspend_jobs(false);
    }
    s.close_editor();
    s.close_image_viewer();
    s.close_video_player();
    s.close_subfolders();
    s.exit_grid_view();
    s.tag_dialog = None;
    s.leave_tags();
    s.grid_tag = FAVORITE.to_string();
    s.sort_by(SortOrder::NameAsc);
    s.active_tab = AppTab::Explorer;
    s.view_mode = ExplorerViewMode::List;
    s.current_remote = baseline.remote.clone();
    s.current_path = baseline.path.clone();
    s.dragging_entries = None;
    s.entries = baseline.entries.clone();
    s.remotes = baseline.remotes.clone();
    s.comparison = None;
    s.duplicates.show(Default::default());
    s.is_loading_files = false;
    s.search_query.clear();
    s.selected_paths.clear();
    s.selection_anchor = None;
    s.clipboard = None;
    s.transfers.clear();
    s.batches.clear();
    s.progress_detail_target = None;
    s.pending_open_with = None;
    s.exported_text_modal = None;
    s.active_stream = None;
    s.folder_cache_status = None;
    s.background_cache_status = Default::default();
    s.current_folder_cache_manifest = Default::default();
    s.media_cache_config = Default::default();
    s.status_message = None;
    s.error_message = None;
    s.local_picker_selected.clear();
}

// ---------------------------------------------------------------------------------------------
// Runner
// ---------------------------------------------------------------------------------------------

/// Give up waiting for `ready` after this many frames and capture whatever is there.
const MAX_FRAMES: u32 = 600;

pub(super) struct TourRunner {
    cfg: ScreenshotTourConfig,
    started: bool,
    step: usize,
    frame: u32,
    /// Frames drawn since the step became ready.
    ready_frames: u32,
    capturing: bool,
    baseline: Option<Baseline>,
    /// Pointer events for the coming frames, one batch per frame.
    input: Vec<Vec<Event>>,
}

impl TourRunner {
    pub(super) fn new(cfg: ScreenshotTourConfig) -> Self {
        let _ = std::fs::create_dir_all(&cfg.output_dir);
        Self {
            cfg,
            started: false,
            step: 0,
            frame: 0,
            ready_frames: 0,
            capturing: false,
            baseline: None,
            input: Vec::new(),
        }
    }

    fn current(&self) -> Option<(&'static Step, bool)> {
        if let Some(step) = BASE_STEPS.get(self.step) {
            return Some((step, false));
        }
        if !self.cfg.states {
            return None;
        }
        STATE_STEPS
            .get(self.step - BASE_STEPS.len())
            .map(|s| (s, true))
    }

    /// Pointer events to feed into the coming frame.
    pub(super) fn next_input(&mut self) -> Vec<Event> {
        if self.input.is_empty() {
            Vec::new()
        } else {
            self.input.remove(0)
        }
    }

    fn queue_click(&mut self, pos: Pos2, button: PointerButton) {
        let press = |pressed| Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.input.push(vec![Event::PointerMoved(pos)]);
        self.input.push(vec![press(true)]);
        self.input.push(vec![press(false)]);
    }
}

/// Centre of the text painted this frame that contains one of `needles`, after passing over
/// `skip` matches.
fn find_text(ctx: &Context, needles: &[&str], mut skip: usize) -> Option<Pos2> {
    fn walk(shape: &egui::Shape, needle: &str) -> Option<Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                Some(t.pos + t.galley.size() * 0.5)
            }
            egui::Shape::Vec(v) => v.iter().find_map(|s| walk(s, needle)),
            _ => None,
        }
    }
    let mut wanted = move |_: &Pos2| {
        let hit = skip == 0;
        skip = skip.saturating_sub(1);
        hit
    };
    let content = egui::Rect::everything_right_of(crate::theme::SIDEBAR_W);
    let layers: Vec<egui::LayerId> = ctx.memory(|m| m.layer_ids().collect());
    ctx.graphics(|g| {
        needles.iter().find_map(|needle| {
            let mut background = vec![egui::LayerId::background()];
            background.extend(layers.iter().copied());
            background.iter().find_map(|layer| {
                g.get(*layer)?.all_entries().find_map(|clipped| {
                    walk(&clipped.shape, needle)
                        .filter(|p| content.contains(*p) && clipped.clip_rect.contains(*p))
                        .filter(&mut wanted)
                })
            })
        })
    })
}

fn save(cfg: &ScreenshotTourConfig, file: &str, image: &ColorImage) {
    let raw: Vec<u8> = image.pixels.iter().flat_map(|p| p.to_array()).collect();
    if let Some(rgba) =
        image::RgbaImage::from_raw(image.size[0] as u32, image.size[1] as u32, raw)
    {
        let _ = rgba.save(cfg.output_dir.join(file));
    }
}

/// Runs at the end of every frame; does nothing without a tour.
pub(super) fn advance(app: &mut DesktopApp, ctx: &Context) {
    let Some(mut tour) = app.tour.take() else {
        return;
    };
    drive(app, &mut tour, ctx);
    app.tour = Some(tour);
}

fn drive(app: &mut DesktopApp, tour: &mut TourRunner, ctx: &Context) {
    ctx.request_repaint_after(Duration::from_millis(12));
    if ctx.style().animation_time > 0.0 {
        ctx.all_styles_mut(|s| s.animation_time = 0.0);
    }

    if !tour.started {
        tour.frame += 1;
        if tour.frame == 1 {
            if let Some(theme) = tour.cfg.theme {
                app.state.set_theme_mode(theme);
            }
        }
        if app.state.is_initializing || app.state.is_loading_files || tour.frame < 6 {
            return;
        }
        let folder = tour.cfg.target_folder.clone();
        if !folder.is_empty() && app.state.current_path != folder {
            app.state.navigate_to(&folder);
            return;
        }
        tour.started = true;
        tour.frame = 0;
        // The real pointer may rest over the window: no hover or tooltip from it.
        tour.input.push(vec![Event::PointerGone]);
    }

    let Some((step, is_state)) = tour.current() else {
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        return;
    };
    if let Some(page) = step.gallery {
        tour_gallery::show(ctx, page);
    }
    if is_state {
        // Polling the backend would replace the injected transfers.
        app.last_transfer_poll = Instant::now();
    }

    if tour.capturing {
        let shot = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(Arc::clone(image)),
                _ => None,
            })
        });
        if let Some(image) = shot {
            save(&tour.cfg, step.file, &image);
            tour.capturing = false;
            tour.frame = 0;
            tour.step += 1;
            if !step.click.is_empty() {
                // Close the menu by clicking the empty brand area of the sidebar.
                tour.queue_click(Pos2::new(6.0, 6.0), PointerButton::Primary);
                tour.input.push(vec![Event::PointerGone]);
            }
        }
        return;
    }
    if !tour.input.is_empty() {
        return;
    }

    tour.frame += 1;
    if tour.frame == 1 {
        tour.ready_frames = 0;
        if is_state {
            if tour.baseline.is_none() {
                if let Some(theme) = tour.cfg.theme {
                    app.state.set_theme_mode(theme);
                }
                tour.baseline = Some(Baseline {
                    remote: app.state.current_remote.clone(),
                    path: app.state.current_path.clone(),
                    entries: app.state.entries.clone(),
                    remotes: app.state.remotes.clone(),
                });
            }
            if let Some(baseline) = &tour.baseline {
                reset(app, baseline);
                ctx.data_mut(|d| {
                    d.remove::<super::transfers::TransferFilter>(super::transfers::filter_id())
                });
            }
        }
        if !(step.setup)(app) {
            tour.step += 1;
            tour.frame = 0;
        }
        return;
    }

    if tour.frame == 4 && !step.click.is_empty() {
        match find_text(ctx, step.click, step.skip) {
            Some(pos) => {
                tour.queue_click(pos, step.button);
                if let Some(target) = find_text(ctx, step.drag_to, 0) {
                    // Released by the click that ends the step, over the sidebar.
                    tour.input.pop();
                    tour.input.push(vec![Event::PointerMoved(pos + (target - pos) * 0.5)]);
                    tour.input.push(vec![Event::PointerMoved(target)]);
                }
            }
            None => eprintln!("tour: nothing to click for {}", step.file),
        }
        return;
    }

    if tour.frame >= step.frames && ((step.ready)(app) || tour.frame >= MAX_FRAMES) {
        // `ready` can turn true in the frame that receives the data: draw it first.
        tour.ready_frames += 1;
        if tour.ready_frames >= 4 {
            tour.capturing = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
    }
}
