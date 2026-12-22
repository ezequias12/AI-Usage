# Check the archive and run its CLI in an isolated profile with synthetic data.
[CmdletBinding()]
param([string]$Release)
$ErrorActionPreference = "Stop"
$root = (Resolve-Path -LiteralPath "$PSScriptRoot\..").Path
$archive = Join-Path $root "dist\AI-Usage-Windows-x64.zip"
if (!$Release) {
    $hostTarget = (rustc -vV | Select-String '^host: ').Line.Substring(6)
    $Release = Join-Path $root "target\$hostTarget\release\ai-usage.exe"
}
if (((Get-Content -LiteralPath "$archive.sha256") -split ' ')[0] -ne (Get-FileHash -LiteralPath $archive).Hash) {
    throw "Archive hash mismatch."
}

function Invoke-Report([string]$Mode, [string]$Folder = $out) {
    $output = Join-Path $temp "report.txt"
    $errors = Join-Path $temp "errors.txt"
    $p = Start-Process -FilePath "$Folder\ai-usage.exe" -WorkingDirectory $temp -ArgumentList $Mode -PassThru -Wait -WindowStyle Hidden -RedirectStandardOutput $output -RedirectStandardError $errors
    if ($p.ExitCode) { throw "$Mode failed. $(Get-Content -LiteralPath $errors -Raw)" }
    Get-Content -LiteralPath $output -Encoding UTF8 -Raw
}

