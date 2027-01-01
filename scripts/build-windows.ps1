$ErrorActionPreference = "Stop"

$RootDir = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$GoCoreDir = Join-Path $RootDir "go-core"
$DesktopDir = Join-Path $RootDir "desktop-rs"
$NativeDir = Join-Path $DesktopDir "native"
$DistDir = Join-Path $RootDir "dist-desktop"
$StageDir = Join-Path $DistDir "windows-stage"

New-Item -ItemType Directory -Force -Path $NativeDir, $DistDir, $StageDir | Out-Null

Write-Host "==> [1/4] Building Go rclone C-shared bridge (rclonebridge.dll)..."
Push-Location $GoCoreDir
try {
    $env:CGO_ENABLED = "1"
    $env:GOOS = "windows"
    $env:GOARCH = "amd64"
    $DllPath = Join-Path $NativeDir "rclonebridge.dll"
    go build -buildmode=c-shared -trimpath -ldflags="-s -w" -o $DllPath ./desktop
    if ($LASTEXITCODE -ne 0) { throw "go build failed" }
} finally {
    Pop-Location
}

Write-Host "==> [2/4] Running Rust tests & building release executable..."
Push-Location $DesktopDir
try {
    cargo test -- --test-threads=1
    if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }
    cargo build --release --bin mobile-rclone-desktop
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release failed" }
} finally {
    Pop-Location
}

Write-Host "==> [3/4] Staging Windows installer payload..."
Copy-Item -Force (Join-Path $DesktopDir "target\release\mobile-rclone-desktop.exe") (Join-Path $StageDir "mobile-rclone-desktop.exe")
Copy-Item -Force (Join-Path $NativeDir "rclonebridge.dll") (Join-Path $StageDir "rclonebridge.dll")

Write-Host "==> [4/4] Building NSIS installer..."
$NsisExe = Get-Command makensis -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source
if (-not $NsisExe) {
    $DefaultNsis = "C:\Program Files (x86)\NSIS\makensis.exe"
    if (Test-Path $DefaultNsis) {
        $NsisExe = $DefaultNsis
    } else {
        throw "makensis.exe not found. Install NSIS (e.g. choco install nsis) and re-run."
    }
}

$NsiScript = Join-Path $DesktopDir "packaging\windows\installer.nsi"
& $NsisExe $NsiScript
if ($LASTEXITCODE -ne 0) { throw "makensis failed" }

$InstallerPath = Join-Path $DistDir "mobile-rclone-desktop-setup-x64.exe"
Get-Item $InstallerPath | Format-Table Name, Length, LastWriteTime
Write-Host "==> Done! Windows installer ready at: $InstallerPath"
