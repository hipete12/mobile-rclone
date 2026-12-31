# mobile-rclone

A fast, native Android file explorer powered by an embedded **Go `rclone`** core, **Kotlin + Jetpack Compose** UI, **on-the-fly media streaming** (even from encrypted `crypt` remotes), **Android `DocumentsProvider`** integration, and **post-quantum hybrid vault encryption**.

## Key Features

- **Full Rclone Remote Management**
  - Built-in **Local Storage** default remote (`/storage/emulated/0`).
  - Add, edit, and delete remotes across rclone-compatible backends (S3 / MinIO / R2 / Backblaze with custom endpoints, WebDAV, SFTP, FTP, HTTP, Google Drive, OneDrive, Dropbox, Memory, and custom raw key-value configs).
  - Guided **`crypt` remote setup** wrapping any existing remote with 256-bit/512-bit CSPRNG password & salt generation and full compatibility with desktop `rclone`.
  - Import & export `rclone.conf` files (including encrypted configs and post-quantum `.pqrclone` vault backups).
  - **In-app OAuth2 login** using Chrome Custom Tabs + local loopback callback.
- **Post-Quantum Security Architecture**
  - **At-rest `rclone.conf` vault**: Hybrid **ML-KEM-1024 (NIST FIPS 203) + X25519 + HKDF-SHA-512 + XChaCha20-Poly1305** envelope combined with **Android Keystore (AES-256-GCM)** hardware-backed key protection.
  - **Encrypted portable config export**: Passphrase-protected **Argon2id + ML-KEM-1024 + XChaCha20-Poly1305** vault files.
  - **In-transit**: Go 1.24 **TLS 1.3 with hybrid PQ key exchange (`X25519MLKEM768`)** enabled for HTTPS remotes.
  - **Remote `crypt`**: 256-bit symmetric XSalsa20-Poly1305 + EME-AES-256 (128-bit post-quantum security against Grover's algorithm) paired with CSPRNG 256–512 bit keys.
- **Native File Explorer & Built-in Editor**
  - Fast Jetpack Compose explorer with clickable breadcrumb bar, multi-select, search/sort, and persistent clipboard bar.
  - Copy, cut, move, rename, delete, mkdir, and **cross-remote transfers** (including Local ↔ Cloud ↔ Crypt).
  - Create new files and edit text/markdown/code notes directly in-app and save back to any remote.
- **Built-In Video Player (Android & Desktop)**
  - Plays videos from any remote, also through `crypt`, without downloading them first. Double-tap to skip 10 seconds, drag sideways to move through the video, swipe down to close. The time line shows which parts are loaded.
  - Reads ahead in memory only (64 MiB on phones, 128 MiB on computers); closing the player ends the stream and drops it.
  - Switches between the small copy from the media cache and the original while it plays. The player and the picture viewer remember the choice for the next files. The desktop app needs `ffmpeg` on the `PATH`.
- **Media Cache (Android & Desktop)**
  - Keeps small copies of pictures and videos in `.img` next to them on the remote, so that all your devices share them. Files on the device never get one.
  - Pictures that are uploaded get their copy from the file on the device, while the upload is still running. They are not downloaded again for it.
  - Devices that work on the same folder at the same time look every 20 seconds which copies the others have made, and take other files.
- **Duplicate Folders (Desktop)**
  - Finds folders on the same remote with the same pictures, at any depth, also when they are smaller copies or in another format. Shows both folders next to each other, match by match, and deletes the matching pictures or the whole folder on one side.
  - Compares fingerprints of about 200 bytes per picture, which both apps make together with the small copies and keep in `.img/fingerprints/`. Only new pictures are ever read, and only folders with small copies take part.
  - Files on the device never take part, and folders can be left out. Right before deleting, both folders are read again: if anything is different from what was shown, nothing is deleted.
- **Stream-as-you-go Media & External Apps**
  - Embedded local HTTP Range server (`127.0.0.1` with per-session random auth token & rclone VFS) serves `206 Partial Content` streams directly to VLC, MPV, MX Player, etc. without downloading the full video first—including through `crypt` remotes.
  - Seekable `ContentProvider` (`ProxyFileDescriptor`) + cache fallback for external PDF/image/document apps.
  - **Android `DocumentsProvider`** exposes all configured remotes natively in Android's system file picker.
- **Background Transfer Queue**
  - Android Foreground Service with live transfer notifications, speed/progress tracking, and cancellation.

## Project Structure

```text
mobile-rclone/
├── go-core/                  # Embedded Go rclone engine, streaming server, PQ vault, JNI bridge & tests
│   ├── pkg/pqvault/          # ML-KEM-1024 + X25519 + Argon2id + XChaCha20-Poly1305 hybrid PQ vault
│   ├── pkg/engine/           # Embedded rclone backend, config manager, HTTP Range server, seekable reader
│   ├── pkg/oauth/            # Local loopback OAuth2 callback helper
│   └── android/              # CGO/JNI entrypoint compiled to librclonebridge.so
├── app/                      # Android Kotlin + Jetpack Compose application
├── scripts/                  # Native cross-compilation & build helper scripts
└── .github/workflows/        # CI: Go tests, Kotlin unit tests, and APK builds
```

## Building

1. Build the native Go rclone library (`arm64-v8a`, `armeabi-v7a`, `x86_64`):
   ```bash
   ./scripts/build-go.sh
   ```
2. Run all tests:
   ```bash
   (cd go-core && go test -v -race ./...)
   ./gradlew testDebugUnitTest
   ```
3. Build the debug APK:
   ```bash
   ./gradlew assembleDebug
   ```