$base = [IO.Path]::GetFullPath([IO.Path]::GetTempPath())
$temp = Join-Path $base ("AI Usage test " + [guid]::NewGuid().ToString("N"))
$out = Join-Path $temp "Work PC"
$previousHome = $env:HOME
$previousProfile = $env:USERPROFILE
$utf8 = [Text.UTF8Encoding]::new($false)
New-Item -ItemType Directory -Path $temp | Out-Null
try {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $zip = [IO.Compression.ZipFile]::OpenRead($archive)
    try {
        $names = @($zip.Entries.FullName)
        foreach ($name in $names) {
            if ($name -cnotmatch '^(\.gitignore|ai-usage\.exe|app_icon\.ico|Cargo\.(toml|lock)|build\.rs|rates\.json|config\.example\.json|README\.md|LEEME-PORTABLE\.md|LEEME\.txt|(empaquetar|instalar|start_dashboard)\.bat|(build|install)\.ps1|src/[a-z_]+\.rs|tests/[a-z]+\.test\.ps1|ui/([a-z]+\.slint|snapshot\.css|fonts/(geist(-mono)?\.(ttf|woff2)|OFL\.txt)|icons/([A-Za-z0-9]+\.svg|LICENSE\.txt)))$') {
                throw "Unexpected path in package: $name"
            }
        }
        if (($names | Sort-Object -Unique).Count -ne $names.Count) { throw "Duplicate package entry." }
    } finally {
        $zip.Dispose()
    }
    [IO.Compression.ZipFile]::ExtractToDirectory($archive, $out)
    foreach ($name in $names) {
        $source = if ($name -eq "ai-usage.exe") { $Release } else { Join-Path $root $name }
        $copy = Join-Path $out $name
        if ((Get-FileHash -LiteralPath $source).Hash -ne (Get-FileHash -LiteralPath $copy).Hash) {
            throw "Incorrect package content: $name"
        }
    }
    $required = @("ai-usage.exe",".gitignore","Cargo.toml","Cargo.lock","build.rs","build.ps1","rates.json",
        "README.md","LEEME-PORTABLE.md","LEEME.txt","app_icon.ico","config.example.json","install.ps1","instalar.bat","empaquetar.bat","start_dashboard.bat")
    foreach ($dir in @("src","ui","tests")) {
        $required += Get-ChildItem -LiteralPath (Join-Path $root $dir) -Recurse -File |
            Where-Object Extension -in ".rs",".slint",".ps1",".css",".svg",".ttf",".woff2",".txt" |
            ForEach-Object { $_.FullName.Substring($root.Length+1).Replace("\","/") }
    }
    $diff = Compare-Object -ReferenceObject $required -DifferenceObject $names -CaseSensitive
    if ($diff) { throw "Source manifest out of date: $($diff.InputObject)" }

    # The archive for end users must work with nothing but its own files.
    $light = Join-Path $root "dist\AI-Usage-Portable.zip"
    if (((Get-Content -LiteralPath "$light.sha256") -split ' ')[0] -ne (Get-FileHash -LiteralPath $light).Hash) {
        throw "Portable archive hash mismatch."
    }
    if ((Get-FileHash -LiteralPath "$root\dist\ai-usage.exe").Hash -ne (Get-FileHash -LiteralPath $Release).Hash) {
        throw "The loose executable is not this release."
    }
    $user = Join-Path $temp "Portable"
    [IO.Compression.ZipFile]::ExtractToDirectory($light, $user)
    $expected = @{
        "ai-usage.exe" = $Release
        "LEEME.txt" = "$root\LEEME.txt"
        "licencias\Geist-OFL.txt" = "$root\ui\fonts\OFL.txt"
        "licencias\Iconos.txt" = "$root\ui\icons\LICENSE.txt"
    }
    $found = @(Get-ChildItem -LiteralPath $user -Recurse -File | ForEach-Object { $_.FullName.Substring($user.Length+1) })
    if (Compare-Object @($expected.Keys) $found -CaseSensitive) { throw "Unexpected portable contents: $found" }
    foreach ($name in $found) {
        if ((Get-FileHash -LiteralPath $expected[$name]).Hash -ne (Get-FileHash -LiteralPath (Join-Path $user $name)).Hash) {
            throw "Incorrect portable content: $name"
        }
    }

    $env:USERPROFILE = $temp
    $env:HOME = $temp
    $project = Join-Path $temp ".claude\projects\demo"
    $outside = Join-Path $temp "outside"
    $brain = Join-Path $temp ".gemini\antigravity\brain\session\.system_generated"
    foreach ($dir in @($project,$outside,$brain)) { [void][IO.Directory]::CreateDirectory($dir) }
    $config = '{"budgets":{"claude":7},"daily_notifications":false}'
    [IO.File]::WriteAllText("$out\config.json", $config, $utf8)
    $event = @{
        type = "assistant"
        timestamp = [DateTime]::UtcNow.ToString("o")
        sessionId = "session-private-id"
        requestId = "request"
        message = @{model="claude-opus-5-5 </script>"; usage=@{input_tokens=100000}; content="private-message"}
    }
    $row = ConvertTo-Json $event -Depth 5 -Compress
    [IO.File]::WriteAllLines("$project\session.jsonl", @($row,$row), $utf8)
    [IO.File]::WriteAllText("$outside\extra.jsonl", $row.Replace('"request"', '"outside"'), $utf8)
    $unrelated = @{type="PLANNER_RESPONSE"; created_at=$event.timestamp; model="gemini"; input_tokens=10000}
    [IO.File]::WriteAllText("$outside\transcript.jsonl", (ConvertTo-Json $unrelated -Compress), $utf8)
    $links = @("$project\other","$brain\logs")
    try {
        foreach ($link in $links) {
            New-Item -ItemType Junction -Path $link -Target $outside | Out-Null
        }
        $report = Invoke-Report "--once" | ConvertFrom-Json
        if ($report.target_day.calls -ne 1 -or $report.target_day.est_usd -ne 0.4 -or $report.budgets.claude -ne 7) {
            throw "Unexpected usage or a junction escaped the log directory."
        }
        # No config.json, sources or developer tools on PATH.
        $previousPath = $env:PATH
        try {
            $env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
            $report = Invoke-Report "--once" $user | ConvertFrom-Json
        } finally { $env:PATH = $previousPath }
        if ($report.target_day.est_usd -ne 0.4 -or $report.budgets.claude -ne 10) { throw "Portable executable failed." }
        Invoke-Report "--build-html" | Out-Null
    } finally {
        foreach ($link in $links) {
            if (Test-Path -LiteralPath $link) { [IO.Directory]::Delete($link) }
        }
    }
    $html = [IO.File]::ReadAllText("$out\usage-snapshot.html")
    if ($html -match 'private-id|private-message|<script|https?://' -or !$html.Contains('&lt;/script&gt;') -or !$html.Contains('$0.40')) {
        throw "Unsafe or incomplete report."
    }
    if ([IO.File]::ReadAllText("$out\config.json") -ne $config) { throw "CLI changed the configuration." }
    Write-Host "Verified $($names.Count) files, CLI, isolated logs, preferences and offline export."
} finally {
    $env:USERPROFILE = $previousProfile
    $env:HOME = $previousHome
    $resolved = (Resolve-Path -LiteralPath $temp).Path
    if ($resolved -eq $temp -and (Split-Path -Parent $resolved) -eq $base.TrimEnd('\') -and
        !(Get-ChildItem -LiteralPath $resolved -Recurse -Force -Attributes ReparsePoint)) {
        Remove-Item -LiteralPath $resolved -Recurse -Force
    }
}
