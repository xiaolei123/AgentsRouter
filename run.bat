@echo off
setlocal
title AgentsRouter - 一键运行
cd /d "%~dp0"

echo ==============================================
echo   AgentsRouter 一键运行（开发模式）
echo ==============================================
echo.

REM ---------- 环境检查 ----------
where node >nul 2>nul || goto :no-node
where cargo >nul 2>nul || goto :no-cargo

set NODE_MAJOR=0
for /f "delims=v. tokens=1" %%a in ('node -v') do set NODE_MAJOR=%%a
if %NODE_MAJOR% LSS 20 (
    echo [警告] 当前 Node 主版本为 %NODE_MAJOR%，项目要求 Node.js 20+，可能无法正常运行。
    echo.
)

REM ---------- 首次运行自动安装前端依赖 ----------
if not exist "node_modules\" (
    echo [步骤 1/2] 未检测到 node_modules，先安装前端依赖（npm install）...
    call npm install || goto :install-failed
    echo.
)

REM ---------- 启动应用 ----------
echo [步骤 2/2] 启动应用（npm run tauri dev）...
echo 提示：首次运行或依赖变化后，Rust 编译可能需要几分钟，请耐心等待。
echo 提示：关闭应用窗口只是收起到托盘；关闭本窗口或按 Ctrl+C 可停止开发服务。
echo.
call npm run tauri dev
if errorlevel 1 goto :run-failed

echo.
echo 开发服务已退出。
pause
exit /b 0

:no-node
echo [错误] 未检测到 Node.js，请先安装 Node.js 20+：https://nodejs.org/
goto :fail

:no-cargo
echo [错误] 未检测到 Rust 工具链（cargo），请先安装：
echo   1. 安装 rustup：https://rustup.rs/
echo   2. 安装 Visual Studio 2022 并勾选「使用 C++ 的桌面开发」工作负载
goto :fail

:install-failed
echo.
echo [错误] 前端依赖安装失败，请检查网络后重新运行本脚本。
goto :fail

:run-failed
echo.
echo [错误] 应用启动失败，请查看上方日志定位问题。
goto :fail

:fail
echo.
pause
exit /b 1
