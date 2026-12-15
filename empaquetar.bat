@echo off
setlocal
"%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -File "%~dp0build.ps1" -Test -Package
set "result=%errorlevel%"
pause
exit /b %result%
