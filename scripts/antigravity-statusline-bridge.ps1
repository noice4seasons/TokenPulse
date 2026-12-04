# Windows PowerShell 5.1. Example ~/.gemini/antigravity-cli/settings.json:
# {"statusLine":{"type":"command","command":"powershell.exe -NoProfile -NonInteractive -File \"C:\\TokenPulse\\scripts\\antigravity-statusline-bridge.ps1\""}}
$ErrorActionPreference = 'Stop'
$tempPath = $null

function Get-Label($value) {
    if ($value -is [string] -and $value.Trim() -cmatch '\A[A-Za-z0-9 ._()-]{1,96}\z') {
        return $value.Trim()
    }
}

function Get-GroupLabel($value) {
    if ($value -is [string] -and $value.Trim() -cmatch '\A[\p{L}\p{N} ._()+&-]{1,96}\z') { return $value.Trim() }
}

function Get-ScopeTag($email, $project) {
    if ($email -isnot [string] -or $email.Length -gt 320 -or
        $email.Trim() -notmatch '\A[^\s@\p{C}]+@[^\s@\p{C}]+\z') { return }
    if ($null -ne $project -and $project -isnot [string]) { return }
    # Hash a framed tuple so distinct accounts/projects cannot alias through concatenation.
    $parts = @([Environment]::MachineName, [Environment]::UserDomainName, [Environment]::UserName,
        $email.Trim().ToLowerInvariant(), ([string]$project).Trim())
    $bytes = [Text.Encoding]::UTF8.GetBytes((ConvertTo-Json -InputObject $parts -Compress))
    $hash = [Security.Cryptography.SHA256]::Create()
    try { return [BitConverter]::ToString($hash.ComputeHash($bytes)).Replace('-','').ToLowerInvariant() }
    finally { $hash.Dispose() }
}

function Copy-Reset($value, $destination, $key) {
    if ($value -is [DateTime]) {
        $value = $value.ToUniversalTime().ToString('o', [Globalization.CultureInfo]::InvariantCulture)
    }
    if ($value -is [string] -and $value -match '\A\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d(?:\.\d{1,9})?(?:Z|[+-]\d\d:\d\d)\z') {
        $destination[$key] = $value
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
    [Console]::InputEncoding = [Text.UTF8Encoding]::new($false, $true)
    $inputObject = [Console]::In.ReadToEnd() | ConvertFrom-Json -ErrorAction Stop
    if ($inputObject.agent_state -ceq 'authenticating') {
        $inputObject = [PSCustomObject]@{timestamp_ms = $inputObject.timestamp_ms}
    }
    $snapshot = @{}
    $tag = Get-ScopeTag $inputObject.email $inputObject.cloudaicompanionProject
    if ($tag) { $snapshot.scope_tag = $tag }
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
        if ($entry.Value.disabled -is [bool] -and $entry.Value.disabled) { $q.disabled = $true }
        Copy-Numbers $entry.Value $q @('remaining_fraction','remaining_percentage','used_percentage') $false
        Copy-Numbers $entry.Value $q @('reset_in_seconds') $true
        Copy-Reset $entry.Value.reset_time $q 'reset_time'
        $quota[$key] = $q
    }
    if ($quota.Count) { $snapshot.quota = $quota }
    # Only project quota fields delivered on stdin. Never copy the full response.
    $groups = @(foreach ($group in $inputObject.quotaSummary.groups) {
        if ($group -isnot [PSCustomObject] -or $group.buckets -isnot [Array]) { continue }
        $g = @{}
        foreach ($key in @('groupId','id','displayName','groupName')) {
            $value = Get-GroupLabel $group.$key
            if ($value) { $g[$key] = $value }
        }
        if ($group.disabled -is [bool] -and $group.disabled) { $g.disabled = $true }
        $g.buckets = @(foreach ($bucket in $group.buckets) {
            if ($bucket.window -isnot [string] -or $bucket.window -cnotin @('weekly','5h')) { continue }
            $b = @{ window = $bucket.window }
            if ($bucket.disabled -is [bool] -and $bucket.disabled) { $b.disabled = $true }
            Copy-Numbers $bucket $b @('remainingFraction') $false
            Copy-Reset $bucket.resetTime $b 'resetTime'
            $b
        })
        $g
    })
    if ($groups.Count) { $snapshot.quotaSummary = @{ groups = $groups } }
    $models = @{}
    foreach ($entry in $inputObject.models.PSObject.Properties) {
        $key = Get-Label $entry.Name
        if (!$key -or $entry.Value.quotaInfo -isnot [PSCustomObject]) { continue }
        $info = @{}
        Copy-Numbers $entry.Value.quotaInfo $info @('remainingFraction') $false
        Copy-Reset $entry.Value.quotaInfo.resetTime $info 'resetTime'
        $m = @{quotaInfo = $info}
        $name = Get-GroupLabel $entry.Value.displayName
        if ($name) { $m.displayName = $name }
        $models[$key] = $m
    }
    if ($models.Count) { $snapshot.models = $models }
    $context = @{}
    $source = $inputObject.context_window
    Copy-Numbers $source $context @('context_window_size','total_input_tokens','total_output_tokens') $true
    Copy-Numbers $source $context @('used_percentage','remaining_percentage') $false
    $usage = @{}
    Copy-Numbers $source.current_usage $usage @('input_tokens','output_tokens','cache_creation_input_tokens','cache_read_input_tokens') $true
    if ($usage.Count) { $context.current_usage = $usage }
    if ($context.Count) { $snapshot.context_window = $context }

    $encoding = [Text.UTF8Encoding]::new($false)
    $bytes = $encoding.GetBytes(($snapshot | ConvertTo-Json -Depth 8 -Compress))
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
    [Console]::WriteLine(("Antigravity | {0} quota groups, {1} model or legacy entries" -f $groups.Count,($models.Count + $quota.Count)))
} catch {
    [Console]::WriteLine('Antigravity | status unavailable')
    exit 1
} finally {
    if ($tempPath) { [IO.File]::Delete($tempPath) }
}
