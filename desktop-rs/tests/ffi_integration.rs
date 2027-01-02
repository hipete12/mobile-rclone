use image::{ImageBuffer, Rgb};
mod common;

use mobile_rclone_desktop::backend::{FfiRcloneBackend, RcloneBackend};
use mobile_rclone_desktop::helpers::{is_hidden_media_cache_folder, MEDIA_CACHE_DIR_NAME};
use mobile_rclone_desktop::media_cache::{FolderMediaCacheManager, RustMediaCompressor};
use mobile_rclone_desktop::models::{
    CryptSetupRequest, ImageCompressionAlgorithm, MediaCacheConfig, VideoCompressionAlgorithm,
};
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize};
use std::sync::Arc;
use tempfile::TempDir;

fn bridge_lib_path() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    #[cfg(target_os = "windows")]
    let name = "rclonebridge.dll";
    #[cfg(target_os = "macos")]
    let name = "librclonebridge.dylib";
    #[cfg(all(unix, not(target_os = "macos")))]
    let name = "librclonebridge.so";
    manifest_dir.join("native").join(name)
}

fn write_sample_png(path: &std::path::Path, width: u32, height: u32) {
    let img: ImageBuffer<Rgb<u8>, Vec<u8>> = ImageBuffer::from_fn(width, height, |x, y| {
        let r = ((x * 255) / width.max(1)) as u8;
        let g = ((y * 255) / height.max(1)) as u8;
        let b = (((x + y) * 127) / (width + height).max(1)) as u8;
        Rgb([r, g, b])
    });
    img.save(path).expect("failed to save sample PNG");
}

