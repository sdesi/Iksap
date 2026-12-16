@echo off
setlocal
cd /d "%~dp0source" || exit /b 1
set "PATH=%USERPROFILE%\.cargo\bin;%LOCALAPPDATA%\TrimBox\tools\mingw64\bin;%PATH%"
cargo build --release --locked --bin TrimBox-Studio
if errorlevel 1 (
    pause
    exit /b 1
)
start "" "target\release\TrimBox-Studio.exe"
