@echo off
setlocal
set "RUSTYFILES_CONFIG_DIR=%~dp0settings"
set "RUSTYFILES_MULTI_INSTANCE=1"
set "RUSTYFILES_NO_DOCK=1"
set "RUSTYFILES_LOOK_INSTANCE=rustyfiles-video-x64"
start "" "%~dp0rustyfiles.exe" %*
