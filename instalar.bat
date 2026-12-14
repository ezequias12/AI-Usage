@echo off
setlocal
title Instalar AI Usage Telemetry

python --version >nul 2>&1
if errorlevel 1 (
    echo [ERROR] Python 3 no esta instalado o no esta en el PATH.
    pause
    exit /b 1
)

echo Instalando dependencias (pywebview, pystray, pillow)...
python -m pip install --quiet pywebview pystray pillow
if errorlevel 1 (
    echo [ERROR] No se pudieron instalar las dependencias.
    pause
    exit /b 1
)

echo Creando accesos directos "AI Usage" y "AI Usage Tray"...
powershell -NoProfile -Command ^
  "$pyw=(Get-Command pythonw.exe).Source; $dir='%~dp0'.TrimEnd('\'); $ws=New-Object -ComObject WScript.Shell;" ^
  "$menu=Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs';" ^
  "foreach($s in @(@('AI Usage','app.py'),@('AI Usage Tray','tray.py'))){" ^
  "  $lnkPath=Join-Path $dir ($s[0]+'.lnk'); $lnk=$ws.CreateShortcut($lnkPath);" ^
  "  $lnk.TargetPath=$pyw; $lnk.Arguments='\"'+(Join-Path $dir $s[1])+'\"'; $lnk.WorkingDirectory=$dir;" ^
  "  $lnk.IconLocation=(Join-Path $dir 'app_icon.ico')+',0'; $lnk.WindowStyle=7; $lnk.Save();" ^
  "  Copy-Item $lnkPath (Join-Path $menu ($s[0]+'.lnk')) -Force }"
if errorlevel 1 (
    echo [ERROR] No se pudieron crear los accesos directos.
    pause
    exit /b 1
)

if not exist "%~dp0config.json" copy "%~dp0config.example.json" "%~dp0config.json" >nul

echo.
echo Listo! "AI Usage" abre la ventana; "AI Usage Tray" arranca solo con el icono en la bandeja.
echo Para iniciarlo con Windows: Win+R, shell:startup, y copia ahi "AI Usage Tray.lnk".
echo El presupuesto diario y los avisos se configuran en config.json.
pause
