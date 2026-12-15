@echo off
setlocal
cd /d "%~dp0" || exit /b 1
if not exist "ai-usage.exe" (
    if not exist "build.ps1" goto missing
    "%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -File "%~dp0build.ps1"
    if errorlevel 1 goto failed
)
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -File "%~dp0install.ps1"
if errorlevel 1 goto failed
echo AI Usage is ready. Choose Settings to configure budgets or Start with Windows.
pause
exit /b 0
:missing
echo Missing ai-usage.exe. Extract the complete ZIP.
:failed
pause
exit /b 1
