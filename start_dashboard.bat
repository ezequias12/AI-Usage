@echo off
setlocal
if not exist "%~dp0ai-usage.exe" (
    echo Run instalar.bat first.
    exit /b 1
)
start "" "%~dp0ai-usage.exe" %*
