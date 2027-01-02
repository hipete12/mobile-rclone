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
  - Off until you choose folders, in the menu of a folder or in Settings. Only these take part, with everything in them, and a folder that is renamed or moved in the app stays chosen. Older versions cached all online remotes unless told otherwise; that no longer happens, so choose your folders after updating. Copies that are there stay.
  - Pictures that are uploaded get their copy from the file on the device, while the upload is still running. They are not downloaded again for it.
  - Devices that work on the same folder at the same time look every 20 seconds which copies the others have made, and take other files.
- **Tags and Favorites (Android & Desktop)**
  - Any file or folder can get tags, and a star makes it a favorite. The tags of a folder are its own and not for what is in it. A folder can be filtered by one tag or by several, for files that have all of them or any of them, or by values (`beach` above 0.8 and `blurry` below 0.3), and sorted by a tag.
  - In the grid, a double tap on a picture (Android) or a click on the star of a tile (desktop) makes it a favorite. Settings can choose another tag for this.
  - The tags of a folder are in the hidden file `.tags.csv` in it, which only exists while something is tagged: one row per file, one column per tag, with values from 0 to 1. The row of a folder has a slash at the end (`Trips/`) and is in the `.tags.csv` next to the folder, not inside it. Scripts that write the file should keep these rows. Buckets can't have tags, because no file can be next to them. Spreadsheets and scripts can read and write it. The apps write 0 and 1.
  - Tags go along when files and folders are renamed, moved, copied, uploaded or downloaded with these apps. Before saving, the file is read again and only the own changes are made to it, so devices don't undo each other. A file that can't be read is never overwritten.
- **Pictures from Subfolders (Android & Desktop)**
  - The grid can show the pictures and videos of a folder and everything below it, by folder or in random order, up to 10,000.
  - The tag filter can search the subfolders too: it shows only the pictures and videos that fit, and only these count towards the limit. Storages that list a whole tree at once (such as S3, Backblaze B2, Google Drive and pCloud) are asked only for the folders with tags, others folder by folder.
- **Duplicate Folders (Desktop)**
  - Finds folders on the same remote with the same pictures, at any depth, also when they are smaller copies or in another format. Shows both folders next to each other, match by match, and deletes the matching pictures or the whole folder on one side.
  - Compares fingerprints of about 200 bytes per picture, which both apps make together with the small copies and keep in `.img/fingerprints/`. Only new pictures are ever read, and only folders with small copies take part. These are the folders chosen for the media cache. The daily check is off until you turn it on.
  - Files on the device never take part, and folders can be left out. Right before deleting, both folders are read again: if anything is different from what was shown, nothing is deleted.
  - Devices share what they have found, "Keep both" and the folders that are left out, in the hidden folder `.mobile-rclone` on the remote. A check that another device did a short while ago is not done again.
- **`mrc`, the version for the terminal (Linux)**
  - Keeps making small copies and checking for duplicates in the background, for example on a server, and has commands for files. See [mrc](#mrc-for-the-terminal).
- **Stream-as-you-go Media & External Apps**
  - Embedded local HTTP Range server (`127.0.0.1` with per-session random auth token & rclone VFS) serves `206 Partial Content` streams directly to VLC, MPV, MX Player, etc. without downloading the full video first—including through `crypt` remotes.
  - Seekable `ContentProvider` (`ProxyFileDescriptor`) + cache fallback for external PDF/image/document apps.
  - **Android `DocumentsProvider`** exposes all configured remotes natively in Android's system file picker.
- **Background Transfer Queue**
  - Android Foreground Service with live transfer notifications, speed/progress tracking, and cancellation.
  - **Settings > Background jobs** suspends everything in the background on Android and desktop: transfers, small copies and the check for duplicates. They go on by themselves when it is turned off again, without sending finished files twice. A file that was half done starts again.
  - On Android, background jobs also wait for Wi-Fi while the phone is on mobile data. This can be turned off. Opening files still works.
- **Starts where you were**
  - Both apps open the remote that was open last.

## mrc for the terminal

`mrc` is one file for Linux on x86_64, from Ubuntu 22.04 or Debian 12 on. Install `ffmpeg` too, or only pictures are cached.

```bash
tar xzf mrc-*-linux-x86_64.tar.gz
sudo mv mrc /usr/local/bin/
```

Bring over the remotes, choose what is cached, and have it work in the background:

```bash
mrc import backup.pqrclone     # made in the app with Remotes > Backup, or an rclone.conf
mrc cache add drive:Photos
mrc install                    # starts with the system (systemd)
```

Remotes with a login in the browser, such as Google Drive, are added in the app and brought over like this.

| Command | What it does |
| --- | --- |
| `mrc start`, `stop`, `status`, `logs` | The service in the background, without systemd |
| `mrc suspend`, `resume` | Has all background jobs wait, also those of the desktop app on this computer |
| `mrc install`, `uninstall` | Has systemd start it, also after a restart. Run it without `sudo` |
| `mrc cache add`, `remove`, `list` | What is cached: remotes or folders with everything in them. Nothing is before you add it |
| `mrc cache now [folder]` | Looks for new files right away. The service does it every 6 hours |
| `mrc cache refresh [folder]` | Makes copies that are there again with the current settings |
| `mrc cache config` | Shows formats, sizes and quality, or changes them, for example `--image-quality 70 --image-size 1920`. `--edit` asks for each one |
| `mrc duplicates check`, `list`, `config` | Folders with the same pictures. `--daily on` has the service check once a day. `mrc` never deletes any, that is done in the desktop app |
| `mrc remotes`, `import`, `ls`, `upload`, `download` | Remotes and files |

On a computer with the desktop app, both use the same remotes and settings. While the service runs, the app leaves the work in the background to it.

## Project Structure

```text
mobile-rclone/
├── go-core/                  # Embedded Go rclone engine, streaming server, PQ vault, JNI bridge & tests
│   ├── pkg/pqvault/          # ML-KEM-1024 + X25519 + Argon2id + XChaCha20-Poly1305 hybrid PQ vault
│   ├── pkg/engine/           # Embedded rclone backend, config manager, HTTP Range server, seekable reader
│   ├── pkg/oauth/            # Local loopback OAuth2 callback helper
│   └── android/              # CGO/JNI entrypoint compiled to librclonebridge.so
├── desktop-rs/               # Desktop app in Rust (egui), and mrc for the terminal (src/mrc)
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
4. Build the desktop app and `mrc`. `mrc` needs at least the glibc of the system it is built on:
   ```bash
   ./scripts/build-appimage.sh
   ./scripts/build-mrc.sh
   ```
