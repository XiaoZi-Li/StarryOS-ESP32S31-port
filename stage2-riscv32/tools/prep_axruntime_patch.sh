#!/usr/bin/env bash
set -e
src=$(find "$HOME/.cargo/registry/src" -maxdepth 2 -type d -name 'axruntime-0.3.0-preview.2' | head -1)
echo "src=$src"
rm -rf "$HOME/starry-esp32s31/StarryOS/patches/axruntime"
cp -r "$src" "$HOME/starry-esp32s31/StarryOS/patches/axruntime"
