[CmdletBinding()]
param([switch]$LocalOnly)

$ErrorActionPreference = "Stop"

$exe = Join-Path $PSScriptRoot "ai-usage.exe"
if (!(Test-Path -LiteralPath $exe -PathType Leaf)) {
    throw "Missing ai-usage.exe. Extract the complete portable ZIP or run build.ps1 first."
}
$shell = New-Object -ComObject WScript.Shell
$destinations = @($PSScriptRoot)
if (!$LocalOnly) {
    $destinations += [Environment]::GetFolderPath('Programs')
}
foreach ($dir in $destinations) {
    foreach ($item in @(@("AI Usage",""), @("AI Usage Tray","--tray"))) {
        $path = Join-Path $dir ($item[0] + ".lnk")
        $link = $shell.CreateShortcut($path)
        $link.TargetPath = $exe
        $link.Arguments = $item[1]
        $link.WorkingDirectory = $PSScriptRoot
        $link.IconLocation = "$exe,0"
        $link.WindowStyle = 1
        $link.Save()
        Write-Host "Created $path"
    }
}
if (!$LocalOnly) {
    # Associate desktop notifications with the current user's copy of the app.
    $id = "HKCU:\Software\Classes\AppUserModelId\local.aiusage.telemetry"
    New-Item -Path $id -Force | Out-Null
    New-ItemProperty -LiteralPath $id -Name DisplayName -Value "AI Usage" -PropertyType String -Force | Out-Null
}
