#!/usr/bin/env bash
# Build StarryOS for the ESP32-S31 board through the normal make flow.
#
# The stock ESP32-S31 loader loads the `linux` partition to PSRAM 0x5000_0000
# as a raw RISC-V image; the platform package emits the 64-byte image header
# and the build produces the flat binary that the loader expects.
set -o pipefail
source "$HOME/.cargo/env" 2>/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
source "$HOME/starry-esp32s31/starry-env.sh"
export RUSTUP_TOOLCHAIN=nightly-2026-06-01
cd "$HOME/starry-esp32s31/StarryOS" || exit 1

LOG="${LOG:-info}"
LTO="${LTO:-y}"
# 0xE80000 bytes (14848 KiB): PSRAM from 0x5000_0000 up to the loader's
# firmware heap. strtosz.py treats a bare number as MiB, so use the K suffix.
MEM="${MEM:-14848K}"
make ARCH=riscv32 \
     MYPLAT=axplat-esp32s31 \
     PLAT_CONFIG="$PWD/patches/axplat-esp32s31/axconfig.toml" \
     APP_FEATURES=esp32s31 \
     BUS=mmio \
     DWARF=n \
     MEM="$MEM" \
     LTO="$LTO" \
     LOG="$LOG" \
     build 2>&1 | tee "$HOME/starry-esp32s31/logs/build-board.log"
