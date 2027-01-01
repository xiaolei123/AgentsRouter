#!/usr/bin/env bash
# AgentsRouter 一键打包（按当前平台）
# - Windows：NSIS 安装包 + 便携版 zip（复用 scripts/make-portable.mjs）
# - macOS：DMG 镜像 + 便携版 zip（ditto 压缩 .app，保留执行权限）
# - 产物统一收集到 release/，每平台固定 2 个；打包前校验三处版本号一致
# 用法：
#   ./build.sh                 # 完整打包
#   SKIP_BUILD=1 ./build.sh    # 跳过编译，仅校验版本并收集/检查已有产物
set -euo pipefail

cd "$(dirname "$0")"

info() { echo "[INFO]  $*"; }
die()  { echo "[ERROR] $*" >&2; exit 1; }

echo "=============================================="
echo "  AgentsRouter 一键打包（当前平台）"
echo "=============================================="
echo

# ---------- 平台与架构识别 ----------
OS="$(uname -s)"
case "$OS" in
  Darwin) PLATFORM="macos" ;;
  MINGW* | MSYS* | CYGWIN*) PLATFORM="windows" ;;
  *) die "不支持的平台：$OS（本项目仅支持 Windows 与 macOS 打包）" ;;
esac

ARCH_RAW="$(uname -m)"
case "$ARCH_RAW" in
  arm64 | aarch64) ARCH="aarch64" ;;
  x86_64 | amd64) ARCH="x64" ;;
  *) die "不支持的架构：$ARCH_RAW" ;;
esac
info "平台：$PLATFORM / $ARCH_RAW → 产物架构：$ARCH"

# ---------- 环境检查 ----------
command -v node >/dev/null 2>&1 || die "未检测到 Node.js，请先安装 Node.js 20+：https://nodejs.org/"
command -v npm >/dev/null 2>&1 || die "未检测到 npm，请重装 Node.js 20+（npm 随 Node 安装）。"
NODE_MAJOR="$(node -p 'process.versions.node.split(".")[0]')"
[ "$NODE_MAJOR" -ge 20 ] || die "Node.js 版本过低（当前主版本 $NODE_MAJOR），项目要求 20+。"

if [ -f "$HOME/.cargo/env" ]; then
  # shellcheck disable=SC1091
  . "$HOME/.cargo/env"
fi
command -v cargo >/dev/null 2>&1 || die "未检测到 Rust 工具链（cargo），请先安装：https://rustup.rs/（macOS 还需 xcode-select --install）"
command -v rustc >/dev/null 2>&1 || die "未检测到 rustc。"

# rustc 版本需满足 Cargo.toml 中的 rust-version
RUST_REQ="$(sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)"
[ -n "$RUST_REQ" ] || die "无法从 Cargo.toml 读取 rust-version。"
RUST_REQ_MAJOR="${RUST_REQ%%.*}"
RUST_REQ_MINOR="${RUST_REQ#*.}"
RUST_NOW="$(rustc --version | awk '{print $2}')"
RUST_NOW_MAJOR="${RUST_NOW%%.*}"
RUST_NOW_MINOR="${RUST_NOW#*.}"
RUST_NOW_MINOR="${RUST_NOW_MINOR%%.*}"
if [ "$RUST_NOW_MAJOR" -lt "$RUST_REQ_MAJOR" ] ||
  { [ "$RUST_NOW_MAJOR" -eq "$RUST_REQ_MAJOR" ] && [ "$RUST_NOW_MINOR" -lt "$RUST_REQ_MINOR" ]; }; then
  die "rustc $RUST_NOW 低于项目要求的 $RUST_REQ，请先升级：rustup update"
fi
info "Node $(node --version)，rustc $RUST_NOW（要求 ≥ $RUST_REQ）"

# ---------- 版本一致性检查（package.json / tauri.conf.json / Cargo.toml） ----------
PKG_VER="$(node -p "require('./package.json').version")"
CONF_VER="$(node -p "require('./src-tauri/tauri.conf.json').version")"
CARGO_VER="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n1)"
[ -n "$PKG_VER" ] && [ -n "$CONF_VER" ] && [ -n "$CARGO_VER" ] ||
  die "读取版本号失败，请检查 package.json / src-tauri/tauri.conf.json / Cargo.toml。"
