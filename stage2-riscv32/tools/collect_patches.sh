#!/usr/bin/env bash
# Collect the riscv32 changes from the WSL working tree into the project repo.
set -e
REG="$HOME/.cargo/registry/src/mirrors.ustc.edu.cn-38d0e5eb5da2abae"
SRC="$HOME/starry-esp32s31/StarryOS"
OUT="/mnt/e/Study/Study/Code/Rust/OPEN_SOURCE_OS_TRAINING_CAMP/starryos-esp32s31-port/stage2-riscv32/patches"
mkdir -p "$OUT"

git -C "$SRC" diff HEAD > "$OUT/kernel-riscv32-round2.patch"

diff -ruN "$REG/lwext4_rust-0.2.0" "$SRC/patches/lwext4_rust" \
    > "$OUT/lwext4_rust-riscv32.patch" || true
diff -ruN "$REG/kernel-elf-parser-0.3.4" "$SRC/patches/kernel-elf-parser" \
    > "$OUT/kernel-elf-parser-riscv32.patch" || true
diff -ruN "$REG/axcpu-0.3.0-preview.8" "$SRC/patches/axcpu" \
    > "$OUT/axcpu-riscv32-round2.patch" || true
diff -ruN "$REG/axhal-0.3.0-preview.2" "$SRC/patches/axhal" \
    > "$OUT/axhal-riscv32-defplat.patch" || true

rm -rf "$OUT/axplat-riscv32-qemu-virt"
cp -r "$SRC/patches/axplat-riscv32-qemu-virt" "$OUT/axplat-riscv32-qemu-virt"
rm -f "$OUT/axplat-riscv32-qemu-virt/Cargo.lock"

ls -lh "$OUT" | tail -15
