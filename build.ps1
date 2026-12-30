# Builds Tributary. Needs Rust (GNU toolchain), w64devkit and Node.
$ErrorActionPreference = "Stop"
$env:PATH = "$HOME\.cargo\bin;$HOME\tributary-toolchain\w64devkit\bin;$env:PATH"
Set-Location $PSScriptRoot
npm --prefix ui install
npm --prefix ui run build
if ($LASTEXITCODE) { throw "UI build failed" }
cargo build --release -p tributary --features tauri/custom-protocol
if ($LASTEXITCODE) { throw "App build failed" }
Copy-Item bin\yt-dlp.exe target\release\ -ErrorAction SilentlyContinue
Write-Host "Built $PSScriptRoot\target\release\tributary.exe"
