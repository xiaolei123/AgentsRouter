@echo off
setlocal enabledelayedexpansion
title AgentsRouter - 一键打包
cd /d "%~dp0"

echo ==============================================
echo   AgentsRouter 一键打包（当前平台：Windows）
echo ==============================================
echo.

REM ---------- 环境检查 ----------
where node >nul 2>nul || goto :no-node
where cargo >nul 2>nul || goto :no-cargo
where rustc >nul 2>nul || goto :no-cargo

set NODE_MAJOR=0
for /f "delims=v. tokens=1" %%a in ('node -v') do set NODE_MAJOR=%%a
if %NODE_MAJOR% LSS 20 goto :old-node

for /f "tokens=2 delims= " %%a in ('rustc --version') do set RUST_NOW=%%a
for /f "tokens=2 delims== " %%a in ('findstr /b /c:"rust-version" Cargo.toml') do set RUST_REQ=%%~a
for /f "tokens=1,2 delims=." %%m in ("%RUST_NOW%") do (set RMAJ=%%m& set RMIN=%%n)
for /f "tokens=1,2 delims=." %%m in ("%RUST_REQ%") do (set QMAJ=%%m& set QMIN=%%n)
if %RMAJ% LSS %QMAJ% goto :old-rust
if %RMAJ% EQU %QMAJ% if %RMIN% LSS %QMIN% goto :old-rust

echo [INFO]  Node 主版本 %NODE_MAJOR%，rustc %RUST_NOW%（要求 %RUST_REQ% 及以上）
echo.

REM ---------- 版本一致性检查（package.json / tauri.conf.json / Cargo.toml） ----------
for /f "delims=" %%v in ('node -p "require('./package.json').version"') do set PKG_VER=%%v
for /f "delims=" %%v in ('node -p "require('./src-tauri/tauri.conf.json').version"') do set CONF_VER=%%v
for /f "tokens=2 delims== " %%a in ('findstr /b /c:"version =" Cargo.toml') do set CARGO_VER=%%~a
if not defined PKG_VER goto :ver-read-failed
if not defined CONF_VER goto :ver-read-failed
if not defined CARGO_VER goto :ver-read-failed
if not "%PKG_VER%"=="%CONF_VER%" goto :ver-mismatch
if not "%PKG_VER%"=="%CARGO_VER%" goto :ver-mismatch
echo [INFO]  版本校验通过：%PKG_VER%（package.json / tauri.conf.json / Cargo.toml 三处一致）
echo.

set BUNDLE_DIR=target\release\bundle
set RELEASE_DIR=release

REM ---------- 构建 ----------
if "%SKIP_BUILD%"=="1" (
    echo [INFO]  SKIP_BUILD=1：跳过编译，直接收集已有产物。
    echo.
    goto :collect
)

echo [步骤 1/2] 构建 NSIS 安装包（npm run tauri build，首次可能需要较长时间）...
call npm run tauri build || goto :build-failed
echo.
echo [步骤 2/2] 生成便携版 zip（node scripts/make-portable.mjs）...
node scripts/make-portable.mjs || goto :build-failed
echo.

REM ---------- 收集产物到 release\（每平台固定 2 个） ----------
:collect
set SETUP_FILE=%BUNDLE_DIR%\nsis\AgentsRouter_%PKG_VER%_x64-setup.exe
set PORTABLE_FILE=%BUNDLE_DIR%\AgentsRouter_%PKG_VER%_x64-portable.zip

if not exist "%RELEASE_DIR%" mkdir "%RELEASE_DIR%"
echo [INFO]  收集产物到 %RELEASE_DIR%\ ...
for %%F in ("%SETUP_FILE%" "%PORTABLE_FILE%") do (
    if not exist %%F (
        echo [错误] 缺少产物：%%F
        echo        构建可能失败或未执行，请先重新运行本脚本完整构建。
        goto :fail
    )
    copy /y %%F "%RELEASE_DIR%\" >nul
)

REM ---------- 产物个数与大小校验 ----------
set COUNT=0
for %%F in ("%RELEASE_DIR%\AgentsRouter_%PKG_VER%_x64-setup.exe" "%RELEASE_DIR%\AgentsRouter_%PKG_VER%_x64-portable.zip") do (
    if exist %%F set /a COUNT+=1
)
if %COUNT% NEQ 2 goto :artifact-count

echo.
echo [INFO]  产物清单：
for %%F in ("%RELEASE_DIR%\AgentsRouter_%PKG_VER%_x64-setup.exe" "%RELEASE_DIR%\AgentsRouter_%PKG_VER%_x64-portable.zip") do (
    set /a MB=%%~zF/1048576
    echo     - %%~nxF（!MB! MB）
)
echo.
echo [INFO]  打包完成：版本 %PKG_VER%，共 2 个产物，已放置在 %RELEASE_DIR%\ 目录。
pause
exit /b 0

:no-node
echo [错误] 未检测到 Node.js，请先安装 Node.js 20+：https://nodejs.org/
goto :fail

:no-cargo
echo [错误] 未检测到 Rust 工具链（cargo/rustc），请先安装：
echo   1. 安装 rustup：https://rustup.rs/
echo   2. 安装 Visual Studio 2022 并勾选「使用 C++ 的桌面开发」工作负载
goto :fail

:old-node
echo [错误] Node.js 主版本为 %NODE_MAJOR%，项目要求 20+：https://nodejs.org/
goto :fail

:old-rust
echo [错误] rustc %RUST_NOW% 低于项目要求的 %RUST_REQ%，请先升级：rustup update
goto :fail

:ver-read-failed
echo [错误] 读取版本号失败，请检查 package.json / src-tauri\tauri.conf.json / Cargo.toml。
goto :fail

:ver-mismatch
echo [错误] 版本号不一致：package.json=%PKG_VER%，tauri.conf.json=%CONF_VER%，Cargo.toml=%CARGO_VER%。
echo        请先统一为同一版本再打包。
goto :fail

:build-failed
echo.
echo [错误] 构建失败，请查看上方日志定位问题。
goto :fail

:artifact-count
echo.
echo [错误] 产物个数异常：预期 2 个，实际 %COUNT% 个。
goto :fail

:fail
echo.
pause
exit /b 1
