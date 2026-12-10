#!/usr/bin/env bash
# Build StarryOS for the riscv32 QEMU virt platform through the normal make flow.
set -o pipefail
source "$HOME/.cargo/env" 2>/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
source "$HOME/starry-esp32s31/starry-env.sh"
export RUSTUP_TOOLCHAIN=nightly-2026-06-01
cd "$HOME/starry-esp32s31/StarryOS" || exit 1
make ARCH=riscv32 MEM="${MEM:-128M}" LOG="${LOG:-info}" build 2>&1 | tee /tmp/build32.log
