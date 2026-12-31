@echo off
setlocal EnableExtensions
chcp 65001 >nul
title Luna Dimmer - Release Builder
cd /d "%~dp0"

echo.
echo   LUNA DIMMER  ^|  Initializing Release Builder...

set "SKIP_PAUSE=0"
if /I "%~1"=="nopause" set "SKIP_PAUSE=1"

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build_exe.ps1" -NoPause
set "BUILD_EXIT=%errorlevel%"

if "%SKIP_PAUSE%"=="0" (
    echo.
    pause
)
exit /b %BUILD_EXIT%
