@echo off
setlocal
cd /d "%~dp0"
cargo build --release
if errorlevel 1 goto :err
echo OK: target\x86_64-pc-windows-gnu\release\pcbase.exe
exit /b 0
:err
echo BUILD FAILED
exit /b 1
