@echo off
setlocal
cd /d "%~dp0"
cargo build --release
if errorlevel 1 goto :err
set "EXE=target\x86_64-pc-windows-gnu\release\pcbase.exe"
if not exist "target\x86_64-pc-windows-gnu\release\evgen116rus.pfx" if not exist "evgen116rus.pfx" (
  echo No evgen116rus.pfx found - exe is not signed.
  goto :done
)
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "%~dp0sign.ps1"
if errorlevel 1 goto :signerr
:done
echo OK: %EXE%
exit /b 0
:err
echo BUILD FAILED
exit /b 1
:signerr
echo SIGN FAILED
exit /b 1
