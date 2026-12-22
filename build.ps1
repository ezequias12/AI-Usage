[CmdletBinding()]
param([switch]$Package, [switch]$Test)

$ErrorActionPreference = "Stop"

function New-Archive([string]$ArchiveName, [string]$Release, [Collections.IDictionary]$Files) {
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $dist = [IO.Directory]::CreateDirectory((Join-Path $PSScriptRoot "dist"))
    $archive = Join-Path $dist.FullName $ArchiveName
    $tmp = Join-Path $dist.FullName ([IO.Path]::GetRandomFileName())
    try {
        $zip = [IO.Compression.ZipFile]::Open($tmp, 'Create')
        try {
            [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $Release, "ai-usage.exe")
            foreach ($entry in $Files.Keys) {
                $source = $Files[$entry]
                $path = $PSScriptRoot
                foreach ($part in $source.Split('/')) {
                    $path = Join-Path $path $part
                    if ([IO.File]::GetAttributes($path) -band [IO.FileAttributes]::ReparsePoint) {
                        throw "Refusing to package a linked path: $source"
                    }
                }
                [void][IO.Compression.ZipFileExtensions]::CreateEntryFromFile($zip, $path, $entry)
            }
        } finally {
            $zip.Dispose()
        }
        if ([IO.File]::Exists($archive)) {
            [IO.File]::Replace($tmp, $archive, [NullString]::Value)
        } else {
            [IO.File]::Move($tmp, $archive)
        }
        $hash = (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash.ToLowerInvariant()
        [IO.File]::WriteAllText("$archive.sha256", "$hash  $([IO.Path]::GetFileName($archive))" + [char]10)
        Write-Host "Portable: $archive"
        Write-Host "SHA256: $hash"
    } finally {
        if ([IO.File]::Exists($tmp)) { [IO.File]::Delete($tmp) }
    }
}

# For coworkers: the executable, a short guide and the bundled asset licenses.
function New-UserArchive([string]$Release) {
    New-Archive "AI-Usage-Portable.zip" $Release ([ordered]@{
        "LEEME.txt" = "LEEME.txt"
        "licencias/Geist-OFL.txt" = "ui/fonts/OFL.txt"
        "licencias/Iconos.txt" = "ui/icons/LICENSE.txt"
    })
}

# For editing: the executable plus the complete source tree.
function New-SourceArchive([string]$Release) {
    # Keep a closed list. Files added to a checkout never travel by accident.
    $sources = @(
        ".gitignore"
        "Cargo.lock"
        "Cargo.toml"
        "LEEME-PORTABLE.md"
        "LEEME.txt"
        "README.md"
        "app_icon.ico"
        "build.ps1"
        "build.rs"
        "config.example.json"
        "empaquetar.bat"
        "instalar.bat"
        "install.ps1"
        "rates.json"
        "src/desktop.rs"
        "src/desktop_tests.rs"
        "src/files.rs"
        "src/icon.rs"
        "src/instance.rs"
        "src/lang.rs"
        "src/main.rs"
        "src/model.rs"
        "src/monitor.rs"
        "src/popup.rs"
        "src/pricing.rs"
        "src/report.rs"
        "src/scanner.rs"
        "src/settings.rs"
        "src/snapshot.rs"
        "src/startup.rs"
        "src/tests.rs"
        "src/tray.rs"
        "src/update.rs"
        "src/view.rs"
        "src/worker.rs"
        "start_dashboard.bat"
        "tests/installer.test.ps1"
        "tests/portable.test.ps1"
        "ui/activity.slint"
        "ui/app.slint"
        "ui/common.slint"
        "ui/details.slint"
        "ui/fonts/OFL.txt"
        "ui/fonts/geist-mono.ttf"
        "ui/fonts/geist-mono.woff2"
        "ui/fonts/geist.ttf"
        "ui/fonts/geist.woff2"
        "ui/header.slint"
        "ui/icons/Activity.svg"
        "ui/icons/ArrowDownLeft.svg"
        "ui/icons/ArrowUpRight.svg"
        "ui/icons/CalendarDays.svg"
        "ui/icons/ChartArea.svg"
        "ui/icons/ChartColumn.svg"
        "ui/icons/Gauge.svg"
        "ui/icons/Inbox.svg"
        "ui/icons/LICENSE.txt"
        "ui/icons/Layers.svg"
        "ui/icons/Maximize2.svg"
        "ui/icons/MessagesSquare.svg"
        "ui/icons/Minimize2.svg"
        "ui/icons/RefreshCw.svg"
        "ui/icons/Settings2.svg"
        "ui/icons/Wallet.svg"
        "ui/icons/agy.svg"
        "ui/icons/claude.svg"
        "ui/icons/close.svg"
        "ui/icons/down.svg"
        "ui/icons/logo.svg"
        "ui/icons/maximize.svg"
        "ui/icons/minimize.svg"
        "ui/icons/restore.svg"
        "ui/popup.slint"
        "ui/preferences.slint"
        "ui/snapshot.css"
        "ui/types.slint"
    )
    $files = [ordered]@{}
    foreach ($name in $sources) { $files[$name] = $name }
    New-Archive "AI-Usage-Windows-x64.zip" $Release $files
}

Push-Location $PSScriptRoot
$oldFlags = $env:CARGO_ENCODED_RUSTFLAGS
try {
    $tools = Join-Path $PSScriptRoot "target\build-tools"
    if (!(Get-Command cargo -ErrorAction SilentlyContinue) -and (Test-Path "$tools\cargo\bin\cargo.exe")) {
        $env:CARGO_HOME = "$tools\cargo"
        $env:RUSTUP_HOME = "$tools\rustup"
        $env:PATH = "$tools\cargo\bin;$tools\mingw64\bin;$env:PATH"
    }
    $target = (rustc -vV | Select-String '^host: ').Line.Substring(6)
    if ($target -notmatch '^x86_64-pc-windows-(msvc|gnu)$') {
        throw "Build on Windows x64 with the Rust MSVC or GNU toolchain."
    }

    # Limit absolute paths embedded by the compiler, including paths with spaces.
    $flags = @()
    if ($oldFlags) { $flags += $oldFlags }
    elseif ($env:RUSTFLAGS) { $flags += $env:RUSTFLAGS.Trim() -split '\s+' }
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $HOME ".cargo" }
    if (!$cargoHome.StartsWith("$PSScriptRoot\", [StringComparison]::OrdinalIgnoreCase)) {
        $flags += "--remap-path-prefix=$cargoHome=/cargo"
    }
    $flags += "--remap-path-prefix=$PSScriptRoot=/ai-usage"
    $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
    $options = @("--locked", "--release", "--target", $target, "--target-dir", "target")
    cargo build @options
    if ($LASTEXITCODE) { throw "Release build failed." }
    $release = Join-Path $PSScriptRoot "target\$target\release\ai-usage.exe"
    if ($Test) {
        cargo test @options
        if ($LASTEXITCODE) { throw "Native tests failed." }
        & "$PSScriptRoot\tests\installer.test.ps1"
    }
    $exe = Join-Path $PSScriptRoot "ai-usage.exe"
    if (Get-Process ai-usage -ErrorAction SilentlyContinue | Where-Object Path -eq $exe) {
        if (!$Package) {
            throw "Choose Quit in the AI Usage tray menu before replacing the running executable."
        }
        Write-Warning "The running copy is unchanged. Packaging the new release."
    } else {
        Copy-Item -LiteralPath $release -Destination $exe -Force
        Write-Host "Ready: $exe"
    }
    if ($Package) {
        New-UserArchive $release
        # Loose files for the release page. The app updates itself from the executable.
        Copy-Item -LiteralPath $release -Destination "$PSScriptRoot\dist\ai-usage.exe" -Force
        $licenses = foreach ($name in "ui\fonts\OFL.txt", "ui\icons\LICENSE.txt") {
            [IO.File]::ReadAllText("$PSScriptRoot\$name").Trim()
        }
        [IO.File]::WriteAllText("$PSScriptRoot\dist\LICENCIAS.txt", ($licenses -join "`n`n") + "`n")
        New-SourceArchive $release
        if ($Test) { & "$PSScriptRoot\tests\portable.test.ps1" -Release $release }
    }
} finally {
    $env:CARGO_ENCODED_RUSTFLAGS = $oldFlags
    Pop-Location
}
