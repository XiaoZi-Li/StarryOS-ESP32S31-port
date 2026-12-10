#!/usr/bin/env bash
# Build a 32-bit OpenSBI generic firmware for QEMU riscv32 virt.
set -e
source "$HOME/.cargo/env" 2>/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
source "$HOME/starry-esp32s31/starry-env.sh"
SRC="$HOME/starry-esp32s31/opensbi"
if [ ! -d "$SRC" ]; then
    git clone --depth 1 --branch v1.5 https://github.com/riscv-software-src/opensbi.git "$SRC"
fi
cd "$SRC"
make CROSS_COMPILE=riscv32-linux-musl- PLATFORM=generic -j"$(nproc)"
ls -lh build/platform/generic/firmware/
