# Builds Tributary-Setup.exe. ffmpeg and Node are copied from this PC.
$ErrorActionPreference = "Stop"
$env:PATH = "$HOME\.cargo\bin;$HOME\tributary-toolchain\w64devkit\bin;$env:PATH"
Set-Location $PSScriptRoot

$stage = "installer\stage"
New-Item -ItemType Directory -Force "$stage\extension\icons" | Out-Null
foreach ($tool in "ffmpeg", "ffprobe", "node") {
    $source = (Get-Command "$tool.exe").Source
    Copy-Item $source "$stage\$tool.exe"
}
Copy-Item bin\yt-dlp.exe $stage
# Only what the browser needs: no tests and never a pairing code.
foreach ($f in "manifest.json", "background.js", "match.js", "video.js", "popup.html", "popup.css", "popup.js", "icons\32.png", "icons\128.png") {
    Copy-Item "extension\$f" "$stage\extension\$f"
}

npm --prefix ui run build
if ($LASTEXITCODE) { throw "UI build failed" }
& .\ui\node_modules\.bin\tauri.cmd build --config installer\tauri.installer.json
if ($LASTEXITCODE) { throw "Installer build failed" }
$setup = Get-ChildItem target\release\bundle\nsis\*-setup.exe | Select-Object -First 1
Copy-Item $setup.FullName Tributary-Setup.exe
Write-Host "Built $PSScriptRoot\Tributary-Setup.exe"
