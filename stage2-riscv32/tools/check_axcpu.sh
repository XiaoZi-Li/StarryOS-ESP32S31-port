#!/usr/bin/env bash
cd "$HOME/starry-esp32s31/StarryOS" || exit 1
export RUSTUP_TOOLCHAIN=nightly-2026-06-01
source "$HOME/.cargo/env" 2>/dev/null
echo "== lock =="
grep -n 'name = "axcpu"' -A 4 Cargo.lock
echo "== tree =="
cargo tree --target riscv32imac-unknown-none-elf -e normal -i axcpu \
  --features "axfeat/myplat axfeat/bus-mmio esp32s31,axplat-esp32s31/irq" 2>&1 | head -40
