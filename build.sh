#!/bin/sh
# Build jarvis-plugin-arm64.zip and jarvis-plugin-armv7.zip for a Rust YaJarvis plugin.
# Needs: Rust + rustup targets aarch64-unknown-linux-musl, armv7-unknown-linux-musleabihf,
# cargo-zigbuild, zig 0.15.x, jq, zip. Easiest: run in WSL/Linux or let GitHub Actions do it.
set -eu

BIN="$(jq -r .main plugin.json)"
[ -n "$BIN" ] && [ "$BIN" != "null" ] || { echo "plugin.json: main is missing"; exit 1; }
[ -f Cargo.lock ] || cargo generate-lockfile

pack() {
  target="$1"
  arch="$2"
  cargo zigbuild --release --locked --target "$target"
  rm -rf "dist/$arch" "jarvis-plugin-$arch.zip"
  mkdir -p "dist/$arch"
  cp "target/$target/release/$BIN" "dist/$arch/$BIN"
  jq --arg a "$arch" '.arch = $a' plugin.json > "dist/$arch/plugin.json"
  jq -e --arg a "$arch" '.kind == "rust" and (.api == 1 or .api == 2) and .arch == $a' \
    "dist/$arch/plugin.json" >/dev/null
  if [ -f icon.svg ]; then cp icon.svg "dist/$arch/icon.svg"; fi
  (cd "dist/$arch" && zip -r "../../jarvis-plugin-$arch.zip" . >/dev/null)
}

pack aarch64-unknown-linux-musl arm64
pack armv7-unknown-linux-musleabihf armv7

sha256sum jarvis-plugin-arm64.zip jarvis-plugin-armv7.zip > SHA256SUMS
ls -l jarvis-plugin-*.zip SHA256SUMS
