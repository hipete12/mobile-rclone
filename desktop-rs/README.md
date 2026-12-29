# Mobile Rclone Desktop (`desktop-rs`)

Cross-platform native Rust desktop client for `mobile-rclone` (`eframe`/`egui` UI + embedded Go `rclone` core via native C FFI).

## Features (Full Parity with Mobile + Desktop Ergonomics)

- **Post-Quantum Encrypted Vault:** `ML-KEM-1024 + X25519 + HKDF-SHA-512 + XChaCha20-Poly1305` (zero plaintext `rclone.conf` on disk) + portable `.pqrclone` passphrase backups (`Argon2id + XChaCha20-Poly1305`).
- **Remotes & Live Schema Validation:** Add/edit/delete remotes with live provider-aware `rclone` `fs.Registry` dropdowns and validation, `rclone.conf` import/export, OAuth2 browser loopback, and Guided Crypt Remote Setup with CSPRNG secret generator & classical/PQ entropy estimator.
- **File Explorer & Cross-Remote Operations:** Default `local` remote + any cloud or `crypt` remote, compact 44px top toolbar, slim breadcrumbs, search filter, sorting, copy/cut/paste across remotes, rename, delete, recursive folder uploads, and an in-app Device Upload Picker with **Select All**.
- **Uncropped Masonry Grid Viewer & Fullscreen Mode:** Configurable columns (1–8), tile margins (0–24px), and labels on entry; preserves 100% of every image's natural aspect ratio with zero cropping; edge-to-edge Fullscreen Grid Mode (`F11` / `Esc`) with translucent floating controls.
- **Per-Folder `.img` Media Cache:** Optional automatic `.img/` compression cache per folder (WebP Lossy/Lossless, JPEG, PNG; H.264/H.265/Poster-only via `ffmpeg` with HTTP-range poster fallback for oversized videos), change detection, orphan GC, and read-only remote skipping.
- **Built-In Video Player:** Plays videos from any remote without downloading them first (needs `ffmpeg` on the `PATH`). Click to pause, double-click to skip 10 seconds at the sides or go full screen in the middle, drag to move through the video; `Space`, `←`/`→`, `F` and `Esc` on the keyboard. The time line shows which parts are loaded, and small copies from the media cache can be played instead of the original. Read-ahead data stays in memory and is dropped when the player closes.
- **In-App Text Editor, HTTP Streaming, & Default Apps:** `Ctrl+S` text/note editor, localhost HTTP Byte-Range streaming for video/audio without full download, and "Open with…" with persistent **"Always use this app"** per extension.

## Building & Packaging

### Linux AppImage

```bash
bash scripts/build-appimage.sh
./dist-desktop/mobile-rclone-x86_64.AppImage
```

### Windows x64 Installer (NSIS)

On Windows (with Go, MinGW-w64 GCC, Rust, and NSIS installed):

```powershell
.\scripts\build-windows.ps1
# Output: dist-desktop\mobile-rclone-desktop-setup-x64.exe
```

### Running Tests

```bash
bash scripts/build-desktop-go.sh
cd desktop-rs
cargo test -- --test-threads=1
```
