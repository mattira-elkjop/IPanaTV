#!/bin/bash
# Prepares a Claude Code cloud session (Linux) to compile this Windows app. Does nothing on your own computer.
[ "$CLAUDE_CODE_REMOTE" = "true" ] || exit 0
set -e
cd "$(dirname "$0")/.."
if ! command -v x86_64-w64-mingw32-gcc >/dev/null; then
  if [ "$(id -u)" = 0 ]; then as=""; else as="sudo"; fi
  $as apt-get update -qq
  $as apt-get install -y -qq gcc-mingw-w64-x86-64 >/dev/null
fi
rustup update stable --no-self-update >/dev/null 2>&1
rustup target add x86_64-pc-windows-gnu >/dev/null 2>&1
cargo fetch --locked --target x86_64-pc-windows-gnu >/dev/null 2>&1
echo "Ready: cargo check --target x86_64-pc-windows-gnu"
