@echo off
rem Shows the first run from scratch: empty base, game not found by itself.
rem Works in its own folder in TEMP and deletes it afterwards. The real base is not touched.
setlocal
set "HOME_DIR=%TEMP%\rusted-ring-map-demo"
set "EXE=%~dp0..\target\release\rusted-ring-map.exe"
if not exist "%EXE%" set "EXE=%~dp0rusted-ring-map.exe"
if not exist "%EXE%" (echo rusted-ring-map.exe not found & pause & exit /b 1)
if exist "%HOME_DIR%" rd /s /q "%HOME_DIR%"
md "%HOME_DIR%" || exit /b 1
set "RUSTED_RING_MAP_DATA=%HOME_DIR%"
set "RUSTED_RING_MAP_NO_STEAM=1"
start "" /wait "%EXE%"
rd /s /q "%HOME_DIR%"
