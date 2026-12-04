# Windows PowerShell 5.1. Example ~/.gemini/antigravity-cli/settings.json:
# {"statusLine":{"type":"command","command":"powershell.exe -NoProfile -NonInteractive -File \"C:\\TokenPulse\\scripts\\antigravity-statusline-bridge.ps1\""}}
$ErrorActionPreference = 'Stop'
$tempPath = $null

function Get-Label($value) {
    if ($value -is [string] -and $value.Trim() -cmatch '\A[A-Za-z0-9 ._()-]{1,96}\z') {
        return $value.Trim()
    }
}

function Copy-Numbers($source, $destination, $names, [bool]$integer) {
    foreach ($name in $names) {
        $value = $source.$name
        if ($value -isnot [long] -and $value -isnot [int] -and $value -isnot [double] -and $value -isnot [decimal]) { continue }
        if ($value -lt 0 -or [double]::IsInfinity($value) -or [double]::IsNaN($value)) { continue }
        if ($integer) {
            if ($value -ne [Math]::Truncate([decimal]$value) -or $value -gt [uint64]::MaxValue) { continue }
            $destination[$name] = [uint64]$value
        } else {
            $destination[$name] = $value
        }
    }
}

try {
    $inputObject = [Console]::In.ReadToEnd() | ConvertFrom-Json -ErrorAction Stop
    $snapshot = @{}
    Copy-Numbers $inputObject $snapshot @('timestamp_ms') $true
    $plan = Get-Label $inputObject.plan_tier
    if ($plan) { $snapshot.plan_tier = $plan }
    $model = Get-Label $inputObject.model.display_name
    if ($model) { $snapshot.model = @{display_name = $model} }
    $quota = @{}
    foreach ($entry in $inputObject.quota.PSObject.Properties) {
        $key = Get-Label $entry.Name
        if (!$key -or $entry.Value -isnot [PSCustomObject]) { continue }
        $q = @{}
        Copy-Numbers $entry.Value $q @('remaining_fraction','remaining_percentage','used_percentage') $false
        Copy-Numbers $entry.Value $q @('reset_in_seconds') $true
        $reset = $entry.Value.reset_time
        if ($reset -is [DateTime]) {
            $reset = $reset.ToUniversalTime().ToString('o', [Globalization.CultureInfo]::InvariantCulture)
        }
        if ($reset -is [string] -and $reset -match '\A\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,9})?(?:Z|[+-]\d\d:\d\d)\z') {
            $q.reset_time = $reset
        }
        if ($q.Count) { $quota[$key] = $q }
    }
    if ($quota.Count) { $snapshot.quota = $quota }
    $context = @{}
    $source = $inputObject.context_window
    Copy-Numbers $source $context @('context_window_size','total_input_tokens','total_output_tokens') $true
    Copy-Numbers $source $context @('used_percentage','remaining_percentage') $false
    $usage = @{}
    Copy-Numbers $source.current_usage $usage @('input_tokens','output_tokens','cache_creation_input_tokens','cache_read_input_tokens') $true
    if ($usage.Count) { $context.current_usage = $usage }
    if ($context.Count) { $snapshot.context_window = $context }

    $encoding = [Text.UTF8Encoding]::new($false)
    $bytes = $encoding.GetBytes(($snapshot | ConvertTo-Json -Depth 5 -Compress))
    if ($bytes.Length -gt 65536) { throw 'size' }
    if ($env:LOCALAPPDATA -notmatch '\A[A-Za-z]:[\\/]') { throw 'path' }
    $dir = [IO.Path]::GetFullPath((Join-Path $env:LOCALAPPDATA 'TokenPulse'))
    $drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($dir))
    if ($drive.DriveType -notin @('Fixed','Removable','Ram')) { throw 'drive' }
    for ($node = [IO.DirectoryInfo]$dir; $node; $node = $node.Parent) {
        if ($node.Exists -and ($node.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'path' }
    }
    [void][IO.Directory]::CreateDirectory($dir)
    $path = Join-Path $dir 'antigravity-statusline-quota.json'
    $candidate = Join-Path $dir ([IO.Path]::GetRandomFileName())
    $stream = [IO.File]::Open($candidate, 'CreateNew', 'Write', 'None')
    $tempPath = $candidate
    try { $stream.Write($bytes, 0, $bytes.Length); $stream.Flush($true) } finally { $stream.Dispose() }
    if (![IO.File]::Exists($path)) {
        try { [IO.File]::Move($tempPath, $path); $tempPath = $null }
        catch [IO.IOException] { if (![IO.File]::Exists($path)) { throw } }
    }
    if ($tempPath) {
        [IO.File]::Replace($tempPath, $path, [System.Management.Automation.Language.NullString]::Value)
        $tempPath = $null
    }
    [Console]::WriteLine("Antigravity | {0} quota windows" -f $quota.Count)
} catch {
    [Console]::WriteLine('Antigravity | status unavailable')
    exit 1
} finally {
    if ($tempPath) { [IO.File]::Delete($tempPath) }
}
