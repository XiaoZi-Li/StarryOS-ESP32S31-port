#!/usr/bin/env bash
set -e
src=$(find "$HOME/.cargo/registry/src" -maxdepth 2 -type d -name 'axdriver-0.3.0-preview.2' | head -1)
echo "src=$src"
du -sh "$src"
rm -rf "$HOME/starry-esp32s31/StarryOS/patches/axdriver"
cp -r "$src" "$HOME/starry-esp32s31/StarryOS/patches/axdriver"
grep -n '^default' "$HOME/starry-esp32s31/StarryOS/patches/axdriver/Cargo.toml"
