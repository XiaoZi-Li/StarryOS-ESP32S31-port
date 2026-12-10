#!/usr/bin/env bash
# Build StarryOS for riscv32imafc and keep the full log.
set -o pipefail
source "$HOME/.cargo/env" 2>/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
source "$HOME/starry-esp32s31/starry-env.sh"
cd "$HOME/starry-esp32s31/StarryOS" || exit 1
cargo +nightly-2026-06-01 build --release \
    --target riscv32imac-unknown-none-elf --features qemu 2>&1 | tee /tmp/build32.log
