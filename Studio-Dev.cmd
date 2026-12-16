@echo off
powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File "%~dp0tools\watch.ps1"
if errorlevel 1 pause
