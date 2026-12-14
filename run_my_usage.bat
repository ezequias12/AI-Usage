@echo off
setlocal
title Antigravity Daily Usage
rem Add --with-group only if check_quota.py is available in this folder.
python "%~dp0check_my_usage.py" --log-dir "%~dp0logs" %*
set EXIT_CODE=%ERRORLEVEL%
echo.
if "%~1"=="" pause
exit /b %EXIT_CODE%
