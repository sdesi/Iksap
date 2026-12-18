@echo off
setlocal
cd /d "%~dp0..\source" || exit /b 1
set "PATH=%USERPROFILE%\.cargo\bin;%LOCALAPPDATA%\TrimBox\tools\mingw64\bin;%PATH%"
cargo build --release --locked --bin Iksap
if errorlevel 1 (
    pause
    exit /b 1
)
copy /b /y "target\release\Iksap.exe" "..\Iksap.exe.new" >nul || exit /b 1
move /y "..\Iksap.exe.new" "..\Iksap.exe" >nul
if errorlevel 1 (
    echo Exit Iksap from the system tray and run Iksap.cmd again.
    pause
    exit /b 1
)
if /i "%~1"=="--build-only" exit /b 0
cd .. || exit /b 1
start "" "Iksap.exe"