if [ "$PKG_VER" != "$CONF_VER" ] || [ "$PKG_VER" != "$CARGO_VER" ]; then
  die "版本号不一致：package.json=$PKG_VER，tauri.conf.json=$CONF_VER，Cargo.toml=$CARGO_VER。请先统一为同一版本再打包。"
fi
VERSION="$PKG_VER"
info "版本校验通过：$VERSION（三处配置一致）"

BUNDLE_DIR="target/release/bundle"
RELEASE_DIR="release"

# ---------- 平台构建 ----------
if [ "${SKIP_BUILD:-0}" = "1" ]; then
  info "SKIP_BUILD=1：跳过编译，直接收集已有产物。"
elif [ "$PLATFORM" = "windows" ]; then
  info "步骤 1/2：构建 NSIS 安装包（npm run tauri build，首次可能需要较长时间）..."
  npm run tauri build
  echo
  info "步骤 2/2：生成便携版 zip（node scripts/make-portable.mjs）..."
  node scripts/make-portable.mjs
  echo
elif [ "$PLATFORM" = "macos" ]; then
  command -v ditto >/dev/null 2>&1 || die "未检测到 ditto（macOS 自带），无法生成便携版 zip。"
  info "步骤 1/2：构建 .app 与 DMG（npm run tauri build -- --bundles app,dmg，首次可能需要较长时间）..."
  npm run tauri build -- --bundles app,dmg
  echo
  APP_PATH="$BUNDLE_DIR/macos/AgentsRouter.app"
  [ -d "$APP_PATH" ] || die "未找到 $APP_PATH，请确认构建是否成功。"
  info "步骤 2/2：生成便携版 zip（ditto 压缩 .app）..."
  PORTABLE_TMP="$BUNDLE_DIR/AgentsRouter_${VERSION}_${ARCH}-portable.zip"
  rm -f "$PORTABLE_TMP"
  ditto -c -k --sequesterFromSubfolders --keepParent "$APP_PATH" "$PORTABLE_TMP"
  echo
fi

# ---------- 收集产物到 release/（每平台固定 2 个） ----------
mkdir -p "$RELEASE_DIR"
if [ "$PLATFORM" = "windows" ]; then
  ARTIFACTS=(
    "$BUNDLE_DIR/nsis/AgentsRouter_${VERSION}_x64-setup.exe"
    "$BUNDLE_DIR/AgentsRouter_${VERSION}_x64-portable.zip"
  )
elif [ "$PLATFORM" = "macos" ]; then
  ARTIFACTS=(
    "$BUNDLE_DIR/dmg/AgentsRouter_${VERSION}_${ARCH}.dmg"
    "$BUNDLE_DIR/AgentsRouter_${VERSION}_${ARCH}-portable.zip"
  )
else
  die "平台 $PLATFORM 暂无产物清单。"
fi

info "收集产物到 $RELEASE_DIR/ ..."
for SRC in "${ARTIFACTS[@]}"; do
  NAME="$(basename "$SRC")"
  [ -s "$SRC" ] || die "缺少产物：$SRC（构建可能失败或未执行，请先不带 SKIP_BUILD 完整运行本脚本。）"
  cp -f "$SRC" "$RELEASE_DIR/$NAME"
done

# ---------- 产物个数与大小校验 ----------
EXPECTED=${#ARTIFACTS[@]}
ACTUAL=0
for SRC in "${ARTIFACTS[@]}"; do
  NAME="$(basename "$SRC")"
  if [ -s "$RELEASE_DIR/$NAME" ]; then
    ACTUAL=$((ACTUAL + 1))
    SIZE_MB="$(du -k "$RELEASE_DIR/$NAME" | awk '{printf "%.1f MB", $1 / 1024}')"
    info "  ✔ $NAME（$SIZE_MB）"
  fi
done
echo
[ "$ACTUAL" -eq "$EXPECTED" ] || die "产物个数异常：预期 $EXPECTED 个，实际收集到 $ACTUAL 个。"
info "打包完成：版本 $VERSION，共 $EXPECTED 个产物，已放置在 $RELEASE_DIR/ 目录。"
