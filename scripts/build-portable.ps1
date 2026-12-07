# TokenPulse Windows 11 x64 Portable Release Builder
param([string]$OutputDirectory)
$ErrorActionPreference = 'Stop'
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $repoRoot

try {
    Write-Output "[1/4] Building Release tokenpulse.exe..."
    cargo build --release -p tokenpulse
    if ($LASTEXITCODE -ne 0) {
        Write-Error "cargo build --release failed with exit code $LASTEXITCODE"
    }

    $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $repoRoot "target" }
    $exePath = Join-Path $targetDir "release\tokenpulse.exe"
    $distRoot = if ($OutputDirectory) { $OutputDirectory } else { Join-Path $repoRoot "dist" }
    $stageDir = Join-Path $distRoot "TokenPulse-win11-x64-portable"
    $zipPath = Join-Path $distRoot "TokenPulse-win11-x64-portable.zip"

    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null

    Write-Output "[2/4] Staging portable files..."
    Copy-Item -Force $exePath (Join-Path $stageDir "tokenpulse.exe")
    Copy-Item -Force (Join-Path $repoRoot "LICENSE") (Join-Path $stageDir "LICENSE")
    Copy-Item -Force (Join-Path $repoRoot "THIRD_PARTY_NOTICES.md") (Join-Path $stageDir "THIRD_PARTY_NOTICES.md")
    Copy-Item -Force (Join-Path $repoRoot "docs\security-and-privacy.md") (Join-Path $stageDir "SECURITY_AND_PRIVACY.md")
    Copy-Item -Force (Join-Path $repoRoot "scripts\antigravity-statusline-bridge.ps1") (Join-Path $stageDir "antigravity-statusline-bridge.ps1")

    Copy-Item -Force (Join-Path $repoRoot "docs\jianguoyun-webdav.md") (Join-Path $stageDir "JIANGUOYUN_WEBDAV.md")

    $readmeTxt = @"
TokenPulse (Windows 11 x64 Portable)
====================================

Quick Start:
1. Double-click tokenpulse.exe (no admin privileges required).
2. A TokenPulse pulse-ring icon appears in the Windows system tray, along with the Direct2D taskbar status bar (Antigravity left, Codex right).
3. Hover the taskbar bar to preview today's model usage and quotas, single-click to pin/unpin the popover card, or double-click (or click the tray icon) to open the Detail Dashboard.
   Closing the detail window immediately destroys its dedicated WebView2 browser process.

Antigravity desktop quota display
TokenPulse reads Gemini weekly and five-hour balances from the local Antigravity desktop service every minute, after detected replies, and on manual refresh.
It verifies the loopback listener and uses the local daemon CSRF token in memory only. No focus change or CLI setup is needed.
If the service is unavailable, the last local snapshot stays visible. Switching to the English Antigravity window and pausing input allows the UI fallback to briefly open the quota menu.
Desktop quota snapshots stay on this device.

Optional Nutstore WebDAV sync
Open Settings > Multi-device sync > Connect Nutstore WebDAV. See JIANGUOYUN_WEBDAV.md.
No Nutstore desktop client is required. The tray and dashboard indicate cloud confirmation.

Optional Antigravity CLI quota display
Sign into the official CLI and merge the following setting into
%USERPROFILE%\.gemini\antigravity-cli\settings.json. Replace the example path
with the absolute path to the PowerShell script beside tokenpulse.exe.
{"statusLine":{"type":"command","command":"powershell.exe -NoProfile -NonInteractive -File \"C:\\TokenPulse\\antigravity-statusline-bridge.ps1\""}}
TokenPulse checks the local snapshot every 90 seconds by default. Each refresh
makes zero network requests. The supported windows depend on what the CLI
reports. After switching accounts, wait for the CLI to write its next status.
Compare the displayed quota with /usage in the CLI.

Security & Privacy:
- 100% local read-only monitoring for OpenAI Codex & Google Antigravity logs.
- Zero third-party network crates, zero telemetry, zero extra model tokens, optional Nutstore WebDAV uploads of sanitized device snapshots only.
- New installations start offline. Startup price refresh (OpenRouter) and automatic updates (GitHub) have separate opt-in settings. You can also check for updates manually.
- Never reads Codex or Antigravity sign-in credentials. Its own optional Nutstore app password is protected with Windows DPAPI.
- See SECURITY_AND_PRIVACY.md and THIRD_PARTY_NOTICES.md for full details.

Note:
- Requires Windows 11 x64. The detail panel reuses the built-in Microsoft Edge WebView2 Runtime; if absent, the tray and Direct2D overlay continue operating normally without silent downloads.
"@
    Set-Content -Path (Join-Path $stageDir "README.txt") -Value $readmeTxt -Encoding UTF8

    Write-Output "[3/4] Compressing portable ZIP..."
    $packageFiles = @("tokenpulse.exe", "LICENSE", "THIRD_PARTY_NOTICES.md", "SECURITY_AND_PRIVACY.md", "README.txt", "JIANGUOYUN_WEBDAV.md", "antigravity-statusline-bridge.ps1") |
        ForEach-Object { Join-Path $stageDir $_ }
    Compress-Archive -LiteralPath $packageFiles -DestinationPath $zipPath -CompressionLevel Optimal -Force

    Write-Output "[4/4] Verifying package budget (< 10 MB) & SHA-256..."
    $exeInfo = Get-Item (Join-Path $stageDir "tokenpulse.exe")
    $zipInfo = Get-Item $zipPath
    $hash = (Get-FileHash -Algorithm SHA256 $zipPath).Hash
    Set-Content -Path "$zipPath.sha256" -Value "$hash  TokenPulse-win11-x64-portable.zip" -Encoding ASCII

    Write-Output ("EXE size : {0:N2} MB ({1} bytes)" -f ($exeInfo.Length / 1MB), $exeInfo.Length)
    Write-Output ("ZIP size : {0:N2} MB ({1} bytes)" -f ($zipInfo.Length / 1MB), $zipInfo.Length)
    Write-Output ("SHA-256  : $hash")

    if ($zipInfo.Length -ge 10MB) {
        Write-Error "Portable ZIP exceeds 10 MB hard limit!"
    }
    Write-Output "PORTABLE_BUILD_OK"
} finally {
    Pop-Location
}
