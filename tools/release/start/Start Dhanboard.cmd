@echo off
rem Double-click to start Dhanboard and open it in your browser.
title Dhanboard
cd /d "%~dp0"
echo Dhanboard is starting. Keep this window open while you use it; close it to stop Dhanboard.
echo.
dhanboard-server.exe --open
if errorlevel 1 pause
