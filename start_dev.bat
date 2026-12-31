@echo off
setlocal EnableExtensions
chcp 65001 >nul
title Luna Dimmer - Dev Launcher
cd /d "%~dp0"

set "STARTED_VITE=0"
set "APP_EXIT=0"

if exist "%USERPROFILE%\.cargo\bin\cargo.exe" (
    set "PATH=%USERPROFILE%\.cargo\bin;%PATH%"
)

where cargo >nul 2>&1
if errorlevel 1 (
    echo [Error] cargo not found. Please install Rust first: https://rustup.rs/
    pause
    exit /b 1
)

where npm >nul 2>&1
if errorlevel 1 (
    echo [Error] npm not found. Please install Node.js 20+ first.
    pause
    exit /b 1
)

if not exist "node_modules" (
    echo [1/3] Installing npm dependencies...
    call npm install
    if errorlevel 1 goto :fail
)

echo [1/2] Checking frontend dev server on http://127.0.0.1:1420 ...
powershell -NoProfile -Command "try { $c = New-Object Net.Sockets.TcpClient; $c.Connect('127.0.0.1', 1420); $c.Close(); exit 0 } catch { exit 1 }" >nul 2>&1
if not errorlevel 1 (
    echo [Info] Port 1420 is already active, reusing existing Vite dev server.
    goto :run_app
)

echo [Info] Starting Vite dev server (npm run dev:desktop)...
start "LunaDimmer-Vite" /min cmd /c "title LunaDimmer-Vite && npm run dev:desktop"
set "STARTED_VITE=1"

set "WAIT_COUNT=0"
:wait_vite
set /a WAIT_COUNT+=1
if %WAIT_COUNT% gtr 40 (
    echo [Error] Timed out waiting for Vite dev server on http://127.0.0.1:1420
    goto :cleanup_fail
)
powershell -NoProfile -Command "try { $c = New-Object Net.Sockets.TcpClient; $c.Connect('127.0.0.1', 1420); $c.Close(); exit 0 } catch { exit 1 }" >nul 2>&1
if errorlevel 1 (
    ping -n 2 127.0.0.1 >nul
    goto :wait_vite
)
echo [Info] Vite dev server is ready.

:run_app
echo [2/2] Starting Luna Dimmer (cargo run -p luna-app)...
cargo run -p luna-app
set "APP_EXIT=%errorlevel%"

if "%STARTED_VITE%"=="1" (
    echo [Info] Stopping Vite dev server...
    taskkill /FI "WINDOWTITLE eq LunaDimmer-Vite*" /T /F >nul 2>&1
)

if not "%APP_EXIT%"=="0" (
    echo [Error] App exited with code %APP_EXIT%.
    pause
    exit /b %APP_EXIT%
)

echo [Done] Luna Dimmer exited cleanly.
exit /b 0

:cleanup_fail
if "%STARTED_VITE%"=="1" (
    taskkill /FI "WINDOWTITLE eq LunaDimmer-Vite*" /T /F >nul 2>&1
)
:fail
echo [Error] Startup failed. Check the messages above.
pause
exit /b 1
