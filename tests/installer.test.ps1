# Isolate the shortcuts and leave the user's Start menu and registry untouched.
$ErrorActionPreference = "Stop"
$folder = Join-Path ([IO.Path]::GetTempPath()) ("AI Usage " + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $folder | Out-Null
try {
    Copy-Item -LiteralPath "$PSScriptRoot\..\install.ps1" -Destination $folder
    $exe = Join-Path $folder "ai-usage.exe"
    New-Item -ItemType File -Path $exe | Out-Null
    & "$folder\install.ps1" -LocalOnly
    & "$folder\install.ps1" -LocalOnly
    $shell = New-Object -ComObject WScript.Shell
    foreach ($item in @(@("AI Usage",""), @("AI Usage Tray","--tray"))) {
        $link = $shell.CreateShortcut((Join-Path $folder ($item[0] + ".lnk")))
        if ($link.TargetPath -ne $exe -or $link.WorkingDirectory -ne $folder -or $link.Arguments -ne $item[1]) {
            throw "Unexpected shortcut for $($item[0])."
        }
    }
    Write-Host "Local shortcut checks passed."
} finally {
    foreach ($file in @("AI Usage.lnk", "AI Usage Tray.lnk", "install.ps1", "ai-usage.exe")) {
        $path = Join-Path $folder $file
        if (Test-Path -LiteralPath $path) { Remove-Item -LiteralPath $path }
    }
    [IO.Directory]::Delete($folder)
}