/// End-to-end live integration test exercising the REAL Go `librclonebridge` shared library:
/// PQ vault, live provider schema & validation, custom endpoints, crypt wrapping local,
/// rclone.conf & .pqrclone export/import, cross-remote CRUD, HTTP Byte-Range streaming,
/// seekable FFI handles, background transfers, and `.img` media caching on a crypt remote.
#[tokio::test]
async fn live_ffi_bridge_full_end_to_end_suite() {
    let lib_path = bridge_lib_path();
    assert!(
        lib_path.exists(),
        "Prebuilt Go bridge not found at {:?}. Run scripts/build-desktop-go.sh first.",
        lib_path
    );

    let backend: Arc<dyn RcloneBackend> =
        Arc::new(FfiRcloneBackend::load(Some(&lib_path)).expect("load FfiRcloneBackend"));

    let tmp_data = TempDir::new().unwrap();
    let tmp_local = TempDir::new().unwrap();
    let paths = DesktopPaths::resolve(Some(tmp_data.path()), Some(tmp_local.path()));

    // 1. Initialize PQ Vault & verify Post-Quantum cryptography summary
    let init = backend
        .init(
            &paths.vault_path().to_string_lossy(),
            "",
            &paths.default_local_root.to_string_lossy(),
        )
        .await
        .expect("init PQ vault");
    assert!(
        !init.keypair_seed_json.is_empty(),
        "init must return fresh PQ keypair seed JSON"
    );
    paths
        .save_seed(&init.keypair_seed_json)
        .expect("save PQ seed");
    assert!(paths.vault_path().exists(), "encrypted vault file must exist");

    let sec = backend.security_info().await.expect("security_info");
    assert!(sec.vault_kem.contains("ML-KEM-1024"));
    assert!(sec.vault_aead.contains("XChaCha20-Poly1305"));
    assert!(!sec.plaintext_on_disk);

    // 2. Live fs.Registry backend templates, provider-aware schema dropdowns, and validation
    let templates = backend
        .supported_backends()
        .await
        .expect("supported_backends");
    assert!(templates.iter().any(|t| t.r#type == "s3"));
    assert!(templates.iter().any(|t| t.r#type == "crypt"));
    assert!(templates.iter().any(|t| t.r#type == "drive"));

    let s3_schema = backend
        .backend_options("s3", "Minio")
        .await
        .expect("backend_options(s3, Minio)");
    assert_eq!(s3_schema.r#type, "s3");
    assert_eq!(s3_schema.provider_key, "provider");
    assert!(
        s3_schema
            .all_options()
            .iter()
            .any(|o| o.name == "endpoint"),
        "S3 Minio schema must include endpoint option"
    );

    let mut bad_params = BTreeMap::new();
    bad_params.insert("provider".to_string(), "Minio".to_string());
    bad_params.insert("not_a_real_s3_option".to_string(), "oops".to_string());
    let validation = backend
        .validate_remote("s3", &bad_params)
        .await
        .expect("validate_remote");
    assert!(
        !validation.unknown_keys.is_empty(),
        "unknown key should be reported by validate_remote"
    );

    // 3. Save custom-endpoint S3 remote + inspect redaction
    let mut minio_params = BTreeMap::new();
    minio_params.insert("provider".to_string(), "Minio".to_string());
    minio_params.insert("endpoint".to_string(), "https://minio.local.test:9000".to_string());
    minio_params.insert("access_key_id".to_string(), "AKIA_TEST_KEY".to_string());
    minio_params.insert("secret_access_key".to_string(), "SUPER_SECRET_KEY".to_string());
    backend
        .save_remote("minio_custom", "s3", &minio_params, &[])
        .await
        .expect("save custom endpoint remote");

    let redacted = backend
        .get_remote_config("minio_custom", true)
        .await
        .expect("get_remote_config(redacted)");
    assert_eq!(
        redacted.get("endpoint").map(String::as_str),
        Some("https://minio.local.test:9000")
    );
    assert_ne!(
        redacted.get("secret_access_key").map(String::as_str),
        Some("SUPER_SECRET_KEY"),
        "secret_access_key must be redacted when redact_secrets=true"
    );

    // 4. CSPRNG password generation, entropy estimation, and Guided Crypt Setup wrapping `local`
    let gen = backend.generate_secret(256).await.expect("generate_secret");
    assert!(gen.secret.len() >= 32);
    assert!(gen.entropy_bits >= 200.0);

    let est = backend
        .estimate_entropy(&gen.secret)
        .await
        .expect("estimate_entropy");
    assert!(est.classical_bits >= 120.0);
    assert!(est.pq_bits >= 60.0);

    backend
        .mkdir("local", "vault_backing")
        .await
        .expect("mkdir vault_backing");
    backend
        .setup_crypt(&CryptSetupRequest {
            name: "local_crypt".to_string(),
            target_remote: "local:vault_backing".to_string(),
            password: gen.secret.clone(),
            salt: "desktop-integration-salt-2026".to_string(),
            filename_encryption: "standard".to_string(),
            directory_name_encryption: true,
            filename_encoding: "base32".to_string(),
        })
        .await
        .expect("setup_crypt");

    // Verify crypt remote passes live connectivity test
    backend
        .test_remote("local_crypt")
        .await
        .expect("test_remote(local_crypt)");

    // 5. Export rclone.conf & re-import (verifying A + crypt->A dependency works)
    let conf_text = backend.export_conf().await.expect("export_conf");
    assert!(conf_text.contains("[local_crypt]"));
    assert!(conf_text.contains("[minio_custom]"));
    let imported_count = backend
        .import_conf(&conf_text, true)
        .await
        .expect("import_conf merge");
    assert!(imported_count >= 2);
    backend
        .test_remote("local_crypt")
        .await
        .expect("local_crypt still works after import_conf");

    // 6. Portable `.pqrclone` encrypted backup export & import
    let pq_backup = backend
        .export_pq_vault("Correct-Horse-Battery-Staple-2026!")
        .await
        .expect("export_pq_vault");
    assert!(!pq_backup.is_empty());
    let wrong_pw = backend
        .import_pq_vault("wrong-passphrase", &pq_backup, true)
        .await;
    assert!(wrong_pw.is_err(), "wrong passphrase must fail PQ vault import");
    let ok_pw = backend
        .import_pq_vault("Correct-Horse-Battery-Staple-2026!", &pq_backup, true)
        .await
        .expect("import_pq_vault with right passphrase");
    assert!(ok_pw >= 2);

    // 7. File CRUD on local & crypt + cross-remote copy
    let payload = "Hello Post-Quantum Desktop Rclone! 0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    backend
        .write_text("local_crypt", "notes/hello.txt", payload)
        .await
        .expect("write_text to crypt");
    let read_back = backend
        .read_text("local_crypt", "notes/hello.txt", 1024 * 1024)
        .await
        .expect("read_text from crypt");
    assert_eq!(read_back, payload);

    // Ensure underlying backing folder on disk does NOT contain plaintext filename or contents
    let backing_dir = tmp_local.path().join("vault_backing");
    let raw_backing_names: Vec<String> = std::fs::read_dir(&backing_dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    assert!(
        !raw_backing_names.contains(&"notes".to_string()),
        "crypt directory name must be encrypted on backing disk"
    );

    // Cross-remote copy crypt -> local
    backend
        .copy("local_crypt", "notes/hello.txt", "local", "copied_hello.txt", false)
        .await
        .expect("cross-remote copy crypt -> local");
    let local_copy = backend
        .read_text("local", "copied_hello.txt", 1024)
        .await
        .expect("read copied file from local");
    assert_eq!(local_copy, payload);

    // Rename & delete
    backend
        .rename("local", "copied_hello.txt", "renamed_hello.txt", false)
        .await
        .expect("rename");
    let st = backend
        .stat("local", "renamed_hello.txt")
        .await
        .expect("stat renamed");
    assert_eq!(st.size as usize, payload.len());
    backend
        .delete("local", "renamed_hello.txt", false)
        .await
        .expect("delete");

    // A storage that lists a whole tree at once tells which folders have a file.
    backend.save_remote("mem", "memory", &BTreeMap::new(), &[]).await.expect("save memory remote");
    for file in ["a/b/.tags.csv", "a/.tags.csv", "a/c/1.jpg", "a/.img/.tags.csv", "d/.tags.csv"] {
        backend.write_text("mem", file, "file,beach\n").await.expect("write_text to memory");
    }
    let seen = AtomicUsize::new(0);
    let mut found = backend.find_folders("mem", "a", ".tags.csv", &seen).await.unwrap().expect("memory lists trees");
    found.sort();
    assert_eq!(found, ["a", "a/b"]);
    assert!(seen.into_inner() >= 2);
    assert!(backend.find_folders("local", "", ".tags.csv", &AtomicUsize::new(0)).await.unwrap().is_none());

    // 8. Live HTTP Byte-Range streaming from crypt remote!
    let reg = backend
        .register_stream("local_crypt", "notes/hello.txt")
        .await
        .expect("register_stream");
    assert!(reg.url.starts_with("http://127.0.0.1:"));

    let url_without_scheme = reg.url.strip_prefix("http://").unwrap();
    let (host_port, req_path) = url_without_scheme.split_once('/').unwrap();
    let mut stream = TcpStream::connect(host_port).expect("connect to local HTTP stream server");
    let http_req = format!(
        "GET /{} HTTP/1.1\r\nHost: {}\r\nRange: bytes=0-15\r\nConnection: close\r\n\r\n",
        req_path, host_port
    );
    stream.write_all(http_req.as_bytes()).unwrap();
    let mut resp = Vec::new();
    stream.read_to_end(&mut resp).unwrap();
    let resp_str = String::from_utf8_lossy(&resp);
    assert!(
        resp_str.starts_with("HTTP/1.1 206"),
        "expected HTTP 206 Partial Content, got: {}",
        resp_str.lines().next().unwrap_or_default()
    );
    assert!(resp_str.contains(&payload[..16]));
    backend
        .revoke_stream(&reg.token)
        .await
        .expect("revoke_stream");

    // 9. Seekable FFI handle read from crypt remote
    let handle = backend
        .open_handle("local_crypt", "notes/hello.txt")
        .await
        .expect("open_handle");
    assert_eq!(handle.size as usize, payload.len());
    let chunk = backend
        .read_handle_bytes_sync(handle.handle_id, 6, 12)
        .expect("read_handle_bytes_sync");
    assert_eq!(String::from_utf8_lossy(&chunk), &payload[6..18]);
    backend
        .close_handle(handle.handle_id)
        .await
        .expect("close_handle");

    // 10. Background Transfer Queue + Tracked Upload/Download with Live Progress & Speed
    let job = backend
        .start_transfer("copy", "local_crypt", "notes/hello.txt", "local", "queued_copy.txt", false)
        .await
        .expect("start_transfer");
    let mut final_status = job.status.clone();
    for _ in 0..50 {
        let cur = backend.get_transfer(&job.id).await.expect("get_transfer");
        final_status = cur.status.clone();
        if matches!(final_status.as_str(), "completed" | "failed" | "canceled" | "cancelled") {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(final_status, "completed");

    // Verify tracked upload & download register as "upload" / "download" jobs with speed > 0!
    let track_src = tmp_data.path().join("tracked_upload_payload.bin");
    std::fs::write(&track_src, vec![0xABu8; 256 * 1024]).unwrap();
    backend
        .upload_local_tracked(&track_src.to_string_lossy(), "local_crypt", "tracked_up.bin")
        .await
        .expect("upload_local_tracked");
    let track_dst = tmp_data.path().join("tracked_download_payload.bin");
    let dl_bytes = backend
        .download_local_tracked("local_crypt", "tracked_up.bin", &track_dst.to_string_lossy())
        .await
        .expect("download_local_tracked");
    assert_eq!(dl_bytes, 256 * 1024);

    let all_jobs = backend.list_transfers().await.expect("list_transfers");
    let up_job = all_jobs
        .iter()
        .find(|j| j.operation == "upload" && j.dst_path == "tracked_up.bin")
        .expect("tracked upload must appear in list_transfers");
    assert_eq!(up_job.status, "completed");
    assert_eq!(up_job.transferred_bytes, 256 * 1024);
    assert!(up_job.speed_bytes_per_sec > 0.0, "upload speed must be > 0");

    let dl_job = all_jobs
        .iter()
        .find(|j| j.operation == "download" && j.src_path == "tracked_up.bin")
        .expect("tracked download must appear in list_transfers");
    assert_eq!(dl_job.status, "completed");
    assert_eq!(dl_job.transferred_bytes, 256 * 1024);
    assert!(dl_job.speed_bytes_per_sec > 0.0, "download speed must be > 0");

    backend
        .clear_finished_transfers()
        .await
        .expect("clear_finished_transfers");

    // 11. Live `.img` per-folder media caching on a CRYPT remote!
    //     The target has to be off this device: the engine's in-memory storage stands in for a cloud.
    backend
        .save_remote("cloud", "memory", &BTreeMap::new(), &[])
        .await
        .expect("save in-memory remote");
    backend
        .setup_crypt(&CryptSetupRequest {
            name: "cloud_crypt".to_string(),
            target_remote: "cloud:bucket/vault".to_string(),
            password: gen.secret.clone(),
            salt: String::new(),
            filename_encryption: "standard".to_string(),
            directory_name_encryption: true,
            filename_encoding: "base32".to_string(),
        })
        .await
        .expect("setup_crypt on the in-memory remote");
    let sample_png = tmp_data.path().join("portrait_photo.png");
    write_sample_png(&sample_png, 420, 840);
    backend
        .mkdir("cloud_crypt", "gallery")
        .await
        .expect("mkdir gallery on crypt");
    backend
        .upload_local(
            &sample_png.to_string_lossy(),
            "cloud_crypt",
            "gallery/portrait_photo.png",
        )
        .await
        .expect("upload PNG to crypt");

    let gallery_entries = backend
        .list("cloud_crypt", "gallery")
        .await
        .expect("list gallery");
    let media_mgr = FolderMediaCacheManager::new(
        Arc::clone(&backend),
        Arc::new(RustMediaCompressor),
        &paths.cache_dir,
        Some(paths.default_local_root.clone()),
    );
    let chosen = ["local", "local_crypt", "sneaky_alias", "cloud_crypt"];
    let cache_cfg = MediaCacheConfig {
        image_quality_percent: 65,
        image_algorithm: ImageCompressionAlgorithm::WebpLossy,
        image_max_dimension_px: 1200,
        video_algorithm: VideoCompressionAlgorithm::ThumbnailOnly,
        ..common::cached(&chosen)
    };

    // Files on this device are never cached, whatever the remote is called.
    let mut local_alias = BTreeMap::new();
    local_alias.insert("remote".to_string(), "local:".to_string());
    backend
        .save_remote("sneaky_alias", "alias", &local_alias, &[])
        .await
        .expect("save alias of local");
    for remote in ["local", "local_crypt", "sneaky_alias"] {
        let folder = format!("never_cached_{remote}");
        let photo = format!("{folder}/photo.png");
        backend
            .upload_local(&sample_png.to_string_lossy(), remote, &photo)
            .await
            .expect("upload a photo to local storage");
        let entries = backend.list(remote, &folder).await.expect("list");
        assert_eq!(entries.len(), 1);
        let cancel = Arc::new(AtomicBool::new(false));
        media_mgr
            .sync_folder(remote, &folder, &entries, &cache_cfg, true, cancel, |_| {}, |_| {})
            .await;
        let single = media_mgr
            .cache_single_image_if_needed(remote, &folder, &entries[0], &cache_cfg, None, |_| {})
            .await;
        assert!(single.is_none(), "{remote} must not be cached");
        let after = backend.list(remote, &folder).await.expect("list again");
        assert_eq!(after.len(), 1, "{remote} got a cache folder: {after:?}");
    }

    let status = media_mgr
        .sync_folder(
            "cloud_crypt",
            "gallery",
            &gallery_entries,
            &cache_cfg,
            false,
            Arc::new(AtomicBool::new(false)),
            |_| {},
            |_| {},
        )
        .await;
    assert_eq!(status.cached_item_count, 1);
    assert!(status.last_error.is_none(), "unexpected error: {:?}", status.last_error);

    let after_entries = backend
        .list("cloud_crypt", "gallery")
        .await
        .expect("list gallery after cache");
    assert!(
        after_entries.iter().any(is_hidden_media_cache_folder),
        ".img folder must exist inside crypt gallery"
    );

    let cached_thumb_path = media_mgr
        .get_cached_thumbnail_path("cloud_crypt", "gallery", "portrait_photo.png")
        .expect("cached thumb path");
    assert!(cached_thumb_path.starts_with(&format!("gallery/{}/", MEDIA_CACHE_DIR_NAME)));

    // Decode via ThumbnailCache and verify uncropped portrait aspect ratio (~0.5)
    let thumb_cache = ThumbnailCache::new(
        Arc::clone(&backend),
        &paths.cache_dir,
        Some(paths.default_local_root.clone()),
        2,
        32,
        16 * 1024 * 1024,
    );
    let photo_entry = gallery_entries
        .iter()
        .find(|e| e.name == "portrait_photo.png")
        .unwrap();
    let decoded = thumb_cache
        .load_thumbnail("cloud_crypt", photo_entry, 400, Some(&cached_thumb_path))
        .await
        .expect("decode thumbnail from crypt .img");
    assert!(
        decoded.height > decoded.width,
        "decoded portrait thumbnail must preserve portrait aspect ratio ({}x{})",
        decoded.width,
        decoded.height
    );

    // Delete source image and re-sync -> `.img` folder must be automatically removed!
    backend
        .delete("cloud_crypt", "gallery/portrait_photo.png", false)
        .await
        .expect("delete source image");
    let post_del_entries = backend
        .list("cloud_crypt", "gallery")
        .await
        .expect("list gallery post delete");
    media_mgr
        .sync_folder(
            "cloud_crypt",
            "gallery",
            &post_del_entries,
            &cache_cfg,
            false,
            Arc::new(AtomicBool::new(false)),
            |_| {},
            |_| {},
        )
        .await;
    let cleaned_entries = backend
        .list("cloud_crypt", "gallery")
        .await
        .expect("list gallery cleaned");
    assert!(
        !cleaned_entries.iter().any(is_hidden_media_cache_folder),
        ".img must be auto-removed when all media files are deleted"
    );
}

#[tokio::test]
async fn jobs_of_the_engine_can_be_held() {
    let backend = FfiRcloneBackend::load(Some(&bridge_lib_path())).expect("load FfiRcloneBackend");
    let (data, local) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let vault = data.path().join("vault.pq");
    backend.init(&vault.to_string_lossy(), "", &local.path().to_string_lossy()).await.expect("init");
    std::fs::write(local.path().join("a.txt"), "a").unwrap();
    backend.hold_transfers(true).await.unwrap();
    let job = backend.start_transfer("copy", "local", "a.txt", "local", "b.txt", false).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(backend.get_transfer(&job.id).await.unwrap().status, "pending");
    assert!(!local.path().join("b.txt").exists());
    backend.hold_transfers(false).await.unwrap();
    for _ in 0..200 {
        if backend.get_transfer(&job.id).await.unwrap().status == "completed" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(std::fs::read_to_string(local.path().join("b.txt")).unwrap(), "a");
}

/// Hundreds of transfers that are stuck must leave the app able to browse and to cancel them.
#[tokio::test]
async fn hundreds_of_stuck_transfers_do_not_block_other_calls() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    const FILES: usize = 600;
    // Windows refuses connections when more than about 200 wait for the same server.
    const SERVERS: usize = 8;

    // Servers that tell the size of every file, but never send one. They have their own threads.
    let server = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let connected = Arc::new(AtomicUsize::new(0));
    let mut urls = Vec::new();
    for _ in 0..SERVERS {
        let bind = server.spawn(tokio::net::TcpListener::bind("127.0.0.1:0"));
        let listener = bind.await.unwrap().unwrap();
        urls.push(format!("http://{}/", listener.local_addr().unwrap()));
        let count = Arc::clone(&connected);
        server.spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let count = Arc::clone(&count);
                tokio::spawn(async move {
                    let mut request = [0u8; 4096];
                    while let Ok(n @ 1..) = socket.read(&mut request).await {
                        if request[..n].starts_with(b"HEAD") {
                            let head = b"HTTP/1.1 200 OK\r\nContent-Length: 1000\r\n\r\n";
                            let _ = socket.write_all(head).await;
                        } else {
                            count.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                });
            }
        });
    }

    let backend: Arc<dyn RcloneBackend> =
        Arc::new(FfiRcloneBackend::load(Some(&bridge_lib_path())).expect("load FfiRcloneBackend"));
    let (data, local) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let paths = DesktopPaths::resolve(Some(data.path()), Some(local.path()));
    let (vault, root) = (paths.vault_path(), local.path().to_string_lossy().into_owned());
    backend.init(&vault.to_string_lossy(), "", &root).await.expect("init");
    for (i, url) in urls.into_iter().enumerate() {
        let params = BTreeMap::from([("url".to_string(), url)]);
        backend.save_remote(&format!("stuck{i}"), "http", &params, &[]).await.expect("save remote");
    }
    backend.set_transfer_limits(1000, 1000).await.unwrap();

    let mut running = tokio::task::JoinSet::new();
    for i in 0..FILES {
        let backend = Arc::clone(&backend);
        let dest = local.path().join(format!("{i}.bin")).to_string_lossy().into_owned();
        running.spawn(async move {
            let (path, id) = (format!("{i}.bin"), format!("stuck#{i}"));
            let remote = format!("stuck{}", i % SERVERS);
            backend.download_local_tracked_with_id(&remote, &path, &dest, &id, true).await
        });
    }
    // Browsing has to stay quick while they start, too.
    let limit = Duration::from_secs(2);
    let all_connected = async {
        while connected.load(Ordering::Relaxed) < FILES {
            let listed = tokio::time::timeout(limit, backend.list("local", "")).await;
            listed.expect("browsing is blocked while transfers start").expect("list");
            if let Some(ended) = running.try_join_next() {
                panic!("a download ended early: {:?}", ended.unwrap());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let waited = tokio::time::timeout(Duration::from_secs(20), all_connected).await;
    assert!(waited.is_ok(), "only {} files at once", connected.load(Ordering::Relaxed));

    let listed = tokio::time::timeout(limit, backend.list("local", "")).await;
    listed.expect("browsing is blocked").expect("list");
    for i in 0..FILES {
        let cancelled = tokio::time::timeout(limit, backend.cancel_transfer(&format!("stuck#{i}"))).await;
        cancelled.expect("cancelling is blocked").expect("cancel");
    }
    let finished = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(result) = running.join_next().await {
            assert!(result.unwrap().is_err());
        }
    });
    finished.await.expect("cancelled transfers end");
    server.shutdown_background();
}
