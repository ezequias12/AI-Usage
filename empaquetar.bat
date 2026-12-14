@echo off
setlocal
title Empaquetar AI Usage Telemetry (zip portable)
cd /d "%~dp0"
python pack_portable.py
if errorlevel 1 (
    echo [ERROR] No se pudo crear el zip. Revisa que python este en el PATH.
    pause
    exit /b 1
)
echo.
echo Zip listo: AI-Usage-Telemetry.zip
echo Llevalo a la otra PC, descomprimilo y corre adaptar.bat
echo ^(o decile a la IA de esa PC que siga LEEME-PORTABLE.md^).
pause
