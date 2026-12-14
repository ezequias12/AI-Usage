@echo off
setlocal
title Adaptar AI Usage Telemetry (portable)
cd /d "%~dp0"

set "PY=python"
python --version >nul 2>&1
if errorlevel 1 (
    py --version >nul 2>&1
    if errorlevel 1 (
        echo [ERROR] No se encontro Python 3.10+ ^(ni "python" ni el launcher "py"^).
        echo Instala Python marcando "Add to PATH" y volve a correr adaptar.bat.
        echo Ojo: si "python" abre la Microsoft Store, ese acceso no sirve.
        pause
        exit /b 1
    )
    set "PY=py"
)
echo Python detectado: %PY%
for /f "delims=" %%v in ('%PY% --version 2^>^&1') do echo   %%v

echo.
echo Carpetas de logs de esta PC ^(solo lectura, no se modifican^):
if exist "%USERPROFILE%\.gemini\antigravity\brain" (echo   [OK]  Antigravity: %USERPROFILE%\.gemini\antigravity\brain) else (echo   [--] Antigravity: no encontrada)
if exist "%USERPROFILE%\.claude\projects" (echo   [OK]  Claude:      %USERPROFILE%\.claude\projects) else (echo   [--] Claude: no encontrada)

if not exist "config.json" (
    copy "config.example.json" "config.json" >nul
    echo.
    echo config.json creado desde config.example.json ^(presupuestos default^).
) else (
    echo.
    echo config.json ya existe, se respeta tal cual.
)

echo.
echo Intentando instalar dependencias opcionales ^(pywebview, pystray, pillow^)...
echo Si la politica corporativa bloquea pip, no pasa nada: se usa el modo stdlib.
%PY% -m pip install --quiet pywebview pystray pillow
if errorlevel 1 (
    echo [AVISO] pip fallo o esta bloqueado. Modo stdlib: python usage_server.py
) else (
    echo Dependencias instaladas.
)

echo.
echo Corriendo tests...
%PY% -m unittest discover -s tests
if errorlevel 1 echo [AVISO] Algun test fallo; revisa la salida de arriba.

echo.
echo Prueba rapida ^(--once^)...
%PY% usage_server.py --once >nul 2>once_err.tmp
if errorlevel 1 (
    echo [ERROR] --once fallo. Detalle:
    type once_err.tmp
) else (
    echo [OK] El servidor genera el payload sin errores.
)
if exist once_err.tmp del once_err.tmp

echo.
echo Listo. Proximos pasos:
echo   - Modo completo ^(ventana + tray^): instalar.bat   [solo si pip funciono]
echo   - Modo stdlib:  python usage_server.py
echo   - Si algo falla, decile a tu IA que siga LEEME-PORTABLE.md
pause
