@echo off
setlocal EnableExtensions
chcp 65001 >nul
title Luna Dimmer - Release Builder
cd /d "%~dp0"

set "PS_ARGS="
if /I "%~1"=="nopause" set "PS_ARGS=-NoPause"

powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0scripts\build_exe.ps1" %PS_ARGS%
exit /b %errorlevel%
