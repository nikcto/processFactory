@echo off
call "%~dp0start-rust-local.cmd" --stop
exit /b %errorlevel%
