@echo off
setlocal DisableDelayedExpansion
if not "%~3"=="" goto usage
if /i "%~1"=="--restore" (
    if "%~2"=="" goto usage
    set "archive=%~f2"
) else if not "%~2"=="" goto usage
cd /d "%~dp0rust" || exit /b 1
if not defined CARGO_TARGET_DIR set "CARGO_TARGET_DIR=target"
set "launcher=%CARGO_TARGET_DIR%\release\pf-launcher.exe"
if /i "%~1"=="--no-build" goto ready
if /i "%~1"=="--stop" goto ready
if /i "%~1"=="--restore" goto ready
if /i "%~1"=="--debug" goto debug
if not "%~1"=="" goto usage
cargo run --locked -p pf-build -- --release || goto failed
cargo build --locked --release -p pf-launcher || goto failed
goto run

:debug
cargo run --locked -p pf-build -- --debug || goto failed
cargo build --locked -p pf-launcher || goto failed
set "launcher=%CARGO_TARGET_DIR%\debug\pf-launcher.exe"
goto run

:ready
if not exist "%launcher%" set "launcher=%CARGO_TARGET_DIR%\debug\pf-launcher.exe"
if not exist "%launcher%" (
    echo Missing pf-launcher. Build without starting the database from the rust directory:
    echo   cargo run --locked -p pf-build -- --release
    echo   cargo build --locked --release -p pf-launcher
    echo Before --restore, leave PF_RUST_DATA pointing to a NEW, nonexistent directory.
    exit /b 1
)
if /i "%~1"=="--restore" (
    "%launcher%" --restore "%archive%" || goto failed
    exit /b 0
)
if /i "%~1"=="--stop" (
    "%launcher%" --stop || goto failed
    exit /b 0
)
:run
"%launcher%" || goto failed
exit /b 0

:usage
echo Usage: start-local.cmd [--no-build^|--debug^|--stop^|--restore ARCHIVE]
exit /b 2

:failed
pause
exit /b 1
