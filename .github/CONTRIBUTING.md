# Contributing to mobile-rclone

## Commit, PR, and Release Attribution Policy
- Author all commits, pull requests, and release notes strictly under the repository maintainer's Git identity without `Co-authored-by:` trailers, `Co-opened` banners, or automated assistant attribution anywhere in the project.
- Run the relevant Go (`cd go-core && go test -race ./...`), Android (`./gradlew testDebugUnitTest`), and Desktop Rust (`cd desktop-rs && cargo test -- --test-threads=1`) checks before opening a pull request to `main`.
