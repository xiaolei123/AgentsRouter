#!/usr/bin/env bash
# AgentsRouter 一键运行（开发模式）
# 适用于 macOS / Linux / Windows（Git Bash、WSL 等 POSIX shell）
set -euo pipefail

cd "$(dirname "$0")"

info() { echo "[INFO]  $*"; }
die()  { echo "[ERROR] $*" >&2; exit 1; }

echo "=============================================="
echo "  AgentsRouter 一键运行（开发模式）"
echo "=============================================="
echo

# rustup 安装的 cargo 在非交互 shell 里可能不在 PATH，先尝试加载
if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091
  . "$HOME/.cargo/env"
fi

command -v node >/dev/null 2>&1 || die "未检测到 Node.js，请先安装 Node.js 20+：https://nodejs.org/"
command -v npm >/dev/null 2>&1 || die "未检测到 npm，请重装 Node.js 20+（npm 随 Node 一起安装）。"

NODE_MAJOR="$(node -p 'process.versions.node.split(".")[0]')"
[ "$NODE_MAJOR" -ge 20 ] || die "Node.js 版本过低（当前主版本 $NODE_MAJOR），项目要求 20+：https://nodejs.org/"

command -v cargo >/dev/null 2>&1 || die "未检测到 Rust 工具链（cargo）。安装：https://rustup.rs/ ；macOS 还需 Xcode 命令行工具：xcode-select --install"

info "Node $(node --version)，$(cargo --version)"

# 首次运行自动安装前端依赖
if [ ! -d node_modules ]; then
  info "未检测到 node_modules，先安装前端依赖（npm install）..."
  npm install
  echo
fi

info "启动应用（npm run tauri dev）..."
echo "提示：首次运行或依赖变化后，Rust 编译可能需要几分钟，请耐心等待。"
echo "提示：关闭应用窗口只是收起到托盘；在本终端按 Ctrl+C 可停止开发服务。"
echo

npm run tauri dev
