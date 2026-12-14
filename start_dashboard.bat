@echo off
setlocal
python "%~dp0usage_server.py" --build-html
exit /b %ERRORLEVEL%
