@echo off
rem Starts the two demo helpers (the crank and the demo launcher) in the background.
rem They work on Solana devnet only. Double-click this file after the PC has been restarted.
rem Starting it twice does no harm: a second copy sees the first one and stops.
rem To stop them, open Git Bash in this folder and run:   bash run-helpers.sh --stop
setlocal
set "GITBASH=C:\Program Files\Git\bin\bash.exe"
if not exist "%GITBASH%" (
  echo Git Bash was not found at "%GITBASH%".
  echo Install Git for Windows, or run "bash run-helpers.sh" in your own Git Bash.
  pause
  exit /b 1
)
cd /d "%~dp0"
set CHERE_INVOKING=1
powershell -NoProfile -Command "Start-Process -WindowStyle Hidden -FilePath $env:GITBASH -ArgumentList '--login','run-helpers.sh'"
timeout /t 6 /nobreak >nul
"%GITBASH%" --login run-helpers.sh --status
pause
